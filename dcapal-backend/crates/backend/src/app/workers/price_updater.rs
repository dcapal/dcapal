use std::{sync::Arc, time::Duration};

use jiff::Timestamp;
use strum::IntoEnumIterator;
use tracing::{error, info, warn};

use crate::{
    AppContext,
    app::{
        domain::{
            asset::AssetRef,
            entity::{Market, MarketKey, Price},
            listed::{
                ListedMarket, ListedMarketSeed, ListedQuote, listed_quote_cache_key, major_currency,
            },
            market_data_utils::{fetch_market_price, price_provider_for},
            market_quote::{FailureKind, PriceFailure},
            portfolio::Provider,
        },
        infra::{
            stats::{
                PassOutcome, PriceFeed, PriceState, RefreshResult, Worker, WorkerRunning,
                record_price_pass, record_price_refresh, record_worker_tick, set_stored_prices,
                set_worker_last_success,
            },
            utils::{StopToken, should_stop},
        },
        services::market_data::MarketDataService,
    },
    config::PriceProvider,
    error::{ErrorChain, Result},
    ports::outbound::{
        adapter::{Admission, AsYahooMarket, PriceProviders, YahooProvider},
        repository::market_data::{
            ListedMarketStore, MarketDataRepository, MarketPriceFailure, MarketPriceUpdate,
        },
    },
};

/// Pause after each market of a pass (about two markets per second).
const MARKET_PACING: Duration = Duration::from_millis(500);

/// How long after its last refresh a stored price counts as `outdated` in the metrics.
const STORED_PRICE_OUTDATED_AFTER: Duration = Duration::from_secs(60 * 60);

/// Number of fetched prices written to the database by a single flush.
const FLUSH_BATCH_SIZE: usize = 50;

/// Yahoo listed-asset quote requests per second when the configuration does not say
/// (a pause of 200 ms between two requests), which leaves most of the shared Yahoo limiter
/// budget to user-facing lookups. A pass lasts about `listings / rate`: five minutes for
/// 1,500 listings, about 33 minutes for 10,000.
pub const DEFAULT_LISTED_REFRESH_PER_SECOND: u32 = 5;

/// Number of listed-asset results written to the database by a single flush. Smaller than
/// [`FLUSH_BATCH_SIZE`] so a fetched price waits only about five seconds in memory.
const LISTED_FLUSH_BATCH_SIZE: usize = 25;

/// Number of consecutive provider errors (HTTP 429, 403, timeouts, 5xx) after which a
/// listed pass gives up: Yahoo is refusing or unreachable, and asking for the remaining
/// listings only prolongs the refusal. `unavailable` and `malformed` answers do not count.
const LISTED_PROVIDER_ERROR_LIMIT: usize = 10;

/// How long the listed loop waits after a pass gave up, instead of its usual period.
const LISTED_BACKOFF: Duration = Duration::from_secs(15 * 60);

/// How long a listing whose last refresh failed as `unavailable` (Yahoo knows no usable
/// price for the symbol) is left alone before it is asked about again.
const LISTED_UNAVAILABLE_RETRY: Duration = Duration::from_secs(24 * 60 * 60);

/// Tuning of one listed-asset pass.
#[derive(Debug, Clone, Copy)]
pub struct ListedPassPolicy {
    /// Pause between two quote requests.
    pub pacing: Duration,
    /// Consecutive provider errors that end the pass early.
    pub provider_error_limit: usize,
    /// How long an `unavailable` listing is skipped.
    pub unavailable_retry: Duration,
}

impl ListedPassPolicy {
    /// The values used in production at the default request rate.
    pub const PRODUCTION: Self = Self::at_rate(DEFAULT_LISTED_REFRESH_PER_SECOND);

    /// The production values at `per_second` quote requests per second. `0` is no rate at
    /// all: the pass would never run, so there is no policy.
    pub const fn at_rate(per_second: u32) -> Self {
        Self {
            pacing: Duration::from_millis(
                1000 / (if per_second == 0 { 1 } else { per_second }) as u64,
            ),
            provider_error_limit: LISTED_PROVIDER_ERROR_LIMIT,
            unavailable_retry: LISTED_UNAVAILABLE_RETRY,
        }
    }

    /// The policy for the configured request rate, or `None` when `per_second` is `0`
    /// (the listed worker is switched off).
    pub fn for_rate(per_second: u32) -> Option<Self> {
        (per_second > 0).then(|| Self::at_rate(per_second))
    }
}

