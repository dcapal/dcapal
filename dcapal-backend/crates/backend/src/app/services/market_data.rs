use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use futures::future::join_all;
use jiff::Timestamp;
use moka::{policy::EvictionPolicy, sync::Cache};
use parking_lot::RwLock;
use tracing::{error, info, warn};

use crate::{
    app::{
        domain::{
            asset::AssetRef,
            entity::{Asset, AssetId, AssetKind, Market, MarketKey, Price, market_id},
            listed::listed_quote_cache_key,
            market_quote::{
                FailureKind, FxRate, PriceFailure, PriceQuote, QuoteSource, QuoteStatus,
                StoredQuote, derive_fx_rate, fx_candidate_markets,
            },
            portfolio::Provider,
        },
        infra::stats::{CacheName, observe_cache_lookup, record_market_cache_lookup},
        services::command::ConversionRateQuery,
    },
    error::{ErrorChain, Result},
    ports::outbound::{
        adapter::ListedQuoteProvider, repository::market_data::MarketDataRepository,
    },
};

const MAX_MARKET_LOAD_ATTEMPTS: usize = 3;

/// Number of markets (with their last price) kept in memory by default.
pub const DEFAULT_LAST_PRICE_CAPACITY: u64 = 50_000;

/// Safety time-to-live of the non-FX markets in memory.
///
/// The price worker of this instance replaces cached prices in place, and a miss reads
/// through to the database. Another replica may write the database, though, so an entry
/// that was not touched for this long is dropped and read again.
const MARKET_CACHE_TTL: Duration = Duration::from_secs(10 * 60);

/// Provides cached access to market assets, markets, and conversion rates.
///
/// Markets are cached together with their last price, keyed by [`MarketKey`] (provider and
/// id), in two [`moka`] caches: FX markets (fiat against fiat) are never evicted, because
/// every cross-currency conversion depends on them and there are only a few hundred; all
/// other markets live in a size-bounded cache that evicts the least recently used entry
/// and drops entries older than [`MARKET_CACHE_TTL`]. The cache is write-through (the price
/// worker replaces cached prices in place), read-through (a miss loads the market from the
/// database and caches it) and warmed at startup ([`Self::warm_up_market_cache`]).
pub struct MarketDataService {
    repo: Arc<MarketDataRepository>,
    fx_markets: Cache<MarketKey, Arc<Market>>,
    markets: Cache<MarketKey, Arc<Market>>,
    market_cache_generation: AtomicU64,
    // Held for reading while a loaded market is inserted and for writing while the
    // caches are invalidated, so an invalidation can never be followed by a stale insert.
    invalidation_lock: RwLock<()>,
    pricers: Cache<(AssetId, AssetId), Price>,
    price_deps: RwLock<HashMap<MarketKey, Vec<(AssetId, AssetId)>>>,
    rate_epoch: AtomicU64,
    assets_cache: Cache<AssetKind, Arc<Vec<Asset>>>,
    catalog_epoch: AtomicU64,
    quote_cache: Cache<MarketKey, Option<StoredQuote>>,
    // Bumped by every quote invalidation; a read that started before a bump must not cache.
    quote_epoch: AtomicU64,
    listed_quote_provider: Option<Arc<dyn ListedQuoteProvider>>,
    unstored_quotes: Cache<AssetRef, Option<UnstoredQuote>>,
}

/// A price Yahoo gave for a symbol that is not stored, kept briefly in memory only.
#[derive(Debug, Clone, PartialEq)]
struct UnstoredQuote {
    /// Strictly positive price in the major unit of `currency`.
    price: f64,
    /// Upper-case major currency.
    currency: String,
    /// When Yahoo observed the price, when it said so.
    observed_at: Option<Timestamp>,
    /// When we asked Yahoo.
    fetched_at: Timestamp,
}

/// How long stored quotes read for `/prices` and `/fx` are reused. Writers invalidate
/// them sooner, so this only bounds staleness when an invalidation is missed.
const QUOTE_CACHE_TTL: Duration = Duration::from_secs(30);

/// Number of stored quotes (and known-missing markets) kept in memory.
const QUOTE_CACHE_CAPACITY: u64 = 5_000;

/// How long the price (or the absence of a price) Yahoo gave for a symbol that is not
/// stored is reused, so quick follow-up calls do not ask Yahoo again.
const UNSTORED_QUOTE_TTL: Duration = Duration::from_secs(60);

/// Number of unstored symbols kept in memory, with or without a price.
const UNSTORED_QUOTE_CAPACITY: u64 = 10_000;

/// Longest one `/v2/prices` call waits for Yahoo's shared request limiter per unstored
/// symbol; beyond it the quote is [`FailureKind::Busy`] and the caller retries.
pub const UNSTORED_QUOTE_MAX_WAIT: Duration = Duration::from_secs(10);

/// Quote currency of the prices reported for Kraken crypto assets.
const CRYPTO_QUOTE_CURRENCY: &str = "usd";

/// Upper-case form of [`CRYPTO_QUOTE_CURRENCY`] as shown in quotes.
const CRYPTO_QUOTE_LABEL: &str = "USD";

/// The stored state of the price of one asset, before any on-demand fallback.
enum StoredPriceLookup {
    /// A stored market answers (usable, last known, pending or failed).
    Quote(PriceQuote),
    /// A Yahoo symbol with no stored market: unknown, or stored without a market.
    NoMarket(AssetRef),
}

impl MarketDataService {
    /// Creates a service that keeps up to [`DEFAULT_LAST_PRICE_CAPACITY`] non-FX markets in memory.
    pub fn new(repo: Arc<MarketDataRepository>) -> Self {
        Self::with_last_price_capacity(repo, DEFAULT_LAST_PRICE_CAPACITY)
    }

    /// Creates a service whose non-FX market cache holds at most `capacity` entries.
    pub fn with_last_price_capacity(repo: Arc<MarketDataRepository>, capacity: u64) -> Self {
        // No capacity bound and no TTL: FX markets are replaced in place, never evicted.
        let fx_markets = Cache::builder().build();
        let markets = Cache::builder()
            .max_capacity(capacity)
            .time_to_live(MARKET_CACHE_TTL)
            .eviction_policy(EvictionPolicy::lru())
            .build();

        Self {
            repo,
            fx_markets,
            markets,
            market_cache_generation: AtomicU64::new(0),
            invalidation_lock: RwLock::new(()),
            pricers: Cache::builder().build(),
            price_deps: RwLock::new(HashMap::new()),
            rate_epoch: AtomicU64::new(0),
            assets_cache: Cache::builder().build(),
            catalog_epoch: AtomicU64::new(0),
            quote_cache: Cache::builder()
                .max_capacity(QUOTE_CACHE_CAPACITY)
                .time_to_live(QUOTE_CACHE_TTL)
                .build(),
            quote_epoch: AtomicU64::new(0),
            listed_quote_provider: None,
            unstored_quotes: Cache::builder()
                .max_capacity(UNSTORED_QUOTE_CAPACITY)
                .time_to_live(UNSTORED_QUOTE_TTL)
                .build(),
        }
    }

    /// Sets the provider that quotes Yahoo symbols that are not stored, on demand.
    pub fn with_listed_quote_provider(mut self, provider: Arc<dyn ListedQuoteProvider>) -> Self {
        self.listed_quote_provider = Some(provider);
        self
    }

    /// Loads every catalog market into the caches with one query.
    ///
    /// Run once at startup so the first readers and conversions find their markets in
    /// memory. A failure is reported to the caller; a cold cache still works, because
    /// a miss reads through to the database. Returns the number of markets loaded.
    pub async fn warm_up_market_cache(&self) -> Result<usize> {
        let generation = self.market_cache_generation.load(Ordering::Acquire);
        let loaded = self.repo.load_markets().await?;
        let count = loaded.len();

        let _guard = self.invalidation_lock.read();
        if self.market_cache_generation.load(Ordering::Acquire) == generation {
            for market in loaded {
                let market = Arc::new(market);
                self.market_cache_for(&market).insert(market.key(), market);
            }
        }
        Ok(count)
    }

    /// Reports the current price of each asset, in request order, with its provenance.
    ///
    /// The asset's own provider answers, chosen by an explicit `match`; no provider
    /// ever stands in for another and no price is converted. The order is cache, then
    /// database, then (for Yahoo symbols that are not stored at all) Yahoo:
    /// - Kraken crypto is read from the stored `{symbol}usd` market, in USD.
    /// - Yahoo symbols are read from the market stored for the listed asset, in the
    ///   major unit of its currency (`GBp` listings are stored in GBP). A market never
    ///   priced is pending. A price is served however old it is, with its observation
    ///   and fetch times, and a failed refresh shows next to it. A stored asset never
    ///   makes a request to Yahoo.
    /// - A Yahoo symbol that is not stored is a search result nobody added to a Portfolio:
    ///   Yahoo is asked once for it, waiting at most [`UNSTORED_QUOTE_MAX_WAIT`] for the
    ///   shared limiter, and the answer (a price, or that Yahoo cannot price the symbol)
    ///   is kept in memory for [`UNSTORED_QUOTE_TTL`]. Nothing is stored for it. When
    ///   our own limiter is saturated the quote is [`FailureKind::Busy`] (retry shortly),
    ///   never a provider error.
    ///
    /// A price that cannot be produced is a quote with a failure, not an error; an
    /// `Err` means the storage failed.
    pub async fn current_prices(&self, assets: &[AssetRef]) -> Result<Vec<PriceQuote>> {
        let read = self.lookup_stored_prices(assets).await?;

        let mut unstored = Vec::new();
        for entry in &read {
            if let StoredPriceLookup::NoMarket(asset) = entry
                && !unstored.contains(asset)
            {
                unstored.push(asset.clone());
            }
        }
        let fallback = if unstored.is_empty() {
            HashMap::new()
        } else {
            self.unstored_symbol_quotes(&unstored).await?
        };

        Ok(read
            .into_iter()
            .map(|entry| match entry {
                StoredPriceLookup::Quote(quote) => quote,
                StoredPriceLookup::NoMarket(asset) => fallback
                    .get(&asset)
                    .cloned()
                    .unwrap_or_else(|| no_market_quote(asset)),
            })
            .collect())
    }

