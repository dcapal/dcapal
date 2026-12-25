use std::{sync::Arc, time::Duration};

use jiff::Timestamp;
use tracing::{error, info, warn};

use crate::{
    AppContext,
    app::{
        domain::{
            entity::{MarketKey, Price},
            listed::ListedMarket,
            market_data_utils::{fetch_market_price, price_provider_for},
            market_quote::PriceFailure,
        },
        infra::utils::{StopToken, should_stop},
        services::market_data::MarketDataService,
    },
    config::PriceProvider,
    error::{ErrorChain, Result},
    ports::outbound::{
        adapter::{Admission, AsYahooMarket, PriceProviders, YahooProvider},
        repository::market_data::{MarketDataRepository, MarketPriceFailure, MarketPriceUpdate},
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

    pub async fn run(&self, mut stop_token: StopToken) -> Result<()> {
        let mut sleep = tokio::time::sleep(Duration::from_millis(50));
        loop {
            tokio::select! {
                _ = sleep => {}
                _ = should_stop(&mut stop_token) => break,
            }

            // The crypto and FX pass is paced and can last far longer than a period, so
            // the listed-asset pass runs beside it instead of after it.
            let (markets, listed) = tokio::join!(
                self.update_prices(),
                update_listed_prices(
                    &self.market_data_repo,
                    &self.market_data_service,
                    &self.providers.yahoo,
                    LISTED_PACING,
                )
            );
            if let Err(e) = markets {
                error!("Error occurred while updating prices: {e:?}");
            }
            if let Err(e) = listed {
                error!(
                    "Error occurred while updating listed asset prices: {}",
                    ErrorChain(&e)
                );
            }

            sleep = tokio::time::sleep(self.period);
            let next = Timestamp::now() + jiff::Span::try_from(self.period).unwrap();
            info!("Next PriceUpdaterWorker execution: {next}");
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

            let key = m.key();
            self.market_data_service.set_price(&key, price);
            batch.push((key, price));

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
        let ids = batch.iter().map(|(key, _)| key.clone()).collect::<Vec<_>>();
        self.market_data_service.invalidate_quotes(&ids);
        batch.clear();
    }
}

/// Refreshes the stored price of every Yahoo listed asset.
///
/// Missing markets are created first (assets stored by paths that skip onboarding), then
/// the quotes are fetched one at a time, `pacing` apart, waiting for the shared Yahoo
/// limiter, and flushed in batches of [`LISTED_FLUSH_BATCH_SIZE`]. The production pacing
/// is [`LISTED_PACING`]. A price is stored with the time Yahoo observed it; a failed
/// refresh (including a currency that no longer matches the market) is recorded next to
/// the last price, which stays. Cached quotes are updated in place after each flush and
/// never invalidated.
pub async fn update_listed_prices(
    repo: &MarketDataRepository,
    service: &MarketDataService,
    yahoo: &YahooProvider,
    pacing: Duration,
) -> Result<()> {
    if let Err(e) = repo.ensure_listed_markets().await {
        warn!(
            "Cannot create missing listed asset markets: {}",
            ErrorChain(&e)
        );
    }
    let markets = repo.load_listed_markets().await?;
    info!("Refreshing {} listed asset prices", markets.len());

    let mut prices: Vec<(ListedMarket, Price)> = Vec::with_capacity(LISTED_FLUSH_BATCH_SIZE);
    let mut failures: Vec<(ListedMarket, PriceFailure)> = Vec::new();
    for market in markets {
        match fetch_listed_price(yahoo, &market).await {
            Ok(price) => prices.push((market, price)),
            Err(failure) => {
                warn!(
                    mkt = market.key.id,
                    "Failed to refresh listed price: {failure}"
                );
                failures.push((market, failure));
            }
        }
        if prices.len() >= LISTED_FLUSH_BATCH_SIZE {
            flush_listed_prices(repo, service, &mut prices).await;
        }
        if failures.len() >= LISTED_FLUSH_BATCH_SIZE {
            flush_listed_failures(repo, service, &mut failures).await;
        }
        tokio::time::sleep(pacing).await;
    }
    flush_listed_prices(repo, service, &mut prices).await;
    flush_listed_failures(repo, service, &mut failures).await;
    Ok(())
}

/// Fetches the price of a listed market in the major unit of its currency.
///
/// Yahoo is waited for, not rejected. A price quoted in another currency than the
/// market's is a failure: storing it would silently change the unit of the price.
async fn fetch_listed_price(
    yahoo: &YahooProvider,
    market: &ListedMarket,
) -> std::result::Result<Price, PriceFailure> {
    let quote = yahoo
        .fetch_listed_quote(&market.symbol, Admission::Wait)
        .await?;
    let normalized = quote.normalized(Timestamp::now())?;
    if normalized.currency != market.quote_currency {
        return Err(PriceFailure::malformed(format!(
            "Yahoo quotes {} in {} instead of {}",
            market.symbol, normalized.currency, market.quote_currency
        )));
    }
    Ok(Price::new(normalized.price, normalized.observed_at))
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