/// How a listed pass ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListedPassOutcome {
    /// Every due listing was asked about.
    Completed,
    /// Too many consecutive provider errors: the rest of the listings were left for the
    /// next pass.
    GaveUp,
}

/// Worker periodically updating market prices. As of today, prices are
/// refreshed every 5 minutes.
pub struct PriceUpdaterWorker {
    period: Duration,
    market_data_service: Arc<MarketDataService>,
    market_data_repo: Arc<MarketDataRepository>,
    price_provider: PriceProvider,
    providers: Arc<PriceProviders>,
    /// How listed passes are paced; `None` when the listed worker is switched off.
    listed_policy: Option<ListedPassPolicy>,
}

impl PriceUpdaterWorker {
    pub fn new(ctx: &AppContext, period: Duration) -> Self {
        let market_data_service = ctx.services.mkt_data.clone();
        let market_data_repo = ctx.repos.mkt_data.clone();
        let price_provider = ctx.config.app.providers.price_provider;
        let providers = ctx.providers.clone();
        let listed_policy =
            ListedPassPolicy::for_rate(ctx.config.app.providers.listed_refresh_per_second);

        Self {
            period,
            market_data_service,
            market_data_repo,
            price_provider,
            providers,
            listed_policy,
        }
    }

    /// Refreshes the crypto and FX markets every period until `stop_token` fires.
    ///
    /// Independent of [`Self::run_listed_price_updates`]: a pass here is paced and can last far longer
    /// than a period, and must not delay the listed refreshes.
    pub async fn run_market_price_updates(&self, mut stop_token: StopToken) -> Result<()> {
        let _running = WorkerRunning::start(Worker::Market);
        let mut sleep = tokio::time::sleep(Duration::from_millis(50));
        loop {
            tokio::select! {
                _ = sleep => {}
                _ = should_stop(&mut stop_token) => break,
            }

            record_worker_tick(Worker::Market);
            match self.update_prices().await {
                Ok(()) => {
                    record_price_pass(Worker::Market, PassOutcome::Completed);
                    set_worker_last_success(Worker::Market, Timestamp::now());
                }
                Err(e) => {
                    record_price_pass(Worker::Market, PassOutcome::Failed);
                    error!("Error occurred while updating prices: {e:?}");
                }
            }
            publish_stored_prices(&self.market_data_repo, &[PriceFeed::Crypto, PriceFeed::Fx])
                .await;

            sleep = tokio::time::sleep(self.period);
            let next = Timestamp::now() + jiff::Span::try_from(self.period).unwrap();
            info!("Next market price pass: {next}");
        }

        Ok(())
    }

    /// Refreshes the Yahoo listed assets every period until `stop_token` fires, waiting
    /// [`LISTED_BACKOFF`] instead after a pass that gave up on provider errors.
    ///
    /// Returns at once, requesting nothing, when the configured request rate is `0`.
    pub async fn run_listed_price_updates(&self, mut stop_token: StopToken) -> Result<()> {
        let Some(policy) = self.listed_policy else {
            info!("Listed price refresh is turned off (listedRefreshPerSecond is 0)");
            return Ok(());
        };
        let _running = WorkerRunning::start(Worker::Listed);
        let mut sleep = tokio::time::sleep(Duration::from_millis(50));
        loop {
            tokio::select! {
                _ = sleep => {}
                _ = should_stop(&mut stop_token) => break,
            }

            record_worker_tick(Worker::Listed);
            let wait = match update_listed_prices(
                &self.market_data_repo,
                &self.market_data_service,
                &self.providers.yahoo,
                policy,
            )
            .await
            {
                Ok(ListedPassOutcome::Completed) => {
                    record_price_pass(Worker::Listed, PassOutcome::Completed);
                    set_worker_last_success(Worker::Listed, Timestamp::now());
                    self.period
                }
                Ok(ListedPassOutcome::GaveUp) => {
                    record_price_pass(Worker::Listed, PassOutcome::GaveUp);
                    warn!(
                        "Listed pass gave up after {LISTED_PROVIDER_ERROR_LIMIT} consecutive provider errors"
                    );
                    LISTED_BACKOFF
                }
                Err(e) => {
                    record_price_pass(Worker::Listed, PassOutcome::Failed);
                    error!(
                        "Error occurred while updating listed asset prices: {}",
                        ErrorChain(&e)
                    );
                    self.period
                }
            };

            // Also after a pass that gave up, so the gauge shows what that pass left.
            publish_stored_prices(&self.market_data_repo, &[PriceFeed::Listed]).await;

            sleep = tokio::time::sleep(wait);
            let next = Timestamp::now() + jiff::Span::try_from(wait).unwrap();
            info!("Next listed price pass: {next}");
        }

        Ok(())
    }