    /// Reports the stored price of each asset, in request order, never asking a provider.
    ///
    /// Like [`Self::current_prices`] without the on-demand quote of unstored symbols: a
    /// Yahoo symbol with no stored market is unavailable.
    pub async fn stored_prices(&self, assets: &[AssetRef]) -> Result<Vec<PriceQuote>> {
        Ok(self
            .lookup_stored_prices(assets)
            .await?
            .into_iter()
            .map(|entry| match entry {
                StoredPriceLookup::Quote(quote) => quote,
                StoredPriceLookup::NoMarket(asset) => no_market_quote(asset),
            })
            .collect())
    }

    /// Reads the stored state of the price of each asset, in request order.
    async fn lookup_stored_prices(&self, assets: &[AssetRef]) -> Result<Vec<StoredPriceLookup>> {
        let kraken_markets = assets
            .iter()
            .filter(|asset| asset.provider() == Provider::Kraken)
            .map(crypto_market_key)
            .collect::<Vec<_>>();
        let stored = if kraken_markets.is_empty() {
            HashMap::new()
        } else {
            self.stored_quotes(&kraken_markets).await?
        };
        let listed_symbols = assets
            .iter()
            .filter(|asset| asset.provider() == Provider::YF)
            .map(|asset| asset.symbol().to_string())
            .collect::<Vec<_>>();
        let listed = if listed_symbols.is_empty() {
            HashMap::new()
        } else {
            self.stored_listed_quotes(&listed_symbols).await?
        };

        Ok(assets
            .iter()
            .map(|asset| match asset.provider() {
                Provider::Kraken => StoredPriceLookup::Quote(stored_crypto_quote(asset, &stored)),
                Provider::YF => match listed.get(asset.symbol()) {
                    Some(market) => StoredPriceLookup::Quote(PriceQuote::from_stored(
                        asset.clone(),
                        &market.quote.to_uppercase(),
                        market,
                    )),
                    None => StoredPriceLookup::NoMarket(asset.clone()),
                },
            })
            .collect())
    }

    /// Quotes Yahoo symbols that have no stored market: from the in-memory cache of
    /// unstored symbols, else (only when the symbol is not stored at all) from Yahoo.
    ///
    /// A symbol stored without a market (no currency, say) is never asked of Yahoo: it
    /// is unavailable. Only a price, or Yahoo saying it cannot price the symbol, is
    /// cached; a busy limiter, an outage or an unreadable reply is retried at the next call.
    async fn unstored_symbol_quotes(
        &self,
        assets: &[AssetRef],
    ) -> Result<HashMap<AssetRef, PriceQuote>> {
        let mut quotes = HashMap::with_capacity(assets.len());
        let mut missing = Vec::new();
        for asset in assets {
            match observe_cache_lookup(CacheName::UnstoredQuote, self.unstored_quotes.get(asset)) {
                Some(cached) => {
                    quotes.insert(asset.clone(), unstored_price_quote(asset, cached));
                }
                None => missing.push(asset.clone()),
            }
        }
        if missing.is_empty() {
            return Ok(quotes);
        }

        // Stored assets are priced by the worker, whatever state their market is in.
        let symbols = missing
            .iter()
            .map(|asset| asset.symbol().to_string())
            .collect::<Vec<_>>();
        let stored = self.repo.find_stored_yahoo_symbols(&symbols).await?;
        let (stored, unknown): (Vec<_>, Vec<_>) = missing
            .into_iter()
            .partition(|asset| stored.contains(asset.symbol()));
        for asset in stored {
            quotes.insert(asset.clone(), no_market_quote(asset));
        }

        // The shared limiter paces the requests; each waits for it for a bounded time.
        let asked = join_all(unknown.into_iter().map(|asset| async {
            let outcome = self.fetch_unstored_quote(&asset).await;
            (asset, outcome)
        }))
        .await;
        for (asset, outcome) in asked {
            let quote = match outcome {
                Ok(cached) => unstored_price_quote(&asset, cached),
                Err(failure) => PriceQuote::failed(asset.clone(), failure),
            };
            quotes.insert(asset, quote);
        }
        Ok(quotes)
    }

    /// Asks Yahoo for the price of an unstored symbol and caches what it said.
    ///
    /// `Ok(None)` is Yahoo being unable to price the symbol, cached as such.
    async fn fetch_unstored_quote(
        &self,
        asset: &AssetRef,
    ) -> std::result::Result<Option<UnstoredQuote>, PriceFailure> {
        let Some(provider) = &self.listed_quote_provider else {
            return Err(PriceFailure::provider_error(
                "no on-demand quote provider is configured",
            ));
        };

        let fetched_at = Timestamp::now();
        let outcome = provider
            .fetch_quote(asset.symbol(), UNSTORED_QUOTE_MAX_WAIT)
            .await
            .and_then(|quote| {
                let normalized = quote.normalized(fetched_at)?;
                Ok(UnstoredQuote {
                    price: normalized.price,
                    currency: normalized.currency,
                    observed_at: quote.observed_at,
                    fetched_at,
                })
            });
        match outcome {
            Ok(quote) => {
                self.unstored_quotes
                    .insert(asset.clone(), Some(quote.clone()));
                Ok(Some(quote))
            }
            Err(failure) if failure.kind == FailureKind::Unavailable => {
                self.unstored_quotes.insert(asset.clone(), None);
                Ok(None)
            }
            Err(failure) => {
                // The reason stays in the logs; clients only see the failure kind.
                warn!(symbol = asset.symbol(), %failure, "On-demand quote failed");
                Err(failure)
            }
        }
    }

    /// Reads the stored quotes of listed assets (upper-case Yahoo symbols), serving
    /// cached ones and fetching the others with one query.
    ///
    /// Only found quotes are cached: an asset onboarded a moment later must not read as
    /// unknown. The price worker updates cached entries in place
    /// ([`Self::update_cached_listed_price`], [`Self::update_cached_listed_failure`]).
    async fn stored_listed_quotes(
        &self,
        symbols: &[String],
    ) -> Result<HashMap<String, StoredQuote>> {
        let mut quotes = HashMap::with_capacity(symbols.len());
        let mut missing = Vec::new();
        for symbol in symbols {
            match observe_cache_lookup(
                CacheName::StoredQuote,
                self.quote_cache.get(&listed_quote_cache_key(symbol)),
            ) {
                Some(Some(quote)) => {
                    quotes.insert(symbol.clone(), quote);
                }
                _ => missing.push(symbol.clone()),
            }
        }
        if missing.is_empty() {
            return Ok(quotes);
        }

        // A worker update may land while the rows are in flight; such rows can be stale.
        let epoch = self.quote_epoch.load(Ordering::Acquire);
        let loaded = self.repo.find_listed_quotes(&missing).await?;
        for (symbol, quote) in loaded {
            self.cache_loaded_quote(
                epoch,
                &listed_quote_cache_key(&symbol),
                &Some(quote.clone()),
            );
            quotes.insert(symbol, quote);
        }
        Ok(quotes)
    }

    /// Records a refreshed price of a listed asset in its cached quote, in place.
    ///
    /// The entry stays cached (it is not invalidated); a missing entry is left missing and
    /// read from storage on demand. A read that was already in flight is kept from caching
    /// its older row.
    pub fn update_cached_listed_price(
        &self,
        symbol: &str,
        price: f64,
        observed_at: Timestamp,
        fetched_at: Timestamp,
    ) {
        self.update_cached_listed_quote(symbol, |quote| {
            quote.price = Some(price);
            quote.observed_at = Some(observed_at);
            quote.fetched_at = Some(fetched_at);
            quote.failure = None;
            quote.failed_at = None;
        });
    }

    /// Records a failed refresh of a listed asset in its cached quote, in place, next to
    /// the last known price. See [`Self::update_cached_listed_price`].
    pub fn update_cached_listed_failure(
        &self,
        symbol: &str,
        failure: PriceFailure,
        failed_at: Timestamp,
    ) {
        self.update_cached_listed_quote(symbol, |quote| {
            quote.failure = Some(failure);
            quote.failed_at = Some(failed_at);
        });
    }

    fn update_cached_listed_quote(&self, symbol: &str, update: impl FnOnce(&mut StoredQuote)) {
        let _guard = self.invalidation_lock.write();
        // Not an invalidation: it only keeps reads that began before this update from
        // caching what they loaded.
        self.quote_epoch.fetch_add(1, Ordering::AcqRel);
        let key = listed_quote_cache_key(symbol);
        if let Some(Some(mut quote)) = self.quote_cache.get(&key) {
            update(&mut quote);
            self.quote_cache.insert(key, Some(quote));
        }
    }

