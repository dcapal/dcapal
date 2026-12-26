#[macro_use]
extern crate const_format;

use std::{
    net::{AddrParseError, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router, extract::connect_info::IntoMakeServiceWithConnectInfo, middleware, routing::get,
};
use futures::future::BoxFuture;
use hyper::header;
use jiff::Timestamp;
use metrics::{Unit, counter, describe_counter, describe_gauge, describe_histogram};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::{net::TcpListener, task::JoinHandle};
use tower::ServiceBuilder;
use tower_http::trace::TraceLayer;
use tracing::{error, info, warn};

use crate::{
    app::{
        infra::{self, utils::spawn_supervised},
        services::{
            asset::AssetService,
            asset_search::AssetSearchService,
            fx_rates::{FxStartupPolicy, YahooFxFetcher, ensure_fx_rates},
            market_data::MarketDataService,
            portfolio::PortfolioService,
        },
        workers::{market_discovery::MarketDiscoveryWorker, price_updater::PriceUpdaterWorker},
    },
    config::{Config, Postgres},
    error::{DcaError, ErrorChain, Result},
    ports::{
        inbound::rest,
        outbound::{
            adapter::{
                CatalogFiatAssetProvider, IpApi, KrakenAssetProvider, KrakenProvider,
                PriceProviders, ProviderRoutedAssetProvider, YahooProvider,
            },
            repository::{
                ImportedRepository, MiscRepository, StatsRepository,
                asset::AssetDirectory,
                asset_cache::CachedAssetDirectory,
                market_data::MarketDataRepository,
                portfolio::PortfolioRepository,
                postgres::{SqlxAssetDirectory, SqlxPortfolioRepository, SqlxUserRepository},
                user::UserRepository,
            },
        },
    },
};

pub mod app;
pub mod config;
pub mod error;
pub mod ports;
#[cfg(test)]
mod test_support;

/// The timestamp type shared by API and persistence models.
pub type DateTime = Timestamp;

#[allow(dead_code)]
/// Shared application state made available to HTTP handlers and workers.
pub struct AppContextInner {
    config: Arc<Config>,
    http: reqwest::Client,
    postgres: PgPool,
    openapi_value: serde_json::Value,
    services: Services,
    repos: Arc<Repository>,
    providers: Arc<PriceProviders>,
}

/// Shared application context passed through the backend.
pub type AppContext = Arc<AppContextInner>;

#[derive(Clone)]
struct Services {
    mkt_data: Arc<MarketDataService>,
    portfolio: Arc<PortfolioService>,
    asset: Arc<AssetService>,
    asset_search: Arc<AssetSearchService>,
}

#[derive(Clone)]
struct Repository {
    pub misc: Arc<MiscRepository>,
    pub mkt_data: Arc<MarketDataRepository>,
    pub stats: Arc<StatsRepository>,
    pub imported: Arc<ImportedRepository>,
    pub portfolio: Arc<dyn PortfolioRepository>,
    pub asset: Arc<dyn AssetDirectory>,
    pub user: Arc<dyn UserRepository>,
}

/// The HTTP server and background workers that make up the backend process.
pub struct DcaServer {
    addr: SocketAddr,
    app: IntoMakeServiceWithConnectInfo<Router<()>, SocketAddr>,
    ctx: AppContext,
    worker_handlers: Vec<JoinHandle<()>>,
    stop_tx: tokio::sync::watch::Sender<bool>,
}

impl DcaServer {
    /// Builds a server and initializes its external service clients and repositories.
    pub async fn try_new(config: Config) -> Result<Self> {
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            rustls::crypto::ring::default_provider()
                .install_default()
                .map_err(|_| {
                    DcaError::StartupFailure(
                        "Failed to install Rustls ring crypto provider".into(),
                        anyhow::anyhow!("a Rustls crypto provider was installed concurrently"),
                    )
                })?;
        }

        let config = Arc::new(config);

        let http = reqwest::Client::builder()
            .gzip(true)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(10))
            .build()?;

        let mut headers = header::HeaderMap::new();
        headers.insert(
            rquest::header::USER_AGENT,
            header::HeaderValue::from_static(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
                                  AppleWebKit/537.36 (KHTML, like Gecko) \
                                  Chrome/122.0.0.0 Safari/537.36",
            ),
        );

        let rquest = rquest::Client::builder().default_headers(headers).build()?;

        let postgres = build_postgres_pool(&config.server.postgres).await?;

        let repos = Arc::new(Repository {
            misc: Arc::new(MiscRepository::new(postgres.clone())),
            mkt_data: Arc::new(MarketDataRepository::new(postgres.clone())),
            stats: Arc::new(StatsRepository::new(postgres.clone())),
            imported: Arc::new(ImportedRepository::new(postgres.clone())),
            portfolio: Arc::new(SqlxPortfolioRepository::new(postgres.clone())),
            asset: Arc::new(CachedAssetDirectory::new(Arc::new(
                SqlxAssetDirectory::new(postgres.clone()),
            ))),
            user: Arc::new(SqlxUserRepository::new(postgres.clone())),
        });

        let providers = Arc::new(PriceProviders {
            kraken: Arc::new(KrakenProvider::new(http.clone(), &config.app.providers)),
            yahoo: Arc::new(match &config.app.providers.yahoo_base_url {
                Some(base) => YahooProvider::new(rquest.clone()).with_base_url(base),
                None => YahooProvider::new(rquest.clone()),
            }),
            ipapi: Arc::new(IpApi::new(http.clone(), &config.app.providers)),
        });

        let asset_service = Arc::new(
            AssetService::new(
                repos.asset.clone(),
                Arc::new(ProviderRoutedAssetProvider::new(
                    Arc::new(CatalogFiatAssetProvider::new(providers.yahoo.clone())),
                    Arc::new(KrakenAssetProvider::new(repos.mkt_data.clone())),
                )),
            )
            .with_listed_market_store(repos.mkt_data.clone()),
        );
        let market_data = Arc::new(
            MarketDataService::new(repos.mkt_data.clone())
                .with_listed_quote_provider(providers.yahoo.clone()),
        );
        let services = Services {
            mkt_data: market_data.clone(),
            portfolio: Arc::new(
                PortfolioService::new(repos.portfolio.clone(), asset_service.clone())
                    .with_market_data(market_data),
            ),
            asset: asset_service,
            asset_search: Arc::new(AssetSearchService::new(
                repos.mkt_data.clone(),
                providers.yahoo.clone(),
            )),
        };

        let (api_routes, openapi) = rest::build_openapi_router();
        let openapi_value = rest::openapi::openapi_value(&openapi)
            .map_err(|e| DcaError::StartupFailure("Failed to serialize OpenAPI".into(), e))?;

        let ctx = Arc::new(AppContextInner {
            config: config.clone(),
            http,
            postgres,
            openapi_value,
            services,
            repos,
            providers,
        });

        let merged_app = api_routes.route(
            "/api-doc/openapi.json",
            get(rest::openapi::get_openapi_json),
        );

        let app = merged_app
            .route_layer(
                ServiceBuilder::new()
                    .layer(TraceLayer::new_for_http())
                    .layer(middleware::from_fn_with_state(
                        ctx.clone(),
                        infra::stats::requests_stats,
                    ))
                    .layer(middleware::from_fn(infra::stats::latency_stats)),
            )
            .with_state(ctx.clone())
            .into_make_service_with_connect_info();

        let (hostname, port) = (&config.server.web.hostname, config.server.web.port);
        let addr = format!("{hostname}:{port}")
            .parse()
            .map_err(|e: AddrParseError| {
                DcaError::StartupFailure(
                    format!("Invalid hostname ({hostname}) or port ({port})"),
                    e.into(),
                )
            })?;

        let (stop_tx, _) = tokio::sync::watch::channel(false);
        Ok(Self {
            addr,
            app,
            ctx,
            worker_handlers: Vec::new(),
            stop_tx,
        })
    }

    /// Starts the HTTP server and its background workers until shutdown.
    pub async fn start(&mut self, _signal_handler: BoxFuture<'_, ()>) -> Result<()> {
        info!("Initializing metrics");
        self.init_metrics().await;

        // Conversions depend on the FX rates, so the server does not go online without them.
        info!("Ensuring FX rates are available");
        ensure_fx_rates(
            &self.ctx.repos.mkt_data,
            &self.ctx.services.mkt_data,
            &YahooFxFetcher::new(self.ctx.providers.clone()),
            FxStartupPolicy::default(),
        )
        .await?;

        // One query loads every catalog market, so the first readers find them in memory.
        // A failure is not fatal: a cold cache reads through to the database.
        match self.ctx.services.mkt_data.warm_up_market_cache().await {
            Ok(count) => info!("Warmed the market cache with {count} markets"),
            Err(e) => warn!("Cannot warm the market cache: {}", ErrorChain(&e)),
        }

        infra::stats::set_worker_enabled(infra::stats::Worker::Discovery, true);
        infra::stats::set_worker_enabled(infra::stats::Worker::Reconciliation, true);
        infra::stats::set_worker_enabled(infra::stats::Worker::Market, true);
        infra::stats::set_worker_enabled(
            infra::stats::Worker::Listed,
            self.ctx.config.app.providers.listed_refresh_per_second != 0,
        );
        info!("Starting MarketDiscovery worker");
        {
            let ctx = self.ctx.clone();
            let stop_rx = self.stop_tx.subscribe();
            let handle = spawn_supervised("MarketDiscovery", async move {
                let worker = MarketDiscoveryWorker::new(&ctx);
                worker.run(stop_rx).await
            });
            self.worker_handlers.push(handle);
        }

        info!("Starting PriceUpdater workers");
        {
            let ctx = self.ctx.clone();
            let stop_rx = self.stop_tx.subscribe();
            let handle = spawn_supervised("PriceUpdater", async move {
                let worker = PriceUpdaterWorker::new(&ctx, Duration::from_secs(5 * 60));
                worker.run_market_price_updates(stop_rx).await
            });
            self.worker_handlers.push(handle);
        }
        if self.ctx.config.app.providers.listed_refresh_per_second == 0 {
            info!("Listed asset price refresh is turned off");
        } else {
            let ctx = self.ctx.clone();
            let stop_rx = self.stop_tx.subscribe();
            let handle = spawn_supervised("ListedPriceUpdater", async move {
                let worker = PriceUpdaterWorker::new(&ctx, Duration::from_secs(5 * 60));
                worker.run_listed_price_updates(stop_rx).await
            });
            self.worker_handlers.push(handle);
        }

        info!("Starting DcaServer at {}", &self.addr);
        let listener = TcpListener::bind(&self.addr)
            .await
            .map_err(|e| DcaError::StartupFailure("Failed to start DcaServer".into(), e.into()))?;

        self.serve_on(listener).await
    }

    /// Serves the HTTP API on an already bound listener until the server fails.
    ///
    /// Unlike [`Self::start`] it neither requires FX rates nor starts the background
    /// workers, so tests can serve a server built by [`Self::try_new`] on an ephemeral port.
    pub async fn serve_on(&self, listener: TcpListener) -> Result<()> {
        axum::serve(listener, self.app.clone())
            .await
            .map_err(|e| DcaError::StartupFailure("Failed to start DcaServer".into(), e.into()))?;

        Ok(())
    }

    /// Registers backend metrics and refreshes counters stored in PostgreSQL.
    pub async fn init_metrics(&self) {
        describe_counter!(
            infra::stats::CACHE_LOOKUPS_TOTAL,
            Unit::Count,
            "Demand lookups by individual cache and outcome (hit or miss)"
        );
        describe_counter!(
            infra::stats::MARKET_CACHE_LOOKUPS_TOTAL,
            Unit::Count,
            "Demand lookups across both market caches by outcome (hit or miss)"
        );
        infra::stats::init_cache_counters();
        infra::stats::init_worker_counters();
        describe_counter!(
            infra::stats::VISITORS_TOTAL,
            Unit::Count,
            "Number of visits from real IP addresses"
        );
        describe_counter!(
            infra::stats::UNIQUE_VISITORS_TOTAL,
            Unit::Count,
            "Number of unique visitors from real IP addresses"
        );
        describe_counter!(
            infra::stats::REQUESTS_TOTAL,
            Unit::Count,
            "Number of requests processed, by route template and response status class"
        );
        describe_counter!(
            infra::stats::PROVIDER_REQUESTS_TOTAL,
            Unit::Count,
            "Outbound provider calls by provider, operation and outcome"
        );
        describe_histogram!(
            infra::stats::YAHOO_LIMITER_WAIT_SECONDS,
            Unit::Seconds,
            "Time Yahoo calls wait for a local rate-limiter slot"
        );
        describe_counter!(
            infra::stats::YAHOO_LIMITER_REJECTIONS_TOTAL,
            Unit::Count,
            "Yahoo calls rejected by the local rate limiter"
        );
        describe_counter!(
            infra::stats::YAHOO_UPSTREAM_RATE_LIMITS_TOTAL,
            Unit::Count,
            "HTTP 429 responses received from Yahoo"
        );
        describe_histogram!(
            infra::stats::PROVIDER_REQUEST_SECONDS,
            Unit::Seconds,
            "Duration of outbound provider calls, rate-limiter wait included"
        );
        describe_histogram!(
            infra::stats::SYNC_STAGE_SECONDS,
            Unit::Seconds,
            "Duration of the v2 portfolio synchronization stages"
        );
        describe_counter!(
            infra::stats::SYNC_EVENTS_TOTAL,
            Unit::Count,
            "Notable v2 portfolio synchronization events"
        );
        describe_counter!(
            infra::stats::PRICE_REFRESH_TOTAL,
            Unit::Count,
            "Refresh attempts of market prices by feed and result, one per market and pass"
        );
        describe_counter!(
            infra::stats::PRICE_PASSES_TOTAL,
            Unit::Count,
            "Price worker passes by worker and outcome"
        );
        describe_gauge!(
            infra::stats::WORKER_LAST_SUCCESS_TIMESTAMP_SECONDS,
            Unit::Seconds,
            "Unix time of the last successful pass of a background worker"
        );
        describe_counter!(
            infra::stats::WORKER_TICKS_TOTAL,
            Unit::Count,
            "Scheduled worker iterations by worker"
        );
        describe_gauge!(
            infra::stats::WORKER_LAST_TICK_TIMESTAMP_SECONDS,
            Unit::Seconds,
            "Unix time when each worker last began a scheduled iteration"
        );
        describe_gauge!(
            infra::stats::WORKER_RUNNING,
            Unit::Count,
            "Whether a worker task is running"
        );
        describe_gauge!(
            infra::stats::WORKER_ENABLED,
            Unit::Count,
            "Whether a worker is enabled in the current configuration"
        );
        describe_counter!(
            infra::stats::DISCOVERY_RUNS_TOTAL,
            Unit::Count,
            "Discovery and reconciliation attempts by operation and outcome"
        );
        describe_counter!(
            infra::stats::ASSET_METADATA_REFRESH_TOTAL,
            Unit::Count,
            "Request-driven metadata refresh lookup outcomes; resolved metadata is queued for storage"
        );
        describe_counter!(
            infra::stats::ASSET_METADATA_STORED_TOTAL,
            Unit::Count,
            "Existing asset metadata rows written by a refresh"
        );
        describe_gauge!(
            infra::stats::STORED_PRICES,
            Unit::Count,
            "Stored market prices by feed and state (unpriced, failing, outdated, ok), after the last pass"
        );
        describe_counter!(
            infra::stats::V1_UNPRICED_ASSETS_TOTAL,
            Unit::Count,
            "Assets a v1 response priced 0 for lack of a stored price or FX rate"
        );
        describe_histogram!(
            infra::stats::LATENCY_SUMMARY,
            Unit::Microseconds,
            "Summary of endpoint response time"
        );
        describe_counter!(
            infra::stats::IMPORTED_PORTFOLIOS_TOTAL,
            Unit::Count,
            "Number of portfolios imported"
        );

        // Refresh Prometheus stats
        if let Err(e) = refresh_visitors_stats(&self.ctx.repos.stats).await {
            error!("Failed to refresh Prometheus visitor metrics: {e:?}");
        }
        if let Err(e) = refresh_imported_portfolios_stats(&self.ctx.repos.stats).await {
            error!(
                "Failed to refresh Prometheus {} metric: {e:?}",
                infra::stats::IMPORTED_PORTFOLIOS_TOTAL
            );
        }
    }
}