    /// Fetches the price of every known market and stores the results in batches.
    ///
    /// Prices are flushed every [`FLUSH_BATCH_SIZE`] markets instead of one write per
    /// market, so a pass costs a handful of statements rather than hundreds.
    ///
    /// Every market whose provider was asked, priced or failed, is followed by a pause of
    /// [`MARKET_PACING`], so a pass lasts at least `markets * MARKET_PACING` (about twenty
    /// minutes for 2,400 markets). Markets that fail without any request, such as fiat
    /// pairs Yahoo has no ticker for, are not paced. A pass can exceed the five-minute
    /// period: the worker waits one period after a pass ends, so passes never overlap and
    /// prices are refreshed once per pass.
    async fn update_prices(&self) -> Result<()> {
        // Get all known markets
        let markets = self.market_data_repo.load_markets().await?;

        let mut batch: Vec<(MarketKey, Price, PriceFeed)> = Vec::with_capacity(FLUSH_BATCH_SIZE);
        let mut failures: Vec<(MarketKey, PriceFailure)> = Vec::new();
        for m in markets {
            let provider = price_provider_for(&m, self.price_provider);
            // Yahoo is never asked about a market it has no ticker for.
            let reaches_provider =
                !matches!(provider, PriceProvider::Yahoo) || m.as_yahoo().is_some();
            let price = match fetch_market_price(&m, &self.providers, provider).await {
                Ok(price) => price,
                Err(failure) => {
                    warn!("Failed to fetch price update for market {}", m.id);
                    // Counted here: the failure is a fact even if it cannot be recorded.
                    record_price_refresh(market_feed(&m), failure.kind.into(), 1);
                    failures.push((m.key(), failure));
                    if failures.len() >= FLUSH_BATCH_SIZE {
                        self.flush_failures(&mut failures).await;
                    }
                    // A failed attempt that reached the provider is paced like a priced
                    // one, so an outage cannot turn the pass into a request burst.
                    if reaches_provider {
                        tokio::time::sleep(MARKET_PACING).await;
                    }
                    continue;
                }
            };

            batch.push((m.key(), price, market_feed(&m)));

            if batch.len() >= FLUSH_BATCH_SIZE {
                self.flush(&mut batch).await;
            }

            // Space out markets (~2 requests per second) so a pass leaves most of the
            // shared Yahoo rate-limit budget to user-driven lookups.
            tokio::time::sleep(MARKET_PACING).await;
        }
        self.flush(&mut batch).await;
        self.flush_failures(&mut failures).await;

        Ok(())
    }

    /// Records and clears the pending refresh failures, keeping the last known prices.
    ///
    /// Logs instead of failing the pass.
    async fn flush_failures(&self, failures: &mut Vec<(MarketKey, PriceFailure)>) {
        if failures.is_empty() {
            return;
        }

        let pending = failures
            .iter()
            .map(|(key, failure)| MarketPriceFailure { key, failure })
            .collect::<Vec<_>>();
        if let Err(e) = self.market_data_repo.record_price_failures(&pending).await {
            error!(
                "Failed to record {} market price failures: {}",
                failures.len(),
                ErrorChain(&e)
            );
        }
        // Readers of the v2 endpoints must see the recorded failure at their next read.
        let ids = failures
            .iter()
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        self.market_data_service.invalidate_quotes(&ids);
        failures.clear();
    }

    /// Stores and clears the pending prices, logging instead of failing the pass.
    ///
    /// The cached prices are replaced after the database write, so a conversion rate that
    /// is recomputed once its dependencies are dropped reads the new price from either
    /// place. They are replaced even when the write fails, keeping the in-memory prices
    /// current.
    async fn flush(&self, batch: &mut Vec<(MarketKey, Price, PriceFeed)>) {
        if batch.is_empty() {
            return;
        }

        let updates = batch
            .iter()
            .map(|(key, price, _)| MarketPriceUpdate { key, price: *price })
            .collect::<Vec<_>>();

        let result = if let Err(e) = self.market_data_repo.upsert_prices(&updates).await {
            error!(
                "Failed to store {} market price updates: {}",
                batch.len(),
                ErrorChain(&e)
            );
            RefreshResult::StoreFailed
        } else {
            RefreshResult::Priced
        };
        for (_, _, feed) in batch.iter() {
            record_price_refresh(*feed, result, 1);
        }
        for (key, price, _) in batch.iter() {
            self.market_data_service.set_price(key, *price);
        }
        let ids = batch
            .iter()
            .map(|(key, _, _)| key.clone())
            .collect::<Vec<_>>();
        self.market_data_service.invalidate_quotes(&ids);
        batch.clear();
    }
}