    /// Derives the FX rate between two catalog fiat currencies from the stored FX markets.
    ///
    /// The rate carries the providers and observation times of the markets it was
    /// derived from; an `Err` means the storage failed.
    pub async fn fx_rate(&self, base: &str, quote: &str) -> Result<FxRate> {
        let keys = fx_candidate_markets(base, quote)
            .into_iter()
            .map(MarketKey::yahoo)
            .collect::<Vec<_>>();
        let stored = self
            .stored_quotes(&keys)
            .await?
            .into_iter()
            .map(|(key, quote)| (key.id, quote))
            .collect();
        Ok(derive_fx_rate(base, quote, &stored))
    }

    /// Reads stored quotes through a short-lived cache that also remembers unknown markets.
    ///
    /// Misses are fetched with one query. Writers call [`Self::invalidate_quotes`], so a
    /// refreshed or failed price shows up at the next read.
    async fn stored_quotes(&self, keys: &[MarketKey]) -> Result<HashMap<MarketKey, StoredQuote>> {
        let mut quotes = HashMap::with_capacity(keys.len());
        let mut missing = Vec::new();
        for key in keys {
            match observe_cache_lookup(CacheName::StoredQuote, self.quote_cache.get(key)) {
                Some(Some(quote)) => {
                    quotes.insert(key.clone(), quote);
                }
                Some(None) => {}
                None => missing.push(key.clone()),
            }
        }
        if missing.is_empty() {
            return Ok(quotes);
        }

        // A writer may invalidate while the rows are in flight; such rows can be stale.
        let epoch = self.quote_epoch.load(Ordering::Acquire);
        let mut loaded = self.repo.find_market_quotes(&missing).await?;
        for key in missing {
            let quote = loaded.remove(&key);
            self.cache_loaded_quote(epoch, &key, &quote);
            if let Some(quote) = quote {
                quotes.insert(key, quote);
            }
        }
        Ok(quotes)
    }

    /// Caches a quote read at `epoch`, unless a quote invalidation happened since then.
    fn cache_loaded_quote(&self, epoch: u64, key: &MarketKey, quote: &Option<StoredQuote>) {
        let _guard = self.invalidation_lock.read();
        if self.quote_epoch.load(Ordering::Acquire) == epoch {
            self.quote_cache.insert(key.clone(), quote.clone());
        }
    }

    /// Forgets cached stored quotes of the given markets after their price or failure changed.
    pub fn invalidate_quotes(&self, keys: &[MarketKey]) {
        let _guard = self.invalidation_lock.write();
        self.invalidate_quotes_locked(keys);
    }

    /// Invalidates quotes while the caller holds the cache write lock.
    fn invalidate_quotes_locked(&self, keys: &[MarketKey]) {
        self.quote_epoch.fetch_add(1, Ordering::AcqRel);
        for key in keys {
            self.quote_cache.invalidate(key);
        }
    }

    /// Returns the catalog assets of a kind, cached until the catalog changes.
    ///
    /// A storage failure is an error and is never cached as an empty catalog.
    pub async fn get_assets_by_type(&self, kind: AssetKind) -> Result<Arc<Vec<Asset>>> {
        let name = match kind {
            AssetKind::Crypto => CacheName::CatalogCrypto,
            AssetKind::Fiat => CacheName::CatalogFiat,
        };
        if let Some(assets) = observe_cache_lookup(name, self.assets_cache.get(&kind)) {
            return Ok(assets);
        }

        let epoch = self.catalog_epoch.load(Ordering::Acquire);
        let assets = self
            .repo
            .load_assets_by_type(kind)
            .await
            .inspect_err(|e| error!("Failed to load assets: {}", ErrorChain(e)))?;

        let assets = Arc::new(assets);
        self.cache_loaded_catalog(epoch, kind, assets.clone());
        Ok(assets)
    }

    /// Publishes a catalog only when no invalidation occurred during its load.
    fn cache_loaded_catalog(&self, epoch: u64, kind: AssetKind, assets: Arc<Vec<Asset>>) {
        let _guard = self.invalidation_lock.read();
        if self.catalog_epoch.load(Ordering::Acquire) == epoch {
            self.assets_cache.insert(kind, assets);
        }
    }

    pub fn invalidate_asset_cache(&self) {
        let _guard = self.invalidation_lock.write();
        self.catalog_epoch.fetch_add(1, Ordering::AcqRel);
        self.assets_cache.invalidate_all();
    }

    /// Clears cached markets and conversion rates after market reconciliation.
    ///
    /// The caches refill by read-through; [`Self::warm_up_market_cache`] is only run at startup.
    pub fn invalidate_market_cache(&self) {
        let _guard = self.invalidation_lock.write();
        self.market_cache_generation.fetch_add(1, Ordering::AcqRel);
        self.fx_markets.invalidate_all();
        self.markets.invalidate_all();
        self.quote_epoch.fetch_add(1, Ordering::AcqRel);
        self.quote_cache.invalidate_all();
        self.rate_epoch.fetch_add(1, Ordering::AcqRel);
        let mut deps = self.price_deps.write();
        self.pricers.invalidate_all();
        deps.clear();
    }

    /// Removes deleted markets and conversion rates that depend on them.
    pub fn invalidate_markets(&self, keys: &[MarketKey]) {
        let _guard = self.invalidation_lock.write();
        self.market_cache_generation.fetch_add(1, Ordering::AcqRel);
        for key in keys {
            self.fx_markets.invalidate(key);
            self.markets.invalidate(key);
        }
        self.invalidate_quotes_locked(keys);

        self.invalidate_dependent_rates(keys);
    }

    /// Drops the cached conversion rates derived from `keys` and their dependency lists.
    ///
    /// Rates never expire on their own, so they must be dropped whenever a market they
    /// depend on is removed or repriced, whether or not the market is still cached.
    fn invalidate_dependent_rates(&self, keys: &[MarketKey]) {
        self.rate_epoch.fetch_add(1, Ordering::AcqRel);
        let mut price_deps = self.price_deps.write();
        for key in keys {
            if let Some(deps) = price_deps.remove(key) {
                for dep in deps {
                    self.pricers.invalidate(&dep);
                }
            }
        }
    }

    /// Returns the cached market, refreshing its recency in the bounded cache.
    fn cached_market(&self, key: &MarketKey) -> Option<Arc<Market>> {
        self.fx_markets.get(key).or_else(|| self.markets.get(key))
    }

    /// Counts each physical probe of the FX and non-FX caches.
    fn lookup_market(&self, key: &MarketKey) -> Option<Arc<Market>> {
        observe_cache_lookup(CacheName::FxMarket, self.fx_markets.get(key))
            .or_else(|| observe_cache_lookup(CacheName::Market, self.markets.get(key)))
    }

    /// Caches a market in the FX cache when both sides are fiat, in the bounded cache otherwise.
    fn market_cache_for(&self, market: &Market) -> &Cache<MarketKey, Arc<Market>> {
        if market.is_fiat() {
            &self.fx_markets
        } else {
            &self.markets
        }
    }

    /// Looks up a [`Market`] by [`MarketKey`].
    ///
    /// `Ok(None)` means the market does not exist; a storage failure is an `Err`.
    pub async fn get_market(&self, key: &MarketKey) -> Result<Option<Arc<Market>>> {
        for attempt in 0..MAX_MARKET_LOAD_ATTEMPTS {
            let generation = self.market_cache_generation.load(Ordering::Acquire);
            let cached = self.lookup_market(key);
            if attempt == 0 {
                record_market_cache_lookup(cached.is_some());
            }
            if let Some(market) = cached
                && self.market_cache_generation.load(Ordering::Acquire) == generation
            {
                return Ok(Some(market));
            }

            let Some(market) = self.load_market(key).await? else {
                return Ok(None);
            };

            let _guard = self.invalidation_lock.read();
            if self.market_cache_generation.load(Ordering::Acquire) != generation {
                continue;
            }
            self.market_cache_for(&market)
                .insert(key.clone(), market.clone());
            return Ok(Some(market));
        }

        info!(
            mkt = key.id,
            "Market cache generation changed during every load attempt"
        );
        Ok(None)
    }

    /// Loads a market from storage; a storage failure is an error, not a missing market.
    async fn load_market(&self, key: &MarketKey) -> Result<Option<Arc<Market>>> {
        let mkt = self.repo.find_market(key).await.inspect_err(|e| {
            error!(mkt = key.id, "Error occured in loading market: {}", e);
        })?;

        match mkt {
            Some(mkt) => Ok(Some(Arc::new(mkt))),
            None => {
                info!("Cannot find market '{}'", key.id);
                Ok(None)
            }
        }
    }

    /// Replaces the price of a cached market in place; returns whether the market was cached.
    ///
    /// The conversion rates derived from the market are dropped even when it is no longer
    /// cached (non-FX markets expire after [`MARKET_CACHE_TTL`]), as the rates never expire.
    /// Callers store the price first, so a rate recomputed afterwards reads the new price.
    pub fn set_price(&self, key: &MarketKey, price: Price) -> bool {
        let _guard = self.invalidation_lock.write();
        let cached = self.cached_market(key);
        if let Some(market) = &cached {
            let mut updated = market.as_ref().clone();
            updated.set_price(price);
            self.market_cache_for(&updated)
                .insert(key.clone(), Arc::new(updated));
        }

        self.invalidate_dependent_rates(std::slice::from_ref(key));

        cached.is_some()
    }

