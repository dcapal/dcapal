use std::{sync::Arc, time::Duration};

use jiff::Timestamp;
use tracing::{error, info, warn};

use crate::{
    AppContext,
    app::{
        domain::{
            asset::AssetRef,
            entity::{MarketKey, Price},
            listed::{
                ListedMarket, ListedMarketSeed, ListedQuote, listed_quote_cache_key, major_currency,
            },
            market_data_utils::{fetch_market_price, price_provider_for},
            market_quote::{FailureKind, PriceFailure},
            portfolio::Provider,
        },
        infra::utils::{StopToken, should_stop},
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

/// Number of fetched prices written to the database by a single flush.
const FLUSH_BATCH_SIZE: usize = 50;

/// Pause between two Yahoo listed-asset quote requests (five requests per second), which
/// leaves most of the shared Yahoo limiter budget to user-facing lookups. A pass lasts
/// about `listings * LISTED_PACING`: five minutes for 1,500 listings, about 33 minutes
/// for 10,000.
const LISTED_PACING: Duration = Duration::from_millis(200);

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
    /// The values used in production.
    pub const PRODUCTION: Self = Self {
        pacing: LISTED_PACING,
        provider_error_limit: LISTED_PROVIDER_ERROR_LIMIT,
        unavailable_retry: LISTED_UNAVAILABLE_RETRY,
    };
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
}

impl PriceUpdaterWorker {
    pub fn new(ctx: &AppContext, period: Duration) -> Self {
        let market_data_service = ctx.services.mkt_data.clone();
        let market_data_repo = ctx.repos.mkt_data.clone();
        let price_provider = ctx.config.app.providers.price_provider;
        let providers = ctx.providers.clone();

        Self {
            period,
            market_data_service,
            market_data_repo,
            price_provider,
            providers,
        }
    }

    /// Refreshes the crypto and FX markets every period until `stop_token` fires.
    ///
    /// Independent of [`Self::run_listed_price_updates`]: a pass here is paced and can last far longer
    /// than a period, and must not delay the listed refreshes.
    pub async fn run_market_price_updates(&self, mut stop_token: StopToken) -> Result<()> {
        let mut sleep = tokio::time::sleep(Duration::from_millis(50));
        loop {
            tokio::select! {
                _ = sleep => {}
                _ = should_stop(&mut stop_token) => break,
            }

            if let Err(e) = self.update_prices().await {
                error!("Error occurred while updating prices: {e:?}");
            }

            sleep = tokio::time::sleep(self.period);
            let next = Timestamp::now() + jiff::Span::try_from(self.period).unwrap();
            info!("Next market price pass: {next}");
        }

        Ok(())
    }

    /// Refreshes the Yahoo listed assets every period until `stop_token` fires, waiting
    /// [`LISTED_BACKOFF`] instead after a pass that gave up on provider errors.
    pub async fn run_listed_price_updates(&self, mut stop_token: StopToken) -> Result<()> {
        let mut sleep = tokio::time::sleep(Duration::from_millis(50));
        loop {
            tokio::select! {
                _ = sleep => {}
                _ = should_stop(&mut stop_token) => break,
            }

            let wait = match update_listed_prices(
                &self.market_data_repo,
                &self.market_data_service,
                &self.providers.yahoo,
                ListedPassPolicy::PRODUCTION,
            )
            .await
            {
                Ok(ListedPassOutcome::Completed) => self.period,
                Ok(ListedPassOutcome::GaveUp) => {
                    warn!(
                        "Listed pass gave up after {LISTED_PROVIDER_ERROR_LIMIT} consecutive provider errors"
                    );
                    LISTED_BACKOFF
                }
                Err(e) => {
                    error!(
                        "Error occurred while updating listed asset prices: {}",
                        ErrorChain(&e)
                    );
                    self.period
                }
            };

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

        let mut batch: Vec<(MarketKey, Price)> = Vec::with_capacity(FLUSH_BATCH_SIZE);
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

            batch.push((m.key(), price));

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
    async fn flush(&self, batch: &mut Vec<(MarketKey, Price)>) {
        if batch.is_empty() {
            return;
        }

        let updates = batch
            .iter()
            .map(|(key, price)| MarketPriceUpdate { key, price: *price })
            .collect::<Vec<_>>();

        if let Err(e) = self.market_data_repo.upsert_prices(&updates).await {
            error!(
                "Failed to store {} market price updates: {}",
                batch.len(),
                ErrorChain(&e)
            );
        }
        for (key, price) in batch.iter() {
            self.market_data_service.set_price(key, *price);
        }
        let ids = batch.iter().map(|(key, _)| key.clone()).collect::<Vec<_>>();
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
/// answer of any other kind resets the count. A listing quoted in another currency than
/// its market is handled by [`correct_listed_currency`].
pub async fn update_listed_prices(
    repo: &MarketDataRepository,
    service: &MarketDataService,
    yahoo: &YahooProvider,
    policy: ListedPassPolicy,
) -> Result<ListedPassOutcome> {
    if let Err(e) = repo.ensure_listed_markets().await {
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
    let mut outcome = ListedPassOutcome::Completed;
    for market in markets {
        let failure = match fetch_listed_price(yahoo, &market).await {
            Ok(ListedFetchOutcome::Priced(price)) => {
                consecutive_provider_errors = 0;
                prices.push((market, price));
                None
            }
            Ok(ListedFetchOutcome::OtherCurrency { quote, failure }) => {
                consecutive_provider_errors = 0;
                if correct_listed_currency(repo, service, &market, &quote).await {
                    None
                } else {
                    Some((market, failure))
                }
            }
            Err(failure) => {
                match failure.kind {
                    FailureKind::ProviderError => consecutive_provider_errors += 1,
                    FailureKind::Busy => {}
                    FailureKind::Unavailable | FailureKind::Malformed => {
                        consecutive_provider_errors = 0;
                    }
                }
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

/// Moves a listed asset to the currency Yahoo quotes it in, returning whether it did.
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
) -> bool {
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
            return false;
        }
    };
    if !corrected {
        warn!(
            mkt = market.key.id,
            "Yahoo quotes a provider-confirmed listed asset in {currency}, not {}: left as is",
            market.quote_currency
        );
        return false;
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
            true
        }
        Err(e) => {
            error!(
                mkt = market.key.id,
                "Cannot replace the market of a listed asset: {}",
                ErrorChain(&e)
            );
            false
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
    match repo.upsert_prices(&updates).await {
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