/// Refreshes the stored price of every Yahoo listed asset that is due.
///
/// Missing markets are created first (assets stored by paths that skip onboarding), then
/// the quotes are fetched stalest first, one at a time, [`ListedPassPolicy::pacing`]
/// apart, waiting for the shared Yahoo limiter, and flushed in batches of
/// [`LISTED_FLUSH_BATCH_SIZE`]. A price is stored with the time Yahoo observed it; a
/// failed refresh is recorded next to the last price, which stays. Cached quotes are
/// updated in place after each flush and never invalidated.
///
/// After [`ListedPassPolicy::provider_error_limit`] consecutive provider errors the
/// pending results are flushed and the pass ends with [`ListedPassOutcome::GaveUp`]; an
/// answer of any other kind resets the count. Once a listing
/// was priced in the pass, a provider error of a listing whose last refresh had already failed
/// does not count: Yahoo is up, so that listing is the problem. A listing quoted in another currency than
/// its market is handled by [`correct_listed_currency`].
pub async fn update_listed_prices(
    repo: &MarketDataRepository,
    service: &MarketDataService,
    yahoo: &YahooProvider,
    policy: ListedPassPolicy,
) -> Result<ListedPassOutcome> {
    if let Err(e) = repo.ensure_listed_markets().await {
        record_price_pass(Worker::Listed, PassOutcome::MarketsNotCreated);
        warn!(
            "Cannot create missing listed asset markets: {}",
            ErrorChain(&e)
        );
    }
    let markets = repo.load_listed_markets(policy.unavailable_retry).await?;
    info!("Refreshing {} listed asset prices", markets.len());

    let mut prices: Vec<(ListedMarket, Price)> = Vec::with_capacity(LISTED_FLUSH_BATCH_SIZE);
    let mut failures: Vec<(ListedMarket, PriceFailure)> = Vec::new();
    let mut consecutive_provider_errors = 0;
    // Whether Yahoo has priced a listing in this pass, so it is demonstrably up.
    let mut priced_any = false;
    let mut outcome = ListedPassOutcome::Completed;
    for market in markets {
        let failure = match fetch_listed_price(yahoo, &market).await {
            Ok(ListedFetchOutcome::Priced(price)) => {
                consecutive_provider_errors = 0;
                priced_any = true;
                prices.push((market, price));
                None
            }
            Ok(ListedFetchOutcome::OtherCurrency { quote, failure }) => {
                consecutive_provider_errors = 0;
                match correct_listed_currency(repo, service, &market, &quote).await {
                    CurrencyCorrection::Corrected => {
                        record_price_refresh(
                            PriceFeed::Listed,
                            RefreshResult::CurrencyCorrected,
                            1,
                        );
                        None
                    }
                    CurrencyCorrection::Left => {
                        record_price_refresh(PriceFeed::Listed, RefreshResult::CurrencyMismatch, 1);
                        Some((market, failure))
                    }
                    CurrencyCorrection::StoreFailed => {
                        record_price_refresh(PriceFeed::Listed, RefreshResult::StoreFailed, 1);
                        Some((market, failure))
                    }
                }
            }
            Err(failure) => {
                match failure.kind {
                    // A listing that already failed keeps failing while Yahoo prices the
                    // others: that is the listing's fault, not an outage.
                    FailureKind::ProviderError if market.previously_failed && priced_any => {}
                    FailureKind::ProviderError => consecutive_provider_errors += 1,
                    FailureKind::Busy => {}
                    FailureKind::Unavailable | FailureKind::Malformed => {
                        consecutive_provider_errors = 0;
                    }
                }
                record_price_refresh(PriceFeed::Listed, failure.kind.into(), 1);
                Some((market, failure))
            }
        };
        if let Some((market, failure)) = failure {
            warn!(
                mkt = market.key.id,
                "Failed to refresh listed price: {failure}"
            );
            failures.push((market, failure));
        }
        if consecutive_provider_errors >= policy.provider_error_limit {
            outcome = ListedPassOutcome::GaveUp;
            break;
        }
        if prices.len() >= LISTED_FLUSH_BATCH_SIZE {
            flush_listed_prices(repo, service, &mut prices).await;
        }
        if failures.len() >= LISTED_FLUSH_BATCH_SIZE {
            flush_listed_failures(repo, service, &mut failures).await;
        }
        tokio::time::sleep(policy.pacing).await;
    }
    flush_listed_prices(repo, service, &mut prices).await;
    flush_listed_failures(repo, service, &mut failures).await;
    Ok(outcome)
}