async fn build_postgres_pool(config: &Postgres) -> Result<PgPool> {
    let url = config.connection_url();
    let pool = PgPoolOptions::new()
        .max_connections(50)
        .connect(&url)
        .await
        .map_err(|e| {
            DcaError::StartupFailure(
                format!(
                    "Error in building Postgres poll config (user={}, hostname={}, port={}, db={})",
                    config.user, config.hostname, config.port, config.database
                ),
                e.into(),
            )
        })?;

    let row: (i64,) = sqlx::query_as("SELECT $1")
        .bind(150_i64)
        .fetch_one(&pool)
        .await
        .map_err(|e| DcaError::StartupFailure("Failed to query Postgres".into(), e.into()))?;

    assert_eq!(row.0, 150);

    Ok(pool)
}

/// Restores aggregate visitor counters from the persisted per-IP visit counts.
async fn refresh_visitors_stats(stats_repo: &StatsRepository) -> Result<()> {
    let visitors = stats_repo.fetch_all_visitors().await?;
    let (total_visits, unique_visitors) = visitors.values().fold(
        (0_u64, 0_u64),
        |(total_visits, unique_visitors), &visit_count| {
            if visit_count > 0 {
                (total_visits + visit_count as u64, unique_visitors + 1)
            } else {
                (total_visits, unique_visitors)
            }
        },
    );

    counter!(infra::stats::VISITORS_TOTAL).increment(total_visits);
    counter!(infra::stats::UNIQUE_VISITORS_TOTAL).increment(unique_visitors);

    Ok(())
}

async fn refresh_imported_portfolios_stats(stats_repo: &StatsRepository) -> Result<()> {
    let count = stats_repo.get_imported_portfolio_count().await?;
    counter!(infra::stats::IMPORTED_PORTFOLIOS_TOTAL).increment(count as u64);

    Ok(())
}