    pub async fn get_conversion_rate(&self, cmd: ConversionRateQuery) -> Result<Option<Price>> {
        let (base, quote) = (cmd.base.id(), cmd.quote.id());
        let pair = (base.clone(), quote.clone());

        if let Some(price) =
            observe_cache_lookup(CacheName::ConversionRate, self.pricers.get(&pair))
        {
            return Ok(Some(price));
        }

        let epoch = self.rate_epoch.load(Ordering::Acquire);
        if let Some((price, deps)) = self
            .compute_conversion_rate(
                ConversionSide::new(base, cmd.base.provider()),
                ConversionSide::new(quote, cmd.quote.provider()),
            )
            .await?
        {
            self.cache_loaded_rate(epoch, pair, price, deps);
            Ok(Some(price))
        } else {
            Ok(None)
        }
    }

    /// Publishes a rate and its dependencies only if no invalidation occurred during its load.
    fn cache_loaded_rate(
        &self,
        epoch: u64,
        pair: (AssetId, AssetId),
        price: Price,
        deps: Vec<MarketKey>,
    ) {
        let _guard = self.invalidation_lock.read();
        if self.rate_epoch.load(Ordering::Acquire) == epoch {
            let mut price_deps = self.price_deps.write();
            for dep in deps {
                price_deps.entry(dep).or_default().push(pair.clone());
            }
            self.pricers.insert(pair, price);
        }
    }

    /// Derives the rate of `base` in `quote`, with the markets it depends on.
    ///
    /// Every market the derivation can use is loaded with one lookup, then the
    /// precedence (direct, inverse, triangulation through USD) is applied in memory.
    async fn compute_conversion_rate(
        &self,
        base: ConversionSide<'_>,
        quote: ConversionSide<'_>,
    ) -> Result<Option<(Price, Vec<MarketKey>)>> {
        // Base/base => 1.
        if base.id == quote.id {
            return Ok(Some((Price::new(1., Timestamp::now()), vec![])));
        }

        let (base, quote) = (base.normalized(), quote.normalized());
        let usd = ConversionSide::new(USD, Provider::YF);
        let candidates = [
            base.market_key(&quote),
            quote.market_key(&base),
            base.market_key(&usd),
            usd.market_key(&base),
            usd.market_key(&quote),
            quote.market_key(&usd),
        ];
        let markets = self.get_markets(&candidates).await?;
        let rate = select_conversion_rate(&base, &quote, &markets);
        if rate.is_none() {
            warn!(
                base = base.id,
                quote = quote.id,
                "Price not available for the pair"
            );
        }
        Ok(rate)
    }

    /// Loads several markets, serving cached ones and fetching the others with one query.
    ///
    /// Unknown markets are absent from the result. Loaded markets are cached unless the
    /// market cache was invalidated meanwhile.
    async fn get_markets(&self, keys: &[MarketKey]) -> Result<HashMap<MarketKey, Arc<Market>>> {
        let generation = self.market_cache_generation.load(Ordering::Acquire);
        let mut found = HashMap::with_capacity(keys.len());
        let mut missing = Vec::new();
        let mut seen = HashSet::with_capacity(keys.len());
        for key in keys {
            let cached = self.lookup_market(key);
            if seen.insert(key) {
                record_market_cache_lookup(cached.is_some());
            }
            match cached {
                Some(market) => {
                    found.insert(key.clone(), market);
                }
                None => missing.push(key.clone()),
            }
        }
        if missing.is_empty() {
            return Ok(found);
        }

        let loaded = self.repo.find_markets(&missing).await?;
        let _guard = self.invalidation_lock.read();
        let cacheable = self.market_cache_generation.load(Ordering::Acquire) == generation;
        for market in loaded.into_iter().flatten() {
            let market = Arc::new(market);
            if cacheable {
                self.market_cache_for(&market)
                    .insert(market.key(), market.clone());
            }
            found.insert(market.key(), market);
        }
        Ok(found)
    }
}

/// Identifier of the pivot currency of triangulated rates.
const USD: &str = "usd";

/// One side of a conversion: an asset id and the provider that lists the asset.
#[derive(Debug, Clone, Copy)]
struct ConversionSide<'a> {
    id: &'a str,
    provider: Provider,
}

impl<'a> ConversionSide<'a> {
    fn new(id: &'a str, provider: Provider) -> Self {
        Self { id, provider }
    }

    /// The side as its markets are listed (staked variants trade as the base asset).
    fn normalized(self) -> Self {
        Self {
            id: normalized_asset(self.id),
            provider: self.provider,
        }
    }

    /// Key of the market that prices this side in `quote`: it lives under this side's provider.
    fn market_key(&self, quote: &ConversionSide<'_>) -> MarketKey {
        MarketKey::new(self.provider, market_id(self.id, quote.id))
    }
}

/// Applies the conversion precedence to already loaded markets: the direct market, then
/// its inverse, then a triangulation through USD (base to USD, then USD to quote or the
/// inverse of quote to USD). Returns the rate with the keys of the markets it uses.
fn select_conversion_rate(
    base: &ConversionSide<'_>,
    quote: &ConversionSide<'_>,
    markets: &HashMap<MarketKey, Arc<Market>>,
) -> Option<(Price, Vec<MarketKey>)> {
    let usd = ConversionSide::new(USD, Provider::YF);
    let priced = |key: MarketKey| {
        markets
            .get(&key)
            .and_then(|m| m.price().map(|px| (key, px)))
    };

    if let Some((key, px)) = priced(base.market_key(quote)) {
        return Some((px, vec![key]));
    }
    if let Some((key, px)) = priced(quote.market_key(base)) {
        return Some((Price::new(1. / px.price, px.ts), vec![key]));
    }

    let (base_usd_key, base_usd) = priced(base.market_key(&usd)).or_else(|| {
        priced(usd.market_key(base)).map(|(key, px)| (key, Price::new(1. / px.price, px.ts)))
    })?;

    if let Some((key, px)) = priced(usd.market_key(quote)) {
        let rate = Price::new(base_usd.price * px.price, base_usd.ts.min(px.ts));
        return Some((rate, vec![base_usd_key, key]));
    }
    let (key, px) = priced(quote.market_key(&usd))?;
    let rate = Price::new(base_usd.price / px.price, base_usd.ts.min(px.ts));
    Some((rate, vec![base_usd_key, key]))
}

/// Key of the stored market that prices a crypto asset in [`CRYPTO_QUOTE_CURRENCY`].
fn crypto_market_key(asset: &AssetRef) -> MarketKey {
    MarketKey::kraken(market_id(
        &asset.symbol().to_lowercase(),
        CRYPTO_QUOTE_CURRENCY,
    ))
}

/// Builds the quote of a Kraken crypto asset from its stored market, if there is one.
///
/// Markets are keyed by provider, so a same-named market of another provider (such as
/// the fiat `eur/usd`) never answers a `kraken:` reference.
fn stored_crypto_quote(asset: &AssetRef, stored: &HashMap<MarketKey, StoredQuote>) -> PriceQuote {
    match stored.get(&crypto_market_key(asset)) {
        Some(market) => PriceQuote::from_stored(asset.clone(), CRYPTO_QUOTE_LABEL, market),
        None => PriceQuote::failed(
            asset.clone(),
            PriceFailure::unavailable(format!(
                "Kraken lists no {}/{} market",
                asset.symbol(),
                CRYPTO_QUOTE_LABEL
            )),
        ),
    }
}

/// The quote of a Yahoo symbol with no stored market and no price from Yahoo.
fn no_market_quote(asset: AssetRef) -> PriceQuote {
    let failure = PriceFailure::unavailable(format!("no market is stored for {}", asset.symbol()));
    PriceQuote::failed(asset, failure)
}

/// Builds the quote of an unstored Yahoo symbol from what Yahoo said about it.
fn unstored_price_quote(asset: &AssetRef, cached: Option<UnstoredQuote>) -> PriceQuote {
    match cached {
        Some(quote) => PriceQuote {
            asset: asset.clone(),
            provider: Provider::YF,
            currency: Some(quote.currency),
            price: Some(quote.price),
            observed_at: quote.observed_at,
            // A cached quote keeps the time it was fetched at, so `fetchedAt` never
            // claims more freshness than the value has.
            fetched_at: Some(quote.fetched_at),
            source: Some(QuoteSource::Provider),
            status: QuoteStatus::Usable,
            failure: None,
            failed_at: None,
        },
        None => PriceQuote::failed(
            asset.clone(),
            PriceFailure::unavailable("Yahoo cannot price the symbol"),
        ),
    }
}