/// The feed a catalog market (crypto or FX) belongs to.
fn market_feed(market: &Market) -> PriceFeed {
    if market.is_fiat() {
        PriceFeed::Fx
    } else {
        PriceFeed::Crypto
    }
}

/// Publishes the stored price states of `feeds`, every state of each (zero included, so a
/// state that emptied does not keep its old count). Logs instead of failing the worker.
async fn publish_stored_prices(repo: &MarketDataRepository, feeds: &[PriceFeed]) {
    let counts = match repo.count_stored_prices(STORED_PRICE_OUTDATED_AFTER).await {
        Ok(counts) => counts,
        Err(e) => {
            warn!("Cannot count the stored prices: {}", ErrorChain(&e));
            return;
        }
    };
    for feed in feeds {
        for state in PriceState::iter() {
            let count = counts
                .iter()
                .find(|c| c.feed == *feed && c.state == state)
                .map_or(0, |c| c.count);
            set_stored_prices(*feed, state, count);
        }
    }
}

/// What Yahoo answered for a listed market.
enum ListedFetchOutcome {
    /// A price in the currency of the market.
    Priced(Price),
    /// A price in another currency than the market's.
    OtherCurrency {
        /// The quote as Yahoo spells it.
        quote: ListedQuote,
        /// The failure to record when the market is not corrected.
        failure: PriceFailure,
    },
}

/// Fetches the price of a listed market in the major unit of its currency.
///
/// Yahoo is waited for, not rejected. A price quoted in another currency than the
/// market's is never stored as it is, which would silently change the unit of the price.
async fn fetch_listed_price(
    yahoo: &YahooProvider,
    market: &ListedMarket,
) -> std::result::Result<ListedFetchOutcome, PriceFailure> {
    let quote = yahoo
        .fetch_listed_quote(&market.symbol, Admission::Wait)
        .await?;
    let normalized = quote.normalized(Timestamp::now())?;
    if normalized.currency != market.quote_currency {
        let failure = PriceFailure::malformed(format!(
            "Yahoo quotes {} in {} instead of {}",
            market.symbol, normalized.currency, market.quote_currency
        ));
        return Ok(ListedFetchOutcome::OtherCurrency { quote, failure });
    }
    Ok(ListedFetchOutcome::Priced(Price::new(
        normalized.price,
        normalized.observed_at,
    )))
}

/// What [`correct_listed_currency`] did.
enum CurrencyCorrection {
    /// The market now is in the currency Yahoo quotes.
    Corrected,
    /// The currency is provider-confirmed, so the market was left as it is.
    Left,
    /// The database refused the correction.
    StoreFailed,
}

/// Moves a listed asset to the currency Yahoo quotes it in, reporting what it did.
///
/// Only a client-supplied currency is corrected (the provider has not confirmed it); the
/// asset's market is then replaced by one in the right currency, priced with the quote
/// just fetched, and its cached quote is dropped. A provider-confirmed currency is left
/// alone and only reported, since either Yahoo or the stored metadata is wrong and a
/// person has to decide which. Errors are logged and count as "not corrected", so one
/// bad listing never ends the pass.
///
/// The asset row is written directly, not through `CachedAssetDirectory`, whose
/// 10-minute cache lifetime bounds how long readers still see the old currency.
async fn correct_listed_currency(
    repo: &MarketDataRepository,
    service: &MarketDataService,
    market: &ListedMarket,
    quote: &ListedQuote,
) -> CurrencyCorrection {
    let currency = major_currency(&quote.currency);
    let corrected = match repo
        .correct_client_supplied_currency(&market.symbol, &currency)
        .await
    {
        Ok(corrected) => corrected,
        Err(e) => {
            error!(
                mkt = market.key.id,
                "Cannot correct the currency of a listed asset: {}",
                ErrorChain(&e)
            );
            return CurrencyCorrection::StoreFailed;
        }
    };
    if !corrected {
        warn!(
            mkt = market.key.id,
            "Yahoo quotes a provider-confirmed listed asset in {currency}, not {}: left as is",
            market.quote_currency
        );
        return CurrencyCorrection::Left;
    }

    let seed = ListedMarketSeed {
        asset: AssetRef::new(Provider::YF, &market.symbol),
        first_quote: Some(quote.clone()),
    };
    let stored = repo.store_listed_markets(&[seed]).await;
    // Whatever happened, the cached quote described the old market.
    service.invalidate_quotes(&[listed_quote_cache_key(&market.symbol)]);
    match stored {
        Ok(()) => {
            info!(
                mkt = market.key.id,
                "Corrected the currency of a listed asset from {} to {currency}",
                market.quote_currency
            );
            CurrencyCorrection::Corrected
        }
        Err(e) => {
            error!(
                mkt = market.key.id,
                "Cannot replace the market of a listed asset: {}",
                ErrorChain(&e)
            );
            CurrencyCorrection::StoreFailed
        }
    }
}

/// Stores the fetched prices, then updates the cached quotes in place.
async fn flush_listed_prices(
    repo: &MarketDataRepository,
    service: &MarketDataService,
    prices: &mut Vec<(ListedMarket, Price)>,
) {
    if prices.is_empty() {
        return;
    }
    let updates = prices
        .iter()
        .map(|(market, price)| MarketPriceUpdate {
            key: &market.key,
            price: *price,
        })
        .collect::<Vec<_>>();
    let stored = repo.upsert_prices(&updates).await;
    let result = if stored.is_ok() {
        RefreshResult::Priced
    } else {
        RefreshResult::StoreFailed
    };
    record_price_refresh(PriceFeed::Listed, result, prices.len() as u64);
    match stored {
        Ok(_) => {
            let fetched_at = Timestamp::now();
            for (market, price) in prices.iter() {
                service.update_cached_listed_price(
                    &market.symbol,
                    price.price,
                    price.ts,
                    fetched_at,
                );
            }
        }
        Err(e) => error!(
            "Failed to store {} listed price updates: {}",
            prices.len(),
            ErrorChain(&e)
        ),
    }
    prices.clear();
}

/// Records the failed refreshes next to the last known prices, then updates the cached
/// quotes in place.
async fn flush_listed_failures(
    repo: &MarketDataRepository,
    service: &MarketDataService,
    failures: &mut Vec<(ListedMarket, PriceFailure)>,
) {
    if failures.is_empty() {
        return;
    }
    let pending = failures
        .iter()
        .map(|(market, failure)| MarketPriceFailure {
            key: &market.key,
            failure,
        })
        .collect::<Vec<_>>();
    match repo.record_price_failures(&pending).await {
        Ok(_) => {
            let failed_at = Timestamp::now();
            for (market, failure) in failures.iter() {
                service.update_cached_listed_failure(&market.symbol, failure.clone(), failed_at);
            }
        }
        Err(e) => error!(
            "Failed to record {} listed price failures: {}",
            failures.len(),
            ErrorChain(&e)
        ),
    }
    failures.clear();
}

#[cfg(test)]
mod tests {
    use sqlx::PgPool;

    use super::*;
    use crate::{
        ports::outbound::adapter::{IpApi, KrakenProvider},
        test_support::{FakeProvider, Reply, install_crypto_provider},
    };

    /// GIVEN the configured listed request rates 0, 5 and 10,
    /// WHEN the pass policy is derived from each,
    /// THEN 0 has no policy (the listed worker is off), 5 paces 200 ms apart like the
    /// production default, and 10 paces 100 ms apart.
    #[test]
    fn the_listed_request_rate_sets_the_pacing_and_zero_disables_it() {
        assert!(ListedPassPolicy::for_rate(0).is_none());
        assert_eq!(
            ListedPassPolicy::for_rate(5).unwrap().pacing,
            Duration::from_millis(200)
        );
        assert_eq!(
            ListedPassPolicy::for_rate(10).unwrap().pacing,
            Duration::from_millis(100)
        );
        assert_eq!(
            ListedPassPolicy::PRODUCTION.pacing,
            ListedPassPolicy::for_rate(DEFAULT_LISTED_REFRESH_PER_SECOND)
                .unwrap()
                .pacing
        );
    }