/// Maps an asset id to the id its markets are listed under (staked variants trade as the base asset).
fn normalized_asset(id: &str) -> &str {
    static NORMALIZED: LazyLock<HashMap<&'static str, &'static str>> =
        LazyLock::new(|| [("eth2", "eth"), ("eth2.s", "eth")].into_iter().collect());

    NORMALIZED.get(id).copied().unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use sqlx::PgPool;

    use super::*;
    use crate::{
        app::domain::{
            entity::{Crypto, Fiat},
            market_quote::{QuoteSource, QuoteStatus},
        },
        error::DcaError,
        ports::outbound::{
            adapter::MockListedQuoteProvider,
            repository::market_data::{MarketPriceFailure, MarketPriceUpdate},
        },
    };

    fn crypto(id: &str) -> Asset {
        Asset::Crypto(Crypto::new_with_id(id.into()))
    }

    fn fiat(id: &str) -> Asset {
        Asset::Fiat(Fiat::new(id.into(), id.to_uppercase()))
    }

    /// Stores every asset and market (quote is always the fiat `eur`) and returns a service
    /// whose non-FX cache holds `capacity` markets.
    async fn service_with(
        pool: PgPool,
        capacity: u64,
        markets: &[(&str, &str)],
    ) -> MarketDataService {
        let repo = Arc::new(MarketDataRepository::new(pool));
        for (base, quote) in markets {
            for asset in [base, quote] {
                let asset = if ["eur", "usd", "gbp"].contains(asset) {
                    fiat(asset)
                } else {
                    crypto(asset)
                };
                repo.store_asset(&asset).await.unwrap();
            }
            let (b, q) = (
                repo.find_asset(&base.to_string()).await.unwrap().unwrap(),
                repo.find_asset(&quote.to_string()).await.unwrap().unwrap(),
            );
            let market = Market::new(
                market_id(base, quote),
                b,
                q,
                Some(Price::new(1., Timestamp::now())),
            );
            repo.store_market(&market).await.unwrap();
        }
        MarketDataService::with_last_price_capacity(repo, capacity)
    }

    /// The key of the market `id` (`btc/eur`): fiat bases are Yahoo markets, others Kraken's.
    fn key(id: &str) -> MarketKey {
        let base = id.split('/').next().unwrap();
        if ["eur", "usd", "gbp"].contains(&base) {
            MarketKey::yahoo(id)
        } else {
            MarketKey::kraken(id)
        }
    }

    fn cached(service: &MarketDataService, id: &str) -> bool {
        service.cached_market(&key(id)).is_some()
    }

    /// Builds a service for cache-only tests without opening a database connection.
    fn cache_test_service() -> MarketDataService {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/dcapal")
            .unwrap();
        MarketDataService::new(Arc::new(MarketDataRepository::new(pool)))
    }

    /// GIVEN cached FX and non-FX markets and a repeated candidate,
    /// WHEN a batch reads them and a cached absent quote is read,
    /// THEN physical probes and distinct market lookups have separate counts, and absence is a hit.
    #[tokio::test]
    async fn cache_metrics_distinguish_probes_candidates_and_cached_absence() {
        use crate::app::infra::stats::{
            CACHE_LOOKUPS_TOTAL, MARKET_CACHE_LOOKUPS_TOTAL, test_metrics::TestRecorder,
        };

        let service = cache_test_service();
        let fx = Market::new(market_id("usd", "eur"), fiat("usd"), fiat("eur"), None);
        let other = Market::new(market_id("btc", "eur"), crypto("btc"), fiat("eur"), None);
        let (fx_key, other_key) = (fx.key(), other.key());
        service.fx_markets.insert(fx_key.clone(), Arc::new(fx));
        service.markets.insert(other_key.clone(), Arc::new(other));
        let absent = key("missing/eur");
        service.quote_cache.insert(absent.clone(), None);

        let recorder = TestRecorder::default();
        let _guard = metrics::set_default_local_recorder(&recorder);
        let found = service
            .get_markets(&[fx_key.clone(), other_key.clone(), other_key])
            .await
            .unwrap();
        assert_eq!(found.len(), 2);
        assert!(service.stored_quotes(&[absent]).await.unwrap().is_empty());
        assert_eq!(recorder.counter_value(CACHE_LOOKUPS_TOTAL), 6);
        assert_eq!(recorder.counter_value(MARKET_CACHE_LOOKUPS_TOTAL), 2);
        let keys = recorder.counter_registrations();
        let has_labels = |cache: &str, outcome: &str| {
            keys.iter().any(|key| {
                key.name() == CACHE_LOOKUPS_TOTAL
                    && key
                        .labels()
                        .any(|label| label.key() == "cache" && label.value() == cache)
                    && key
                        .labels()
                        .any(|label| label.key() == "outcome" && label.value() == outcome)
            })
        };
        assert!(has_labels("fx_market", "hit"));
        assert!(has_labels("fx_market", "miss"));
        assert!(has_labels("market", "hit"));
        assert!(has_labels("stored_quote", "hit"));
    }

    /// GIVEN catalog and rate loads started before invalidation,
    /// WHEN those loads finish after invalidation,
    /// THEN neither stale entries nor their dependency indexes are published.
    #[tokio::test]
    async fn invalidation_rejects_late_catalog_and_rate_loads() {
        let service = cache_test_service();
        let catalog_epoch = service.catalog_epoch.load(Ordering::Acquire);
        let rate_epoch = service.rate_epoch.load(Ordering::Acquire);
        service.invalidate_asset_cache();
        service.invalidate_markets(&[key("usd/eur")]);
        service.cache_loaded_catalog(catalog_epoch, AssetKind::Crypto, Arc::new(vec![]));
        let pair = ("usd".to_string(), "eur".to_string());
        service.cache_loaded_rate(
            rate_epoch,
            pair.clone(),
            Price::new(1., Timestamp::now()),
            vec![key("usd/eur")],
        );
        assert!(!service.assets_cache.contains_key(&AssetKind::Crypto));
        assert!(!service.pricers.contains_key(&pair));
        assert!(service.price_deps.read().is_empty());
    }

    /// GIVEN a bounded cache of two entries and several FX markets,
    /// WHEN more markets than the capacity are loaded,
    /// THEN every FX market stays cached while the least recently used other market is evicted.
    #[sqlx::test(migrations = "../../migrations")]
    async fn fx_markets_are_never_evicted_and_others_are_lru(pool: PgPool) {
        let service = service_with(
            pool,
            2,
            &[
                ("usd", "eur"),
                ("eur", "usd"),
                ("btc", "eur"),
                ("eth", "eur"),
                ("ltc", "eur"),
            ],
        )
        .await;
        let get = |id: &'static str| async {
            service.get_market(&key(id)).await.unwrap().unwrap();
            service.markets.run_pending_tasks();
        };

        get("usd/eur").await;
        get("eur/usd").await;
        get("btc/eur").await;
        get("eth/eur").await;
        // Reading btceur again makes etheur the least recently used entry.
        get("btc/eur").await;
        get("ltc/eur").await;
        service.fx_markets.run_pending_tasks();

        assert!(cached(&service, "usd/eur") && cached(&service, "eur/usd"));
        assert!(cached(&service, "btc/eur") && cached(&service, "ltc/eur"));
        assert!(!cached(&service, "eth/eur"));
        assert_eq!(service.markets.entry_count(), 2);
    }

    /// GIVEN cached FX and non-FX markets, WHEN the price worker sets a new price,
    /// THEN each market keeps its cache and holds the new price in place.
    #[sqlx::test(migrations = "../../migrations")]
    async fn set_price_replaces_the_cached_price_in_place(pool: PgPool) {
        let service = service_with(pool, 10, &[("usd", "eur"), ("btc", "eur")]).await;
        for id in ["usd/eur", "btc/eur"] {
            service.get_market(&key(id)).await.unwrap();
        }

        let fresh = Price::new(42., Timestamp::now());
        assert!(service.set_price(&key("usd/eur"), fresh));
        assert!(service.set_price(&key("btc/eur"), fresh));
        assert!(!service.set_price(&key("unknown/eur"), fresh));

        assert!(
            service.fx_markets.contains_key(&key("usd/eur"))
                && !service.markets.contains_key(&key("usd/eur"))
        );
        assert!(
            service.markets.contains_key(&key("btc/eur"))
                && !service.fx_markets.contains_key(&key("btc/eur"))
        );
        let market = service.get_market(&key("usd/eur")).await.unwrap().unwrap();
        assert_eq!(market.price().unwrap().price, 42.);
    }

    /// GIVEN cached markets of both kinds, WHEN reconciliation invalidates the whole market cache
    /// or deleted markets, THEN they are reloaded from the database on the next lookup.
    #[sqlx::test(migrations = "../../migrations")]
    async fn invalidation_clears_both_caches(pool: PgPool) {
        let service = service_with(pool, 10, &[("usd", "eur"), ("btc", "eur")]).await;
        for id in ["usd/eur", "btc/eur"] {
            service.get_market(&key(id)).await.unwrap();
        }

        service.invalidate_markets(&[key("btc/eur")]);
        assert!(cached(&service, "usd/eur") && !cached(&service, "btc/eur"));

        service.invalidate_market_cache();
        assert!(!cached(&service, "usd/eur"));
        assert!(service.get_market(&key("usd/eur")).await.unwrap().is_some());
    }

    /// GIVEN a cached market and a synthetic conversion rate that depends on it,
    /// WHEN the deleted market is invalidated,
    /// THEN the market and its dependent conversion rate are no longer cached.
    #[sqlx::test(migrations = "../../migrations")]
    async fn invalidating_a_market_removes_it_and_dependent_conversion_rates(pool: PgPool) {
        let service = service_with(pool, 10, &[("uni", "eur")]).await;
        let market_id = key("uni/eur");
        let dependency = ("uni".to_string(), "eur".to_string());
        service.get_market(&market_id).await.unwrap();
        service
            .pricers
            .insert(dependency.clone(), Price::new(1., Timestamp::now()));
        service
            .price_deps
            .write()
            .insert(market_id.clone(), vec![dependency.clone()]);

        service.invalidate_markets(std::slice::from_ref(&market_id));

        assert!(!cached(&service, "uni/eur"));
        assert!(!service.pricers.contains_key(&dependency));
        assert!(!service.price_deps.read().contains_key(&market_id));
    }

    /// GIVEN EUR/GBP is converted by triangulating through `eur/usd` and `gbp/usd`
    /// (no direct, inverse or `usd{quote}` market exists),
    /// WHEN the price worker refreshes `gbpusd`,
    /// THEN the cached EUR/GBP rate that depended on it is dropped.
    #[sqlx::test(migrations = "../../migrations")]
    async fn triangulated_rate_through_the_quote_usd_market_depends_on_both_usd_markets(
        pool: PgPool,
    ) {
        let service = service_with(pool, 10, &[("eur", "usd"), ("gbp", "usd")]).await;
        let query = ConversionRateQuery {
            base: fiat("eur"),
            quote: fiat("gbp"),
        };
        let pair = ("eur".to_string(), "gbp".to_string());
        assert!(service.get_conversion_rate(query).await.unwrap().is_some());
        assert!(service.pricers.contains_key(&pair));

        service.get_market(&key("gbp/usd")).await.unwrap();
        service.set_price(&key("gbp/usd"), Price::new(2., Timestamp::now()));

        assert!(!service.pricers.contains_key(&pair));
    }

    /// GIVEN a conversion rate cached from a crypto market that has since expired from the
    /// bounded market cache (while the rate itself never expires),
    /// WHEN the price worker stores a new price for that market and calls `set_price`,
    /// THEN the stale rate is dropped and the next conversion reads the new price.
    #[sqlx::test(migrations = "../../migrations")]
    async fn set_price_drops_rates_of_a_market_that_expired_from_the_cache(pool: PgPool) {
        let service = service_with(pool, 10, &[("btc", "eur")]).await;
        let market = key("btc/eur");
        let query = || ConversionRateQuery {
            base: crypto("btc"),
            quote: fiat("eur"),
        };
        let rate = |price: Option<Price>| price.map(|p| p.price);
        assert_eq!(
            rate(service.get_conversion_rate(query()).await.unwrap()),
            Some(1.)
        );

        // Only the bounded market cache expires; invalidate_markets would drop the rates too.
        service.markets.invalidate(&market);
        let fresh = Price::new(5., Timestamp::now());
        service
            .repo
            .upsert_prices(&[MarketPriceUpdate {
                key: &market,
                price: fresh,
            }])
            .await
            .unwrap();
        assert!(!service.set_price(&market, fresh));

        assert_eq!(
            rate(service.get_conversion_rate(query()).await.unwrap()),
            Some(5.)
        );
    }

    /// Stores the catalog assets `btc`, `eur` and `usd` and returns a service on `pool`.
    async fn quote_service(pool: PgPool) -> (MarketDataService, Arc<MarketDataRepository>) {
        let repo = Arc::new(MarketDataRepository::new(pool));
        for asset in [crypto("btc"), fiat("eur"), fiat("usd")] {
            repo.store_asset(&asset).await.unwrap();
        }
        (MarketDataService::new(repo.clone()), repo)
    }

    async fn store_priced(repo: &MarketDataRepository, base: &str, quote: &str, price: f64) {
        let find = |id: &str| {
            let id = id.to_string();
            async move { repo.find_asset(&id).await.unwrap().unwrap() }
        };
        let market = Market::new(
            market_id(base, quote),
            find(base).await,
            find(quote).await,
            Some(Price::new(
                price,
                Timestamp::from_second(1_700_000_000).unwrap(),
            )),
        );
        repo.store_market(&market).await.unwrap();
    }

    fn kraken(symbol: &str) -> AssetRef {
        AssetRef::new(Provider::Kraken, symbol)
    }

    /// GIVEN a storage that fails,
    /// WHEN a market is looked up,
    /// THEN the storage failure is returned instead of "market not found".
    #[sqlx::test(migrations = "../../migrations")]
    async fn market_lookup_reports_storage_failures(pool: PgPool) {
        let (service, _) = quote_service(pool.clone()).await;
        pool.close().await;

        let result = service.get_market(&key("btc/usd")).await;

        assert!(
            matches!(result, Err(DcaError::DatabaseError(_))),
            "{result:?}"
        );
    }

    /// GIVEN stored BTC/USD with a price, ETH-like markets that were never priced or
    /// do not exist, and a refresh failure recorded for BTC/USD,
    /// WHEN Kraken asset prices are requested,
    /// THEN the price is usable from the provider, then last known with the failure,
    /// and unpriced or unknown markets are pending or unavailable.
    #[sqlx::test(migrations = "../../migrations")]
    async fn kraken_prices_show_provenance_and_failures(pool: PgPool) {
        let (service, repo) = quote_service(pool).await;
        store_priced(&repo, "btc", "usd", 44_000.25).await;
        let refs = [kraken("btc"), kraken("doge")];

        let fresh = service.current_prices(&refs).await.unwrap();

        assert_eq!(fresh[0].price, Some(44_000.25));
        assert_eq!(fresh[0].currency.as_deref(), Some("USD"));
        assert_eq!(fresh[0].provider, Provider::Kraken);
        assert_eq!(
            (fresh[0].status, fresh[0].source),
            (QuoteStatus::Usable, Some(QuoteSource::Provider))
        );
        assert!(fresh[0].fetched_at.is_some() && fresh[0].observed_at.is_some());
        assert_eq!(fresh[1].status, QuoteStatus::Unavailable);
        assert_eq!(fresh[1].price, None);

        let id = key("btc/usd");
        let failure = PriceFailure::provider_error("Kraken answered HTTP 503");
        repo.record_price_failures(&[MarketPriceFailure {
            key: &id,
            failure: &failure,
        }])
        .await
        .unwrap();
        // The cached fresh quote is served until the writer invalidates it, as the price worker does.
        let cached = service.current_prices(&refs[..1]).await.unwrap();
        assert_eq!(cached[0].source, Some(QuoteSource::Provider));
        service.invalidate_quotes(std::slice::from_ref(&id));

        let stale = service.current_prices(&refs[..1]).await.unwrap();
        assert_eq!(stale[0].price, Some(44_000.25));
        assert_eq!(stale[0].source, Some(QuoteSource::LastKnown));
        assert_eq!(stale[0].failure, Some(failure));
        assert!(stale[0].failed_at.is_some());
    }

    /// Stores a Yahoo listed asset with its market, optionally priced, and returns the symbol.
    async fn store_listed_asset(
        pool: &PgPool,
        repo: &MarketDataRepository,
        symbol: &str,
        currency: &str,
        price: Option<f64>,
    ) {
        use crate::{
            app::domain::{
                asset::ResolvedAsset,
                listed::{ListedMarketSeed, ListedQuote},
                portfolio::AssetClass,
            },
            ports::outbound::repository::{
                asset::AssetDirectory, market_data::ListedMarketStore, postgres::SqlxAssetDirectory,
            },
        };
        let asset = ResolvedAsset {
            provider: Provider::YF,
            symbol: symbol.to_uppercase(),
            name: symbol.to_string(),
            currency: currency.to_string(),
            asset_class: AssetClass::Equity,
        };
        SqlxAssetDirectory::new(pool.clone())
            .upsert_resolved(std::slice::from_ref(&asset))
            .await
            .unwrap();
        repo.store_listed_markets(&[ListedMarketSeed {
            asset: AssetRef::new(Provider::YF, symbol),
            first_quote: price.map(|price| ListedQuote {
                price,
                currency: currency.to_string(),
                observed_at: Some(Timestamp::from_second(1_700_000_000).unwrap()),
            }),
        }])
        .await
        .unwrap();
    }

    /// GIVEN a stored priced Yahoo listed asset, one never priced, one unknown, and a
    /// Kraken asset,
    /// WHEN prices of all are requested,
    /// THEN the listed price is read from storage in its stored currency, the unpriced
    /// market is pending, the unknown symbol is unavailable (it alone is asked of Yahoo), and
    /// each answer keeps its own provider.
    #[sqlx::test(migrations = "../../migrations")]
    async fn yahoo_prices_are_read_from_storage_and_never_substituted(pool: PgPool) {
        let (service, repo) = quote_service(pool.clone()).await;
        // Yahoo cannot price the unknown symbol; it is the only symbol asked of Yahoo.
        let mut yahoo = MockListedQuoteProvider::new();
        yahoo
            .expect_fetch_quote()
            .withf(|symbol, _| symbol == "NOPE")
            .times(1)
            .returning(|_, _| Err(PriceFailure::unavailable("Yahoo does not list the symbol")));
        let service = service.with_listed_quote_provider(Arc::new(yahoo));
        store_listed_asset(&pool, &repo, "vwce.de", "EUR", Some(131.2)).await;
        store_listed_asset(&pool, &repo, "fresh", "USD", None).await;
        let refs = [
            AssetRef::new(Provider::YF, "vwce.de"),
            kraken("btc"),
            AssetRef::new(Provider::YF, "fresh"),
            AssetRef::new(Provider::YF, "nope"),
        ];

        let quotes = service.current_prices(&refs).await.unwrap();

        assert_eq!(
            quotes.iter().map(|q| q.asset.clone()).collect::<Vec<_>>(),
            refs
        );
        assert_eq!(
            (quotes[0].price, quotes[0].currency.as_deref()),
            (Some(131.2), Some("EUR"))
        );
        assert_eq!(quotes[0].provider, Provider::YF);
        assert_eq!(
            quotes[0].observed_at.map(|t| t.as_second()),
            Some(1_700_000_000)
        );
        assert_eq!(quotes[1].status, QuoteStatus::Unavailable);
        assert_eq!(quotes[2].status, QuoteStatus::Pending);
        assert_eq!(quotes[3].status, QuoteStatus::Unavailable);
    }

    /// GIVEN stored EUR/USD and GBP/USD prices, with a refresh failure on GBP/USD,
    /// WHEN the EUR/GBP rate is requested,
    /// THEN it is triangulated through USD from both stored legs and flagged last known.
    #[sqlx::test(migrations = "../../migrations")]
    async fn fx_rate_is_derived_from_stored_markets(pool: PgPool) {
        let (service, repo) = quote_service(pool).await;
        repo.store_asset(&fiat("gbp")).await.unwrap();
        store_priced(&repo, "eur", "usd", 1.25).await;
        store_priced(&repo, "gbp", "usd", 1.5).await;

        let rate = service.fx_rate("EUR", "GBP").await.unwrap();
        assert_eq!(
            rate.synthetic,
            crate::app::domain::market_quote::Synthetic::Triangulated
        );
        assert_eq!(rate.provider, Some(Provider::YF));
        assert_eq!(rate.source, Some(QuoteSource::Provider));

        let id = key("gbp/usd");
        let failure = PriceFailure::provider_error("HTTP 503");
        repo.record_price_failures(&[MarketPriceFailure {
            key: &id,
            failure: &failure,
        }])
        .await
        .unwrap();
        service.invalidate_quotes(std::slice::from_ref(&id));
        let stale = service.fx_rate("EUR", "GBP").await.unwrap();
        assert_eq!(stale.rate, rate.rate);
        assert_eq!(stale.source, Some(QuoteSource::LastKnown));
        assert_eq!(stale.failure, Some(failure));
    }

    /// GIVEN a listed asset whose quote is cached,
    /// WHEN the price worker records a new price and then a failure in place,
    /// THEN the cached quote shows them without a database read or an invalidation, and an
    /// entry that was never cached stays absent.
    #[sqlx::test(migrations = "../../migrations")]
    async fn listed_quotes_are_updated_in_place(pool: PgPool) {
        let (service, repo) = quote_service(pool.clone()).await;
        store_listed_asset(&pool, &repo, "aapl", "USD", Some(100.0)).await;
        let refs = [AssetRef::new(Provider::YF, "aapl")];
        service.current_prices(&refs).await.unwrap();
        let key = listed_quote_cache_key("AAPL");
        assert!(service.quote_cache.contains_key(&key));
        let (observed, fetched) = (
            Timestamp::from_second(1_800_000_000).unwrap(),
            Timestamp::from_second(1_800_000_100).unwrap(),
        );

        service.update_cached_listed_price("AAPL", 101.5, observed, fetched);
        service.update_cached_listed_price("MISSING", 1.0, observed, fetched);
        let fresh = service.current_prices(&refs).await.unwrap();
        assert_eq!(fresh[0].price, Some(101.5));
        assert_eq!(fresh[0].observed_at, Some(observed));
        assert_eq!(fresh[0].fetched_at, Some(fetched));
        assert_eq!(fresh[0].source, Some(QuoteSource::Provider));

        let failure = PriceFailure::provider_error("down");
        service.update_cached_listed_failure("AAPL", failure.clone(), fetched);
        let stale = service.current_prices(&refs).await.unwrap();
        assert_eq!(stale[0].price, Some(101.5));
        assert_eq!(stale[0].source, Some(QuoteSource::LastKnown));
        assert_eq!(stale[0].failure, Some(failure));
        assert!(
            !service
                .quote_cache
                .contains_key(&listed_quote_cache_key("MISSING"))
        );
    }

    /// GIVEN a stored fiat market `eur/usd` priced by Yahoo,
    /// WHEN the price of `kraken:EUR` is requested,
    /// THEN it is unavailable: a Kraken reference never resolves to another provider's market.
    #[sqlx::test(migrations = "../../migrations")]
    async fn kraken_references_never_resolve_to_fiat_markets(pool: PgPool) {
        let (service, repo) = quote_service(pool).await;
        store_priced(&repo, "eur", "usd", 1.25).await;

        let quotes = service.current_prices(&[kraken("eur")]).await.unwrap();

        assert_eq!(quotes[0].status, QuoteStatus::Unavailable);
        assert_eq!(quotes[0].price, None);
    }

    /// GIVEN a catalog that cannot be read,
    /// WHEN the asset list is requested,
    /// THEN the failure is returned and nothing is cached, so the next call can succeed.
    #[sqlx::test(migrations = "../../migrations")]
    async fn catalog_read_failures_are_errors_and_never_cached(pool: PgPool) {
        let (service, _) = quote_service(pool.clone()).await;
        pool.close().await;

        let first = service.get_assets_by_type(AssetKind::Crypto).await;
        let second = service.get_assets_by_type(AssetKind::Crypto).await;

        assert!(first.is_err() && second.is_err());
        assert!(!service.assets_cache.contains_key(&AssetKind::Crypto));
    }

    /// GIVEN a quote row read from storage before a writer invalidated its market,
    /// WHEN the (now stale) row is about to be cached,
    /// THEN it is not cached, whether the invalidation was of that market or of every market;
    /// a row read after the invalidation is cached.
    #[sqlx::test(migrations = "../../migrations")]
    async fn quotes_read_before_an_invalidation_are_not_cached(pool: PgPool) {
        let (service, _) = quote_service(pool).await;
        let id = key("btc/usd");
        let stale = Some(StoredQuote {
            base: "btc".into(),
            quote: "usd".into(),
            provider: Provider::Kraken,
            price: Some(1.0),
            observed_at: None,
            fetched_at: None,
            failure: None,
            failed_at: None,
        });

        for invalidate in [
            (|s: &MarketDataService, id: &MarketKey| s.invalidate_quotes(std::slice::from_ref(id)))
                as fn(&MarketDataService, &MarketKey),
            |s, _| s.invalidate_market_cache(),
        ] {
            let epoch = service.quote_epoch.load(Ordering::Acquire);
            invalidate(&service, &id);
            service.cache_loaded_quote(epoch, &id, &stale);
            assert!(service.quote_cache.get(&id).is_none());
        }

        let fresh_epoch = service.quote_epoch.load(Ordering::Acquire);
        service.cache_loaded_quote(fresh_epoch, &id, &stale);
        assert!(service.quote_cache.get(&id).is_some());
    }

    /// GIVEN stored markets and a service that has not read any of them,
    /// WHEN the cache is warmed up,
    /// THEN every catalog market is cached with one load, FX markets in the pinned cache, and a
    /// lookup is served from memory even after the rows are gone from the database.
    #[sqlx::test(migrations = "../../migrations")]
    async fn warm_up_caches_every_market_with_one_load(pool: PgPool) {
        let service = service_with(pool.clone(), 10, &[("usd", "eur"), ("btc", "eur")]).await;
        assert!(!cached(&service, "btc/eur"));

        assert_eq!(service.warm_up_market_cache().await.unwrap(), 2);
        sqlx::query("DELETE FROM market_price")
            .execute(&pool)
            .await
            .unwrap();

        assert!(cached(&service, "usd/eur") && cached(&service, "btc/eur"));
        assert!(service.fx_markets.contains_key(&key("usd/eur")));
        assert!(service.get_market(&key("btc/eur")).await.unwrap().is_some());
    }

    /// GIVEN a market that is not cached,
    /// WHEN it is looked up and then its database row changes,
    /// THEN the first lookup reads the database and caches the market (a miss populates), and
    /// the second is served from memory without reading it again.
    #[sqlx::test(migrations = "../../migrations")]
    async fn a_miss_populates_the_cache_and_the_next_lookup_reads_no_database(pool: PgPool) {
        let service = service_with(pool.clone(), 10, &[("btc", "eur")]).await;
        assert!(!cached(&service, "btc/eur"));

        let first = service.get_market(&key("btc/eur")).await.unwrap().unwrap();
        sqlx::query("UPDATE market_price SET price = 777")
            .execute(&pool)
            .await
            .unwrap();
        let second = service.get_market(&key("btc/eur")).await.unwrap().unwrap();

        assert!(cached(&service, "btc/eur"));
        assert_eq!(first.price().unwrap().price, 1.0);
        assert_eq!(second.price().unwrap().price, 1.0);
    }

    /// GIVEN a cached market,
    /// WHEN the price worker replaces its price in place and the database row then changes,
    /// THEN readers see the worker's price from memory: the write went through the cache and no
    /// later read of the database happened.
    #[sqlx::test(migrations = "../../migrations")]
    async fn worker_updates_are_served_from_the_cache_without_a_database_read(pool: PgPool) {
        let service = service_with(pool.clone(), 10, &[("btc", "eur")]).await;
        service.get_market(&key("btc/eur")).await.unwrap();

        assert!(service.set_price(&key("btc/eur"), Price::new(42., Timestamp::now())));
        sqlx::query("UPDATE market_price SET price = 777")
            .execute(&pool)
            .await
            .unwrap();

        let market = service.get_market(&key("btc/eur")).await.unwrap().unwrap();
        assert_eq!(market.price().unwrap().price, 42.);
    }

    /// GIVEN a Kraken market and a Yahoo market with the same id,
    /// WHEN each is looked up and the Yahoo one is invalidated,
    /// THEN each key reaches its own market, and invalidating one never evicts the other.
    #[sqlx::test(migrations = "../../migrations")]
    async fn markets_with_the_same_id_of_two_providers_are_cached_apart(pool: PgPool) {
        let repo = Arc::new(MarketDataRepository::new(pool.clone()));
        for asset in [crypto("eth"), fiat("usd"), fiat("eur")] {
            repo.store_asset(&asset).await.unwrap();
        }
        let kraken_eth = Market::new(
            "eth/usd".into(),
            crypto("eth"),
            fiat("usd"),
            Some(Price::new(3000., Timestamp::now())),
        );
        repo.store_market(&kraken_eth).await.unwrap();
        // A Yahoo market whose id equals the Kraken one: a Yahoo "ETH" listing quoted in USD.
        store_listed_asset(&pool, &repo, "eth", "USD", Some(30.0)).await;
        let service = MarketDataService::new(repo);

        let kraken = service
            .get_market(&MarketKey::kraken("eth/usd"))
            .await
            .unwrap();
        service.invalidate_markets(&[MarketKey::yahoo("eth/usd")]);

        assert_eq!(kraken.unwrap().price().unwrap().price, 3000.);
        assert!(service.markets.contains_key(&MarketKey::kraken("eth/usd")));
        // The catalog readers never return the Yahoo listing under that id.
        assert!(
            service
                .get_market(&MarketKey::yahoo("eth/usd"))
                .await
                .unwrap()
                .is_none()
        );
    }

    fn yahoo_quote(price: f64, currency: &str) -> crate::app::domain::listed::ListedQuote {
        crate::app::domain::listed::ListedQuote {
            price,
            currency: currency.to_string(),
            observed_at: Some(Timestamp::from_second(1_700_000_000).unwrap()),
        }
    }

    fn yahoo_ref(symbol: &str) -> AssetRef {
        AssetRef::new(Provider::YF, symbol)
    }

    /// The number of stored asset and market rows.
    async fn row_counts(pool: &PgPool) -> (i64, i64) {
        let assets = sqlx::query_scalar("SELECT COUNT(*) FROM assets_data")
            .fetch_one(pool)
            .await
            .unwrap();
        let markets = sqlx::query_scalar("SELECT COUNT(*) FROM market_price")
            .fetch_one(pool)
            .await
            .unwrap();
        (assets, markets)
    }

    /// GIVEN a Yahoo symbol with no stored market that Yahoo prices in pence,
    /// WHEN its price is requested twice,
    /// THEN Yahoo is asked once, the quote is normalized to pounds, nothing is stored, and the
    /// second quote comes from the short-lived cache with its original fetch time.
    #[sqlx::test(migrations = "../../migrations")]
    async fn an_unstored_symbol_is_asked_of_yahoo_once_and_kept_in_memory(pool: PgPool) {
        let (service, _) = quote_service(pool.clone()).await;
        let mut yahoo = MockListedQuoteProvider::new();
        yahoo
            .expect_fetch_quote()
            .withf(|symbol, wait| symbol == "NEW.L" && *wait == UNSTORED_QUOTE_MAX_WAIT)
            .times(1)
            .returning(|_, _| Ok(yahoo_quote(250.0, "GBp")));
        let service = service.with_listed_quote_provider(Arc::new(yahoo));
        let before = row_counts(&pool).await;

        let first = service.current_prices(&[yahoo_ref("new.l")]).await.unwrap();
        let second = service.current_prices(&[yahoo_ref("new.l")]).await.unwrap();

        assert_eq!(
            (
                first[0].price,
                first[0].currency.as_deref(),
                first[0].status
            ),
            (Some(2.5), Some("GBP"), QuoteStatus::Usable)
        );
        assert_eq!(first, second);
        assert_eq!(row_counts(&pool).await, before);
        service.unstored_quotes.run_pending_tasks();
        assert_eq!(service.unstored_quotes.entry_count(), 1);
    }

    /// GIVEN Yahoo cannot price an unstored symbol,
    /// WHEN it is requested twice,
    /// THEN both answers are `unavailable` and Yahoo is asked once: the absence of a price is
    /// kept as a `None` entry in the same cache.
    #[sqlx::test(migrations = "../../migrations")]
    async fn a_symbol_yahoo_cannot_price_is_cached_as_absent(pool: PgPool) {
        let (service, _) = quote_service(pool).await;
        let mut yahoo = MockListedQuoteProvider::new();
        yahoo
            .expect_fetch_quote()
            .times(1)
            .returning(|_, _| Err(PriceFailure::unavailable("Yahoo does not list the symbol")));
        let service = service.with_listed_quote_provider(Arc::new(yahoo));

        for _ in 0..2 {
            let quotes = service.current_prices(&[yahoo_ref("nope")]).await.unwrap();
            assert_eq!(quotes[0].status, QuoteStatus::Unavailable);
        }

        assert_eq!(service.unstored_quotes.get(&yahoo_ref("nope")), Some(None));
    }

    /// GIVEN our own Yahoo limiter is saturated, then Yahoo is down, then it answers,
    /// WHEN an unstored symbol is requested each time,
    /// THEN the first is `busy` (retry shortly, never a provider outage), the second a
    /// provider error, the third a price, and only the price is remembered.
    #[sqlx::test(migrations = "../../migrations")]
    async fn busy_and_outage_answers_are_distinct_and_never_remembered(pool: PgPool) {
        let (service, _) = quote_service(pool).await;
        let mut yahoo = MockListedQuoteProvider::new();
        let mut answers = vec![
            Err(PriceFailure::busy("Yahoo rate limit reached; retry later")),
            Err(PriceFailure::provider_error("Yahoo answered HTTP 503")),
            Ok(yahoo_quote(10.0, "USD")),
        ]
        .into_iter();
        yahoo
            .expect_fetch_quote()
            .times(3)
            .returning(move |_, _| answers.next().unwrap());
        let service = service.with_listed_quote_provider(Arc::new(yahoo));
        let asset = [yahoo_ref("flaky")];

        let busy = service.current_prices(&asset).await.unwrap();
        assert_eq!(busy[0].status, QuoteStatus::Busy);
        assert_eq!(
            busy[0].failure.as_ref().map(|f| f.kind),
            Some(FailureKind::Busy)
        );
        service.unstored_quotes.run_pending_tasks();
        assert_eq!(service.unstored_quotes.entry_count(), 0);

        let outage = service.current_prices(&asset).await.unwrap();
        assert_eq!(outage[0].status, QuoteStatus::ProviderError);
        assert_eq!(service.unstored_quotes.entry_count(), 0);

        let priced = service.current_prices(&asset).await.unwrap();
        assert_eq!(priced[0].status, QuoteStatus::Usable);
    }

    /// GIVEN stored Yahoo assets (priced, never priced, and one stored without a market because
    /// it has no currency) and a Yahoo that fails the test on any request,
    /// WHEN their prices are requested,
    /// THEN none of them reaches Yahoo: the unpriced market is pending and the asset without a
    /// market is unavailable.
    #[sqlx::test(migrations = "../../migrations")]
    async fn a_stored_asset_never_makes_a_yahoo_request(pool: PgPool) {
        use crate::{
            app::domain::{asset::ResolvedAsset, portfolio::AssetClass},
            ports::outbound::repository::{asset::AssetDirectory, postgres::SqlxAssetDirectory},
        };
        let (service, repo) = quote_service(pool.clone()).await;
        let mut yahoo = MockListedQuoteProvider::new();
        yahoo.expect_fetch_quote().never();
        let service = service.with_listed_quote_provider(Arc::new(yahoo));
        store_listed_asset(&pool, &repo, "priced", "EUR", Some(5.0)).await;
        store_listed_asset(&pool, &repo, "unpriced", "EUR", None).await;
        SqlxAssetDirectory::new(pool.clone())
            .upsert_resolved(&[ResolvedAsset {
                provider: Provider::YF,
                symbol: "NOCCY".into(),
                name: "No currency".into(),
                currency: String::new(),
                asset_class: AssetClass::Equity,
            }])
            .await
            .unwrap();

        let quotes = service
            .current_prices(&[
                yahoo_ref("priced"),
                yahoo_ref("unpriced"),
                yahoo_ref("noccy"),
            ])
            .await
            .unwrap();

        assert_eq!(
            quotes.iter().map(|q| q.status).collect::<Vec<_>>(),
            [
                QuoteStatus::Usable,
                QuoteStatus::Pending,
                QuoteStatus::Unavailable
            ]
        );
    }

    /// GIVEN an unstored symbol and a Yahoo that fails the test on any request,
    /// WHEN the stored-only read (used by imports) asks for it,
    /// THEN it is unavailable and Yahoo is not contacted.
    #[sqlx::test(migrations = "../../migrations")]
    async fn stored_prices_never_ask_yahoo(pool: PgPool) {
        let (service, _) = quote_service(pool).await;
        let mut yahoo = MockListedQuoteProvider::new();
        yahoo.expect_fetch_quote().never();
        let service = service.with_listed_quote_provider(Arc::new(yahoo));

        let quotes = service.stored_prices(&[yahoo_ref("new")]).await.unwrap();

        assert_eq!(quotes[0].status, QuoteStatus::Unavailable);
    }

    /// GIVEN more unstored symbols than the cache holds,
    /// WHEN they are all quoted,
    /// THEN the cache stays within its capacity (the oldest entries are evicted).
    #[test]
    fn the_unstored_quote_cache_is_bounded() {
        let cache: Cache<AssetRef, Option<UnstoredQuote>> =
            Cache::builder().max_capacity(3).build();
        for i in 0..10 {
            cache.insert(yahoo_ref(&format!("s{i}")), None);
        }
        cache.run_pending_tasks();

        assert!(cache.entry_count() <= 3);
        assert_eq!(UNSTORED_QUOTE_CAPACITY, 10_000);
        assert_eq!(UNSTORED_QUOTE_TTL, Duration::from_secs(60));
    }
}