    /// A worker whose Yahoo is `yahoo`, listing `listed_per_second` quotes per second.
    fn test_worker(
        pool: PgPool,
        yahoo: &FakeProvider,
        listed_per_second: u32,
    ) -> PriceUpdaterWorker {
        install_crypto_provider();
        let config: crate::config::Providers = serde_json::from_value(serde_json::json!({
            "priceProvider": "kraken", "ipApiKey": "",
            "listedRefreshPerSecond": listed_per_second,
        }))
        .unwrap();
        let http = reqwest::Client::new();
        let repo = Arc::new(MarketDataRepository::new(pool));
        PriceUpdaterWorker {
            period: Duration::from_millis(10),
            market_data_service: Arc::new(MarketDataService::new(repo.clone())),
            market_data_repo: repo,
            price_provider: config.price_provider,
            providers: Arc::new(PriceProviders {
                kraken: Arc::new(KrakenProvider::new(http.clone(), &config)),
                yahoo: Arc::new(
                    YahooProvider::new(rquest::Client::new()).with_base_url(&yahoo.base_url()),
                ),
                ipapi: Arc::new(IpApi::new(http, &config)),
            }),
            listed_policy: ListedPassPolicy::for_rate(config.listed_refresh_per_second),
        }
    }

    /// Stores a Yahoo listed asset quoted in USD, without a price.
    async fn store_listed(pool: &PgPool, symbol: &str) {
        use crate::{
            app::domain::{asset::ResolvedAsset, listed::ListedMarketSeed, portfolio::AssetClass},
            ports::outbound::repository::{asset::AssetDirectory, postgres::SqlxAssetDirectory},
        };
        SqlxAssetDirectory::new(pool.clone())
            .upsert_resolved(&[ResolvedAsset {
                provider: Provider::YF,
                symbol: symbol.into(),
                name: symbol.into(),
                currency: "USD".into(),
                asset_class: AssetClass::Equity,
            }])
            .await
            .unwrap();
        MarketDataRepository::new(pool.clone())
            .store_listed_markets(&[ListedMarketSeed {
                asset: AssetRef::new(Provider::YF, symbol),
                first_quote: None,
            }])
            .await
            .unwrap();
    }

    /// A recorder that renders what the code under test emits on this thread.
    fn recorder() -> metrics_exporter_prometheus::PrometheusRecorder {
        metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder()
    }

    /// GIVEN a stored listed asset and a worker whose listed refresh is turned off,
    /// WHEN the listed loop is started,
    /// THEN it returns at once without asking Yahoo about anything, and it publishes no
    /// listed metric, so the time since its last success does not grow forever.
    #[sqlx::test(migrations = "../../migrations")]
    async fn a_turned_off_listed_worker_sends_no_request(pool: PgPool) {
        let yahoo = FakeProvider::start(|_| Reply::status(500, "unexpected")).await;
        let worker = test_worker(pool, &yahoo, 0);
        let (_stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let recorder = recorder();
        let _guard = metrics::set_default_local_recorder(&recorder);

        let finished = tokio::time::timeout(
            Duration::from_secs(5),
            worker.run_listed_price_updates(stop_rx),
        )
        .await;

        assert!(finished.is_ok_and(|result| result.is_ok()));
        assert!(yahoo.requests().is_empty());
        let text = recorder.handle().render();
        assert!(!text.contains("worker=\"listed\""), "{text}");
        assert!(!text.contains("feed=\"listed\""), "{text}");
    }

    /// GIVEN twelve listed assets that Yahoo refuses with HTTP 503,
    /// WHEN the listed loop runs one pass,
    /// THEN the worker ticks without recording a success, the pass counts as gave up (not
    /// completed), ten refreshes count as provider errors, and
    /// the stored prices of the listed feed are still published, all twelve unpriced with
    /// the other states at zero.
    #[sqlx::test(migrations = "../../migrations")]
    async fn a_listed_pass_that_gives_up_still_publishes_what_it_left(pool: PgPool) {
        for i in 0..12 {
            store_listed(&pool, &format!("S{i:02}")).await;
        }
        let yahoo = FakeProvider::start(|_| Reply::status(503, "down")).await;
        let worker = test_worker(pool, &yahoo, 1000);
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let recorder = recorder();
        let handle = recorder.handle();
        let _guard = metrics::set_default_local_recorder(&recorder);

        let (finished, ()) = tokio::join!(worker.run_listed_price_updates(stop_rx), async {
            for _ in 0..200 {
                if handle
                    .render()
                    .contains("feed=\"listed\",state=\"unpriced\"")
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            stop_tx.send(true).unwrap();
        });

        finished.unwrap();
        let text = handle.render();
        for line in [
            "dcapal_price_passes_total{worker=\"listed\",outcome=\"gave_up\"} 1",
            "dcapal_price_refresh_total{feed=\"listed\",result=\"provider_error\"} 10",
            "dcapal_stored_prices{feed=\"listed\",state=\"unpriced\"} 12",
            "dcapal_stored_prices{feed=\"listed\",state=\"ok\"} 0",
            "dcapal_stored_prices{feed=\"listed\",state=\"failing\"} 0",
            "dcapal_stored_prices{feed=\"listed\",state=\"outdated\"} 0",
            "dcapal_worker_last_tick_timestamp_seconds{worker=\"listed\"}",
            "dcapal_worker_ticks_total{worker=\"listed\"} 1",
            "dcapal_worker_running{worker=\"listed\"} 0",
        ] {
            assert!(text.contains(line), "{line}\n{text}");
        }
        assert!(!text.contains("outcome=\"completed\""), "{text}");
        assert!(
            !text.contains("dcapal_worker_last_success_timestamp_seconds"),
            "{text}"
        );
        assert!(!text.contains("feed=\"crypto\""), "{text}");
    }

    /// GIVEN fetched market prices and listed prices, and a database that refuses every write,
    /// WHEN they are flushed,
    /// THEN each market counts once as `store_failed` under its feed and none as `priced`.
    #[sqlx::test(migrations = "../../migrations")]
    async fn prices_that_cannot_be_stored_count_as_store_failed(pool: PgPool) {
        let yahoo = FakeProvider::start(|_| Reply::status(500, "unexpected")).await;
        let worker = test_worker(pool.clone(), &yahoo, 5);
        pool.close().await;
        let price = Price::new(1.0, Timestamp::now());
        let mut batch = vec![
            (MarketKey::kraken("btc/eur"), price, PriceFeed::Crypto),
            (MarketKey::yahoo("usd/eur"), price, PriceFeed::Fx),
        ];
        let mut listed = vec![(
            ListedMarket {
                key: MarketKey::yahoo("aapl/usd"),
                symbol: "AAPL".into(),
                quote_currency: "USD".into(),
                previously_failed: false,
            },
            price,
        )];
        let recorder = recorder();
        let _guard = metrics::set_default_local_recorder(&recorder);

        worker.flush(&mut batch).await;
        flush_listed_prices(
            &worker.market_data_repo,
            &worker.market_data_service,
            &mut listed,
        )
        .await;

        let text = recorder.handle().render();
        for line in [
            "dcapal_price_refresh_total{feed=\"crypto\",result=\"store_failed\"} 1",
            "dcapal_price_refresh_total{feed=\"fx\",result=\"store_failed\"} 1",
            "dcapal_price_refresh_total{feed=\"listed\",result=\"store_failed\"} 1",
        ] {
            assert!(text.contains(line), "{line}\n{text}");
        }
        assert!(!text.contains("result=\"priced\""), "{text}");
    }

    /// GIVEN a listing Yahoo quotes in another currency than its market, and a database that
    /// refuses every query,
    /// WHEN its currency is corrected,
    /// THEN the correction reports a store failure, which the pass counts as `store_failed`
    /// and not as a currency mismatch.
    #[sqlx::test(migrations = "../../migrations")]
    async fn a_database_error_while_correcting_a_currency_is_a_store_failure(pool: PgPool) {
        let yahoo = FakeProvider::start(|_| Reply::status(500, "unexpected")).await;
        let worker = test_worker(pool.clone(), &yahoo, 5);
        pool.close().await;
        let market = ListedMarket {
            key: MarketKey::yahoo("aapl/eur"),
            symbol: "AAPL".into(),
            quote_currency: "EUR".into(),
            previously_failed: false,
        };
        let quote = ListedQuote {
            price: 1.0,
            currency: "USD".into(),
            observed_at: None,
        };

        let result = correct_listed_currency(
            &worker.market_data_repo,
            &worker.market_data_service,
            &market,
            &quote,
        )
        .await;

        assert!(matches!(result, CurrencyCorrection::StoreFailed));
    }

    /// GIVEN provider configuration without `listedRefreshPerSecond`, and one setting it to 0,
    /// WHEN each is read,
    /// THEN the first runs at the default of 5 requests per second and the second at 0.
    #[test]
    fn the_listed_request_rate_defaults_to_five_per_second() {
        let read = |extra: serde_json::Value| {
            let mut value = serde_json::json!({"priceProvider": "kraken", "ipApiKey": ""});
            value
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<crate::config::Providers>(value)
                .unwrap()
                .listed_refresh_per_second
        };

        assert_eq!(
            read(serde_json::json!({})),
            DEFAULT_LISTED_REFRESH_PER_SECOND
        );
        assert_eq!(read(serde_json::json!({"listedRefreshPerSecond": 0})), 0);
    }
}
