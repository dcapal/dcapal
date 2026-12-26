use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use rust_decimal::{Decimal, prelude::FromPrimitive};
use uuid::Uuid;

use crate::{
    app::{
        commands::{
            clone_portfolio_v2::ClonePortfolioV2Command,
            import_portfolio_v2::ImportPortfolioV2Command,
            sync_portfolios_v2::SyncPortfoliosV2Command,
        },
        domain::{
            asset::AssetRef,
            fiat::is_fiat,
            market_quote::QuoteStatus,
            portfolio::{PortfolioV2, SyncPortfoliosV2Response},
            portfolio_sync::plan_sync,
        },
        infra::{
            retry::retry_sync,
            stats::{SyncEvent, SyncStage, record_sync_event, record_v1_unpriced_assets},
        },
        services::{asset::AssetService, market_data::MarketDataService},
    },
    error::DcaError,
    ports::{
        inbound::rest::types::sync_portfolios::{
            PortfolioRequest, PortfolioResponse, SyncPortfoliosRequest, SyncPortfoliosResponse,
        },
        outbound::repository::{
            asset::AssetDirectoryError,
            portfolio::{PortfolioRepository, PortfolioRepositoryError},
            postgres::types::{AssetClass, PortfolioAssetRow, PortfolioRow, Provider},
        },
    },
};

/// Errors raised while synchronizing portfolios.
#[derive(Debug, thiserror::Error)]
pub enum PortfolioServiceError {
    #[error("portfolio cannot be updated")]
    CannotUpdate(#[source] PortfolioRepositoryError),
    #[error("portfolio repository failed")]
    Repository(#[source] PortfolioRepositoryError),
    #[error("portfolio response conversion failed")]
    ResponseConversion(#[source] crate::error::DcaError),
    #[error("portfolio synchronization conflict")]
    Conflict(#[source] PortfolioRepositoryError),
    #[error("stored prices could not be read to fill the v1 response")]
    MarketData(#[source] crate::error::DcaError),
    #[error("referenced assets could not be onboarded")]
    Asset(#[source] AssetDirectoryError),
    #[error("the saved Portfolio {0} is missing from its own synchronization result")]
    MissingSavedPortfolio(Uuid),
}

impl From<PortfolioRepositoryError> for PortfolioServiceError {
    fn from(error: PortfolioRepositoryError) -> Self {
        match error {
            error @ PortfolioRepositoryError::CannotUpdate => Self::CannotUpdate(error),
            error @ PortfolioRepositoryError::OwnershipConflict(_) => Self::CannotUpdate(error),
            error => Self::Repository(error),
        }
    }
}

impl From<PortfolioServiceError> for DcaError {
    fn from(error: PortfolioServiceError) -> Self {
        match error {
            PortfolioServiceError::CannotUpdate(error) => Self::ValidationFailure {
                message: "Portfolio cannot be updated".to_string(),
                source: Box::new(PortfolioServiceError::CannotUpdate(error)),
            },
            error => Self::ApplicationFailure {
                source: Box::new(error),
            },
        }
    }
}

/// Coordinates bidirectional portfolio synchronization between clients and storage.
pub struct PortfolioService {
    portfolio_repository: Arc<dyn PortfolioRepository>,
    assets: Arc<AssetService>,
    market_data: Option<Arc<MarketDataService>>,
}

impl PortfolioService {
    /// Creates a portfolio service using the supplied persistence port and the
    /// asset service that onboards assets referenced by v2 synchronization.
    pub fn new(
        portfolio_repository: Arc<dyn PortfolioRepository>,
        assets: Arc<AssetService>,
    ) -> Self {
        Self {
            portfolio_repository,
            assets,
            market_data: None,
        }
    }

    /// Sets the stored market data that prices the assets of v1 responses that
    /// carry no price of their own. Without it such assets are priced 0.
    pub fn with_market_data(mut self, market_data: Arc<MarketDataService>) -> Self {
        self.market_data = Some(market_data);
        self
    }

    /// Synchronizes a user's local portfolios with the server state.
    pub async fn sync_portfolios(
        &self,
        user_id: Uuid,
        req: SyncPortfoliosRequest,
    ) -> std::result::Result<SyncPortfoliosResponse, PortfolioServiceError> {
        let req = normalize_sync_request(req);

        retry_sync(
            || self.sync_once(user_id, &req),
            PortfolioServiceError::is_retryable_concurrency,
        )
        .await
    }

    async fn sync_once(
        &self,
        user_id: Uuid,
        req: &SyncPortfoliosRequest,
    ) -> std::result::Result<SyncPortfoliosResponse, PortfolioServiceError> {
        let db_portfolios = self
            .portfolio_repository
            .get_user_portfolios_with_assets(user_id)
            .await
            .map_err(PortfolioServiceError::from)?;

        let client_map: HashMap<Uuid, PortfolioRequest> = req
            .portfolios
            .iter()
            .map(|pf| (pf.id, pf.clone()))
            .collect();

        // Response data
        let mut updated_rows: Vec<(PortfolioRow, Vec<PortfolioAssetRow>)> = Vec::new();
        let mut deleted_portfolios = Vec::new();

        // Process server-side portfolios
        for db_pf in db_portfolios.clone() {
            if let Some(client_pf) = client_map.get(&db_pf.0.id) {
                if db_pf.0.deleted {
                    deleted_portfolios.push(db_pf.0.id);
                } else if db_pf.0.last_updated_at > client_pf.last_updated_at {
                    updated_rows.push(db_pf);
                }
                // portfolios not on client side
            } else if db_pf.0.deleted {
                deleted_portfolios.push(db_pf.0.id);
            } else {
                updated_rows.push(db_pf);
            }
        }

        // Process client-side portfolios
        for client_pf in &req.portfolios {
            // Check if portfolio exists in db, if so, update if client data is newer
            if let Some(db_pf) = db_portfolios.iter().find(|pf| pf.0.id == client_pf.id) {
                if db_pf.0.deleted {
                    deleted_portfolios.push(db_pf.0.id);
                } else if client_pf.last_updated_at > db_pf.0.last_updated_at {
                    self.portfolio_repository
                        .upsert(user_id, client_pf.clone())
                        .await
                        .map_err(PortfolioServiceError::from)?;
                }
            } else {
                self.portfolio_repository
                    .upsert(user_id, client_pf.clone())
                    .await
                    .map_err(PortfolioServiceError::from)?;
            }
        }

        // Process deleted portfolios
        for deleted_pf in &req.deleted_portfolios {
            self.portfolio_repository
                .soft_delete(user_id, *deleted_pf)
                .await
                .map_err(PortfolioServiceError::from)?;
        }

        // Rows are projected after the loops: v1 needs a price on every asset, so
        // the unpriced ones are filled in a single batch for all returned portfolios.
        self.fill_missing_prices(&mut updated_rows).await?;
        let updated_portfolios = updated_rows
            .into_iter()
            .map(|row| {
                PortfolioResponse::try_from(row).map_err(PortfolioServiceError::ResponseConversion)
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;

        Ok(SyncPortfoliosResponse {
            updated_portfolios,
            deleted_portfolios,
        })
    }

    /// Gives every asset of `portfolios` that has no manual price (or a 0 one, see
    /// [`is_unpriced`]) a price for the v1 response, on the given copies of the rows.
    ///
    /// v1 requires a price per asset, while v2 stores none for provider-priced
    /// assets (such as imported ones). An existing average buy price is a cost basis
    /// and is never replaced. A missing one is always returned as 0 by v1 (see the
    /// projection): clients keep the 0, which is stored as no value, and use the
    /// current price for gain calculations.
    ///
    /// The price is the stored provider price converted into the quote currency of the Portfolio; for fiat cash it is the
    /// FX rate of the currency itself. Only storage is read, with one batched price
    /// lookup, never a provider. An asset that cannot be priced (no stored price or
    /// no FX rate) gets 0 rather than failing the whole synchronization.
    async fn fill_missing_prices(
        &self,
        portfolios: &mut [(PortfolioRow, Vec<PortfolioAssetRow>)],
    ) -> std::result::Result<(), PortfolioServiceError> {
        let is_cash = |asset: &PortfolioAssetRow| {
            asset.provider == Provider::YF && is_fiat(asset.symbol.trim())
        };

        // The assets to price from a stored market price: unpriced and not fiat cash.
        let mut references = Vec::new();
        let mut seen = HashSet::new();
        for (_, assets) in portfolios.iter() {
            for asset in assets.iter().filter(|a| is_unpriced(a) && !is_cash(a)) {
                let reference = AssetRef::new(asset.provider.into(), &asset.symbol);
                if seen.insert(reference.clone()) {
                    references.push(reference);
                }
            }
        }
        if references.is_empty()
            && !portfolios
                .iter()
                .any(|(_, assets)| assets.iter().any(|a| is_unpriced(a) && is_cash(a)))
        {
            return Ok(());
        }
        let Some(market_data) = &self.market_data else {
            zero_missing_prices(portfolios);
            return Ok(());
        };

        let quotes = if references.is_empty() {
            Vec::new()
        } else {
            market_data
                .stored_prices(&references)
                .await
                .map_err(PortfolioServiceError::MarketData)?
        };
        let stored: HashMap<AssetRef, (f64, String)> = quotes
            .into_iter()
            .filter(|quote| quote.status == QuoteStatus::Usable)
            .filter_map(|quote| Some((quote.asset, (quote.price?, quote.currency?))))
            .collect();

        // One FX lookup per distinct currency pair, whatever the number of assets.
        let mut pairs: HashSet<(String, String)> = HashSet::new();
        for (portfolio, assets) in portfolios.iter() {
            let quote_ccy = portfolio.currency.to_uppercase();
            for asset in assets.iter().filter(|a| is_unpriced(a)) {
                let from = if is_cash(asset) {
                    asset.symbol.trim().to_uppercase()
                } else {
                    let reference = AssetRef::new(asset.provider.into(), &asset.symbol);
                    match stored.get(&reference) {
                        Some((_, currency)) => currency.to_uppercase(),
                        None => continue,
                    }
                };
                pairs.insert((from, quote_ccy.clone()));
            }
        }
        let mut rates: HashMap<(String, String), f64> = HashMap::new();
        for (base, quote) in pairs {
            let fx = market_data
                .fx_rate(&base, &quote)
                .await
                .map_err(PortfolioServiceError::MarketData)?;
            if let Some(rate) = fx.rate.filter(|rate| *rate > 0.0) {
                rates.insert((base, quote), rate);
            }
        }

        let mut unpriced = 0;
        for (portfolio, assets) in portfolios.iter_mut() {
            let quote_ccy = portfolio.currency.to_uppercase();
            for asset in assets.iter_mut().filter(|a| is_unpriced(a)) {
                let price = if is_cash(asset) {
                    rates
                        .get(&(asset.symbol.trim().to_uppercase(), quote_ccy.clone()))
                        .copied()
                } else {
                    let reference = AssetRef::new(asset.provider.into(), &asset.symbol);
                    stored.get(&reference).and_then(|(price, currency)| {
                        rates
                            .get(&(currency.to_uppercase(), quote_ccy.clone()))
                            .map(|rate| price * rate)
                    })
                };
                let price = price
                    .and_then(Decimal::from_f64)
                    .filter(|price| price.is_sign_positive() && !price.is_zero());
                unpriced += u64::from(price.is_none());
                let price = price.unwrap_or(Decimal::ZERO);
                asset.manual_price = Some(price);
                // The market price is not a cost basis the user entered.
                asset.average_buy_price.get_or_insert(Decimal::ZERO);
            }
        }
        record_v1_unpriced_assets(unpriced);
        Ok(())
    }

    /// Synchronizes validated complete v2 Portfolio aggregates by planning the
    /// outcome from a stored snapshot and applying that plan atomically.
    ///
    /// Emits the `load` and `apply` stage durations once per attempt of the
    /// retried cycle (`resolve` and `onboard` come from the asset service) and
    /// the sync events `stale_retry` (per stale-snapshot retry), `pull_only`
    /// and `conflict` (retries exhausted).
    pub async fn sync_portfolios_v2(
        &self,
        command: SyncPortfoliosV2Command,
    ) -> std::result::Result<SyncPortfoliosV2Response, PortfolioServiceError> {
        let user_id = command.user_id();
        // Shared asset rows are stored before the plan is applied so that no
        // provider or directory round trip happens while rows are locked.
        // Only assets the directory lacked or held unconfirmed need writing;
        // provider-confirmed ones are skipped.
        self.assets
            .onboard(
                command.assets_to_upsert(),
                command.assets_to_confirm(),
                command.assets_to_record_attempts(),
                command.first_listed_quotes(),
                command.asset_refreshes_to_store(),
            )
            .await
            .map_err(PortfolioServiceError::Asset)?;
        let request = command.into_request();
        // The whole read-plan-apply cycle is the retried unit, so a stale
        // snapshot or a serialization conflict re-plans from fresh data.
        let response = retry_sync(
            || async {
                let snapshot = {
                    let _timer = SyncStage::Load.timer();
                    self.portfolio_repository
                        .load_sync_snapshot(user_id)
                        .await?
                };
                let plan = plan_sync(&snapshot, &request);
                // A pull-only plan changes nothing, so there is nothing to
                // lock or verify: the response is a consistent view of the
                // snapshot, which was read in a single transaction.
                if plan.writes.is_empty() && plan.tombstones.is_empty() {
                    record_sync_event(SyncEvent::PullOnly, 1);
                    return Ok(plan.response);
                }
                {
                    let _timer = SyncStage::Apply.timer();
                    self.portfolio_repository
                        .apply_sync_plan(user_id, &plan)
                        .await?;
                }
                Ok(plan.response)
            },
            // The retry helper only asks this when another attempt will
            // follow, so a stale snapshot counted here is a real retry.
            |error: &PortfolioRepositoryError| {
                let retry = error.is_retryable_concurrency();
                if retry && matches!(error, PortfolioRepositoryError::StaleSnapshot) {
                    record_sync_event(SyncEvent::StaleRetry, 1);
                }
                retry
            },
        )
        .await;

        match response {
            Ok(response) => Ok(response),
            Err(error) if error.is_retryable_concurrency() => {
                record_sync_event(SyncEvent::Conflict, 1);
                Err(PortfolioServiceError::Conflict(error))
            }
            Err(error) => Err(PortfolioServiceError::from(error)),
        }
    }
}

impl PortfolioService {
    /// Saves an Imported portfolio as a new Portfolio and returns it.
    ///
    /// The new Portfolio is written by the regular v2 synchronization flow, so
    /// it is stored atomically or not at all.
    pub async fn import_portfolio_v2(
        &self,
        command: ImportPortfolioV2Command,
    ) -> std::result::Result<PortfolioV2, PortfolioServiceError> {
        let id = command.portfolio_id();
        self.save_new_portfolio(id, command.into_sync()).await
    }

    /// Saves a copy of one of the user's Portfolios under a new identity and
    /// returns it. The source Portfolio is not modified.
    pub async fn clone_portfolio_v2(
        &self,
        command: ClonePortfolioV2Command,
    ) -> std::result::Result<PortfolioV2, PortfolioServiceError> {
        let id = command.portfolio_id();
        self.save_new_portfolio(id, command.into_sync()).await
    }

    /// Synchronizes a command that creates the Portfolio `id` and picks that
    /// Portfolio out of the synchronization result, which also echoes the
    /// user's other Portfolios.
    async fn save_new_portfolio(
        &self,
        id: Uuid,
        command: SyncPortfoliosV2Command,
    ) -> std::result::Result<PortfolioV2, PortfolioServiceError> {
        self.sync_portfolios_v2(command)
            .await?
            .updated_portfolios
            .into_iter()
            .find(|portfolio| portfolio.id == id)
            .ok_or(PortfolioServiceError::MissingSavedPortfolio(id))
    }
}

impl PortfolioServiceError {
    fn is_retryable_concurrency(&self) -> bool {
        matches!(self, Self::Repository(error) if error.is_retryable_concurrency())
    }
}

/// Whether a stored asset has no usable price: none was saved, or 0, which an older
/// backend stored for assets it could not price (a price of 0 is never a real one).
fn is_unpriced(asset: &PortfolioAssetRow) -> bool {
    asset.manual_price.is_none_or(|price| price.is_zero())
}

/// Prices every unpriced asset 0, when no market data is available.
fn zero_missing_prices(portfolios: &mut [(PortfolioRow, Vec<PortfolioAssetRow>)]) {
    for (_, assets) in portfolios {
        for asset in assets.iter_mut().filter(|a| is_unpriced(a)) {
            record_v1_unpriced_assets(1);
            asset.manual_price = Some(Decimal::ZERO);
            asset.average_buy_price.get_or_insert(Decimal::ZERO);
        }
    }
}

fn normalize_sync_request(mut req: SyncPortfoliosRequest) -> SyncPortfoliosRequest {
    for portfolio in &mut req.portfolios {
        portfolio.assets.retain_mut(|asset| {
            let Some(provider) = Provider::from_legacy(&asset.provider) else {
                return false;
            };

            let asset_class = AssetClass::from_legacy(&asset.aclass);
            // Fiat currencies are Yahoo assets: older clients that still send them
            // as Kraken cash are mapped to Yahoo so no new Kraken cash rows appear.
            let provider = if provider == Provider::Kraken
                && asset_class == AssetClass::Cash
                && is_fiat(asset.symbol.trim())
            {
                Provider::YF
            } else {
                provider
            };

            asset.provider = provider.as_legacy_name().to_string();
            asset.aclass = asset_class.as_legacy_name().to_string();
            true
        });
    }

    req
}

#[cfg(test)]
mod tests {
    use std::{
        borrow::Cow,
        error::Error as StdError,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };

    use async_trait::async_trait;
    use jiff::Timestamp;
    use rust_decimal::Decimal;

    use super::*;
    use crate::app::commands::sync_portfolios_v2::SyncPortfoliosV2Command;
    use crate::app::domain::{
        asset::{AssetRef, ResolvedAsset},
        portfolio::{
            AllocationMode, AssetClass, PortfolioAssetV2, PortfolioV2, Provider,
            SyncPortfoliosV2Request,
        },
        portfolio_sync::{
            PortfolioContent, PortfolioVersion, StoredPortfolio, SyncPlan, SyncSnapshot,
            TombstoneKind, WriteKind,
        },
    };
    use crate::ports::inbound::rest::types::sync_portfolios::PortfolioAssetRequest;
    use crate::ports::outbound::repository::{
        portfolio::{MockPortfolioRepository, PortfolioRepository},
        postgres::types::{FeeFields, PortfolioAssetRow, PortfolioRow},
    };
    use crate::ports::outbound::{
        adapter::{MockAssetProvider, ProviderAsset},
        repository::asset::MockAssetDirectory,
    };

    #[test]
    fn sync_normalization_maps_aliases_and_drops_unsupported_assets() {
        // GIVEN a sync request with mixed-case aliases and an unsupported provider,
        // WHEN the request is normalized, THEN supported assets use canonical v1 names
        // and unsupported assets are removed.
        let mut request = valid_request();
        request.portfolios[0].assets.push(PortfolioAssetRequest {
            symbol: "BTC".to_string(),
            name: "Bitcoin".to_string(),
            aclass: "cash".to_string(),
            base_ccy: "EUR".to_string(),
            provider: "kRaKeN".to_string(),
            qty: Decimal::ONE,
            target_weight: Decimal::ONE,
            price: Decimal::ONE,
            average_buy_price: Decimal::ONE,
            fees: None,
        });
        request.portfolios[0].assets.push(PortfolioAssetRequest {
            symbol: "SPY".to_string(),
            name: "S&P 500".to_string(),
            aclass: "EQUITY".to_string(),
            base_ccy: "USD".to_string(),
            provider: "IBKR".to_string(),
            qty: Decimal::ONE,
            target_weight: Decimal::ONE,
            price: Decimal::ONE,
            average_buy_price: Decimal::ONE,
            fees: None,
        });

        let normalized = normalize_sync_request(request);
        let assets = &normalized.portfolios[0].assets;

        assert_eq!(assets.len(), 2);
        assert_eq!(assets[0].provider, "YF");
        assert_eq!(assets[0].aclass, "EQUITY");
        assert_eq!(assets[1].provider, "DCAPal");
        assert_eq!(assets[1].aclass, "CURRENCY");
    }

    #[test]
    fn sync_normalization_maps_kraken_fiat_cash_to_yahoo() {
        // GIVEN a v1 sync request holding EUR as Kraken (DCAPal) cash,
        // WHEN the request is normalized,
        // THEN the asset becomes a Yahoo asset, since fiat currencies are Yahoo assets.
        let mut request = valid_request();
        request.portfolios[0].assets[0].symbol = "eur".to_string();
        request.portfolios[0].assets[0].aclass = "CURRENCY".to_string();
        request.portfolios[0].assets[0].provider = "DCAPal".to_string();

        let normalized = normalize_sync_request(request);

        assert_eq!(normalized.portfolios[0].assets[0].provider, "YF");
    }

    #[test]
    fn sync_normalization_maps_mixed_case_padded_kraken_fiat_cash_to_yahoo() {
        // GIVEN a v1 sync request holding " eUr " (mixed case, padded) as Kraken cash,
        // WHEN the request is normalized,
        // THEN the case-insensitive fiat check still maps it to Yahoo, while a
        // non-fiat cash symbol stays on Kraken.
        let mut request = valid_request();
        request.portfolios[0].assets[0].symbol = " eUr ".to_string();
        request.portfolios[0].assets[0].aclass = "CURRENCY".to_string();
        request.portfolios[0].assets[0].provider = "DCAPal".to_string();
        let mut other = request.portfolios[0].assets[0].clone();
        other.symbol = "DoGe".to_string();
        request.portfolios[0].assets.push(other);

        let normalized = normalize_sync_request(request);
        let assets = &normalized.portfolios[0].assets;

        assert_eq!(assets[0].provider, "YF");
        assert_eq!(assets[1].provider, "DCAPal");
    }

    #[test]
    fn sync_normalization_retains_portfolios_when_all_assets_are_unsupported() {
        // GIVEN a portfolio containing only unsupported providers, WHEN the sync request
        // is normalized, THEN the portfolio remains with an empty asset set.
        let mut request = valid_request();
        request.portfolios[0].assets[0].provider = "IBKR".to_string();

        let normalized = normalize_sync_request(request);

        assert_eq!(normalized.portfolios.len(), 1);
        assert!(normalized.portfolios[0].assets.is_empty());
    }

    /// Asset service for tests that never touch assets; any call panics the mocks.
    fn unused_assets() -> Arc<AssetService> {
        Arc::new(AssetService::new(
            Arc::new(MockAssetDirectory::new()),
            Arc::new(MockAssetProvider::new()),
        ))
    }

    fn resolved_vwce() -> ResolvedAsset {
        ResolvedAsset {
            provider: Provider::YF,
            symbol: "VWCE".to_string(),
            name: "Asset".to_string(),
            currency: "EUR".to_string(),
            asset_class: AssetClass::Equity,
        }
    }

    /// Provider that knows VWCE, used when the directory lacks it.
    fn vwce_provider() -> MockAssetProvider {
        let mut provider = MockAssetProvider::new();
        provider.expect_lookup().returning(|_| {
            Ok(Some(ProviderAsset {
                asset: resolved_vwce(),
                name_authoritative: true,
                first_quote: None,
            }))
        });
        provider
    }

    /// Asset service whose directory lacks VWCE, whose provider knows it, and
    /// which records every onboarding call as `"onboard"` in `log`.
    fn logging_assets(log: &Arc<Mutex<Vec<&'static str>>>) -> Arc<AssetService> {
        let mut directory = MockAssetDirectory::new();
        directory.expect_find_by_refs().returning(|_| Ok(vec![]));
        let onboard_log = log.clone();
        directory
            .expect_upsert_resolved()
            .times(1)
            .returning(move |assets| {
                assert_eq!(assets, [resolved_vwce()]);
                onboard_log.lock().unwrap().push("onboard");
                Ok(assets.iter().map(AssetRef::from).collect())
            });
        Arc::new(AssetService::new(
            Arc::new(directory),
            Arc::new(vwce_provider()),
        ))
    }

    #[tokio::test]
    async fn v2_known_assets_are_not_onboarded() {
        // GIVEN a v2 sync whose only asset is already in the shared directory,
        // WHEN the service synchronizes it,
        // THEN the directory is never asked to insert anything (no insert expectation).
        let repository = Arc::new(RetryRepository::new(0, "23505"));
        let mut directory = MockAssetDirectory::new();
        directory.expect_find_by_refs().returning(|_| {
            Ok(vec![crate::app::domain::asset::StoredAsset {
                asset: resolved_vwce(),
                source: crate::app::domain::asset::MetadataSource::ProviderConfirmed,
                last_confirm_attempt: None,
            }])
        });
        directory.expect_upsert_resolved().never();
        let assets = Arc::new(AssetService::new(
            Arc::new(directory),
            Arc::new(MockAssetProvider::new()),
        ));
        let service = PortfolioService::new(repository.clone(), assets.clone());

        service
            .sync_portfolios_v2(valid_v2_command(repository.as_ref(), &assets).await)
            .await
            .expect("known-only sync should succeed");
    }

    #[tokio::test]
    async fn v2_onboards_assets_once_before_the_retried_transaction() {
        // GIVEN a v2 sync whose repository fails twice with serialization
        // conflicts before succeeding,
        // WHEN the service synchronizes it,
        // THEN assets are onboarded exactly once, before the first attempt, and the
        // read-plan-apply cycle is retried without onboarding again.
        let log = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(RetryRepository::new(2, "40001").with_log(log.clone()));
        let attempts = &repository.upsert_attempts;
        let assets = logging_assets(&log);
        let service = PortfolioService::new(repository.clone(), assets.clone());

        service
            .sync_portfolios_v2(valid_v2_command(repository.as_ref(), &assets).await)
            .await
            .expect("third v2 attempt should succeed");

        assert_eq!(attempts.load(Ordering::Relaxed), 3);
        assert_eq!(
            *log.lock().unwrap(),
            ["onboard", "load", "apply", "load", "apply", "load", "apply"]
        );
    }

    #[tokio::test]
    async fn v2_retry_exhaustion_returns_conflict() {
        // GIVEN a v2 sync that keeps failing with serialization failures, WHEN
        // all attempts are exhausted, THEN the service returns Conflict.
        let log = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(RetryRepository::new(3, "40001"));
        let attempts = &repository.upsert_attempts;
        let assets = logging_assets(&log);
        let service = PortfolioService::new(repository.clone(), assets.clone());

        let error = service
            .sync_portfolios_v2(valid_v2_command(repository.as_ref(), &assets).await)
            .await
            .expect_err("retry exhaustion should return a conflict");

        assert_eq!(attempts.load(Ordering::Relaxed), 3);
        assert!(matches!(error, PortfolioServiceError::Conflict(_)));
    }

    #[tokio::test]
    async fn v2_permanent_failure_is_not_retried() {
        // GIVEN a v2 sync that fails with a non-concurrency database error,
        // WHEN the service executes it, THEN it returns the repository error
        // after one total attempt.
        let log = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(RetryRepository::new(3, "23505"));
        let attempts = &repository.upsert_attempts;
        let assets = logging_assets(&log);
        let service = PortfolioService::new(repository.clone(), assets.clone());

        let error = service
            .sync_portfolios_v2(valid_v2_command(repository.as_ref(), &assets).await)
            .await
            .expect_err("permanent v2 failure should fail immediately");

        assert_eq!(attempts.load(Ordering::Relaxed), 1);
        assert!(matches!(error, PortfolioServiceError::Repository(_)));
    }

    #[tokio::test]
    async fn v2_onboarding_failure_skips_the_transaction() {
        // GIVEN a directory that fails while onboarding assets,
        // WHEN the service synchronizes a v2 aggregate,
        // THEN it fails with an asset error and never opens the repository transaction.
        let repository = Arc::new(RetryRepository::new(0, "23505"));
        let attempts = &repository.upsert_attempts;
        let mut directory = MockAssetDirectory::new();
        directory.expect_find_by_refs().returning(|_| Ok(vec![]));
        directory.expect_upsert_resolved().returning(|_| {
            Err(
                crate::ports::outbound::repository::asset::AssetDirectoryError::CorruptData(
                    "boom".to_string(),
                ),
            )
        });
        let assets = Arc::new(AssetService::new(
            Arc::new(directory),
            Arc::new(vwce_provider()),
        ));
        let service = PortfolioService::new(repository.clone(), assets.clone());

        let error = service
            .sync_portfolios_v2(valid_v2_command(repository.as_ref(), &assets).await)
            .await
            .expect_err("onboarding failure should abort");

        assert_eq!(attempts.load(Ordering::Relaxed), 0);
        assert!(matches!(error, PortfolioServiceError::Asset(_)));
    }

    #[tokio::test]
    async fn serialization_failure_retries_twice_then_succeeds() {
        // GIVEN a sync that encounters two serialization failures, WHEN the service retries it,
        // THEN the third total attempt succeeds.
        let repository = Arc::new(RetryRepository::new(2, "40001"));
        let attempts = &repository.upsert_attempts;
        let service = PortfolioService::new(repository.clone(), unused_assets());

        service
            .sync_portfolios(Uuid::new_v4(), valid_request())
            .await
            .expect("third attempt should succeed");

        assert_eq!(attempts.load(Ordering::Relaxed), 3);
    }

    #[tokio::test]
    async fn sync_sends_only_supported_normalized_assets_to_repository() {
        // GIVEN a sync request with valid and unsupported assets, WHEN the service synchronizes it,
        // THEN the repository receives the portfolio with only canonical supported assets.
        let repository = Arc::new(RetryRepository::new(0, "23505"));
        let mut request = valid_request();
        request.portfolios[0].assets.push(PortfolioAssetRequest {
            symbol: "BTC".to_string(),
            name: "Bitcoin".to_string(),
            aclass: "CURRENCY".to_string(),
            base_ccy: "EUR".to_string(),
            provider: "IBKR".to_string(),
            qty: Decimal::ONE,
            target_weight: Decimal::ZERO,
            price: Decimal::ONE,
            average_buy_price: Decimal::ONE,
            fees: None,
        });
        let service = PortfolioService::new(repository.clone(), unused_assets());

        service
            .sync_portfolios(Uuid::new_v4(), request)
            .await
            .expect("supported assets should synchronize");

        let synced = repository
            .last_upserted_portfolio
            .lock()
            .unwrap()
            .clone()
            .expect("repository should receive a portfolio");
        assert_eq!(synced.assets.len(), 1);
        assert_eq!(synced.assets[0].provider, "YF");
        assert_eq!(synced.assets[0].aclass, "EQUITY");
    }

    #[tokio::test]
    async fn sync_sends_an_empty_portfolio_when_all_assets_are_unsupported() {
        // GIVEN a portfolio whose assets all use unsupported providers, WHEN it synchronizes,
        // THEN the repository receives the parent portfolio with an empty asset list.
        let repository = Arc::new(RetryRepository::new(0, "23505"));
        let mut request = valid_request();
        request.portfolios[0].assets[0].provider = "IBKR".to_string();
        let service = PortfolioService::new(repository.clone(), unused_assets());

        service
            .sync_portfolios(Uuid::new_v4(), request)
            .await
            .expect("empty portfolio should synchronize");

        let synced = repository
            .last_upserted_portfolio
            .lock()
            .unwrap()
            .clone()
            .expect("repository should receive a portfolio");
        assert!(synced.assets.is_empty());
    }

    #[tokio::test]
    async fn deadlock_failure_is_retried() {
        // GIVEN a deadlock detected during synchronization, WHEN the service retries it,
        // THEN it performs another complete attempt and succeeds.
        let repository = Arc::new(RetryRepository::new(1, "40P01"));
        let attempts = &repository.upsert_attempts;
        let service = PortfolioService::new(repository.clone(), unused_assets());

        service
            .sync_portfolios(Uuid::new_v4(), valid_request())
            .await
            .expect("second attempt should succeed");

        assert_eq!(attempts.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn retryable_failure_is_returned_after_three_attempts() {
        // GIVEN a sync that keeps failing with serialization failures, WHEN all retry attempts are used,
        // THEN the service returns the final repository error after three total attempts.
        let repository = Arc::new(RetryRepository::new(3, "40001"));
        let attempts = &repository.upsert_attempts;
        let service = PortfolioService::new(repository.clone(), unused_assets());

        let error = service
            .sync_portfolios(Uuid::new_v4(), valid_request())
            .await
            .expect_err("retry exhaustion should fail the sync");

        assert_eq!(attempts.load(Ordering::Relaxed), 3);
        assert!(matches!(
            error,
            PortfolioServiceError::Repository(
                PortfolioRepositoryError::Database(sqlx::Error::Database(database_error))
            ) if database_error.code().as_deref() == Some("40001")
        ));
    }

    #[tokio::test]
    async fn non_concurrency_failure_is_not_retried() {
        // GIVEN a non-concurrency database failure, WHEN synchronization starts,
        // THEN it fails immediately without another attempt.
        let repository = Arc::new(RetryRepository::new(3, "23505"));
        let attempts = &repository.upsert_attempts;
        let service = PortfolioService::new(repository.clone(), unused_assets());

        let error = service
            .sync_portfolios(Uuid::new_v4(), valid_request())
            .await
            .expect_err("non-concurrency failure should fail immediately");

        assert_eq!(attempts.load(Ordering::Relaxed), 1);
        assert!(!error.is_retryable_concurrency());
    }

    async fn valid_v2_command(
        repository: &dyn PortfolioRepository,
        assets: &AssetService,
    ) -> SyncPortfoliosV2Command {
        v2_command(
            repository,
            assets,
            vec![v2_portfolio(Uuid::new_v4(), Timestamp::now())],
            Vec::new(),
        )
        .await
    }

    /// A Simple v2 aggregate holding VWCE, last updated at `updated_at`.
    fn v2_portfolio(id: Uuid, updated_at: Timestamp) -> PortfolioV2 {
        PortfolioV2 {
            id,
            name: "Portfolio".to_string(),
            quote_currency: "EUR".to_string(),
            allocation_mode: AllocationMode::Simple,
            drift_band: None,
            fees: None,
            assets: vec![PortfolioAssetV2 {
                asset: AssetRef::new(Provider::YF, "VWCE"),
                asset_class_override: None,
                quantity: Decimal::ONE,
                target_weight: Some(Decimal::from(100)),
                manual_price: None,
                average_buy_price: None,
                fees: None,
            }],
            strategic_allocation: None,
            last_updated_at: updated_at,
        }
    }

    async fn v2_command(
        repository: &dyn PortfolioRepository,
        assets: &AssetService,
        portfolios: Vec<PortfolioV2>,
        deleted_portfolios: Vec<Uuid>,
    ) -> SyncPortfoliosV2Command {
        SyncPortfoliosV2Command::try_new(
            Uuid::nil(),
            SyncPortfoliosV2Request {
                schema_version: 2,
                portfolios,
                deleted_portfolios,
            },
            repository,
            assets,
        )
        .await
        .expect("v2 fixture should be valid")
    }

    /// The stored form of a live Portfolio with no assets.
    fn stored_portfolio(id: Uuid, updated_at: Timestamp) -> StoredPortfolio {
        StoredPortfolio {
            id,
            version: PortfolioVersion {
                deleted: false,
                last_updated_at: updated_at,
                updated_at,
            },
            content: Some(PortfolioContent {
                name: "Stored".to_string(),
                quote_currency: "EUR".to_string(),
                allocation_mode: AllocationMode::Simple,
                drift_band: None,
                fees: None,
                strategic_allocation_present: false,
                assets: Vec::new(),
                class_targets: Vec::new(),
            }),
        }
    }

    fn stored_tombstone(id: Uuid) -> StoredPortfolio {
        StoredPortfolio {
            id,
            version: PortfolioVersion {
                deleted: true,
                last_updated_at: Timestamp::now(),
                updated_at: Timestamp::now(),
            },
            content: None,
        }
    }

    /// A command repository for tests whose service uses a different mock.
    fn command_repository() -> RetryRepository {
        RetryRepository::new(0, "23505")
    }

    #[tokio::test]
    async fn v2_happy_path_loads_then_applies_the_planned_writes_once() {
        // GIVEN a user with no stored Portfolio and a v2 sync of one new Portfolio,
        // WHEN the service synchronizes it,
        // THEN the snapshot is loaded once, a plan creating that Portfolio is
        // applied once, and the planned response is returned.
        let id = Uuid::new_v4();
        let mut repository = MockPortfolioRepository::new();
        repository
            .expect_load_sync_snapshot()
            .times(1)
            .returning(|_| Box::pin(async { Ok(SyncSnapshot::default()) }));
        repository
            .expect_apply_sync_plan()
            .times(1)
            .withf(move |_, plan| {
                plan.writes.len() == 1
                    && plan.writes[0].kind == WriteKind::Create
                    && plan.writes[0].id == id
                    && plan.tombstones.is_empty()
            })
            .returning(|_, _| Box::pin(async { Ok(()) }));
        let assets = unknown_free_assets();
        let command = v2_command(
            &command_repository(),
            &assets,
            vec![v2_portfolio(id, Timestamp::now())],
            Vec::new(),
        )
        .await;
        let service = PortfolioService::new(Arc::new(repository), assets.clone());

        let response = service
            .sync_portfolios_v2(command)
            .await
            .expect("sync should succeed");

        assert_eq!(response.updated_portfolios.len(), 1);
        assert_eq!(response.updated_portfolios[0].id, id);
        assert!(response.deleted_portfolios.is_empty());
    }

    /// Asset service whose directory already holds VWCE as provider-confirmed.
    fn unknown_free_assets() -> Arc<AssetService> {
        let mut directory = MockAssetDirectory::new();
        directory.expect_find_by_refs().returning(|_| {
            Ok(vec![crate::app::domain::asset::StoredAsset {
                asset: resolved_vwce(),
                source: crate::app::domain::asset::MetadataSource::ProviderConfirmed,
                last_confirm_attempt: None,
            }])
        });
        directory.expect_upsert_resolved().never();
        Arc::new(AssetService::new(
            Arc::new(directory),
            Arc::new(MockAssetProvider::new()),
        ))
    }

    #[tokio::test]
    async fn v2_stale_snapshot_replans_from_a_fresh_load() {
        // GIVEN an apply that fails once with a stale snapshot, and a second
        // snapshot in which the Portfolio meanwhile became a tombstone,
        // WHEN the service synchronizes a new aggregate of that Portfolio,
        // THEN assets are onboarded once, the snapshot is reloaded, the second
        // plan writes nothing, is not applied, and reports the Portfolio
        // deleted.
        let id = Uuid::new_v4();
        let log = Arc::new(Mutex::new(Vec::new()));
        let assets = logging_assets(&log);
        let mut repository = MockPortfolioRepository::new();
        let mut loads = 0;
        repository
            .expect_load_sync_snapshot()
            .times(2)
            .returning(move |_| {
                loads += 1;
                let snapshot = if loads == 1 {
                    SyncSnapshot::default()
                } else {
                    SyncSnapshot {
                        portfolios: vec![stored_tombstone(id)],
                    }
                };
                Box::pin(async move { Ok(snapshot) })
            });
        // Only the first attempt reaches the repository: the second plan has
        // nothing to write, so it is answered without applying.
        repository
            .expect_apply_sync_plan()
            .times(1)
            .returning(move |_, plan| {
                assert_eq!(plan.writes.len(), 1);
                Box::pin(async { Err(PortfolioRepositoryError::StaleSnapshot) })
            });
        let command = v2_command(
            &command_repository(),
            &assets,
            vec![v2_portfolio(id, Timestamp::now())],
            Vec::new(),
        )
        .await;
        let service = PortfolioService::new(Arc::new(repository), assets.clone());

        let response = service
            .sync_portfolios_v2(command)
            .await
            .expect("second plan should succeed");

        assert!(response.updated_portfolios.is_empty());
        assert_eq!(response.deleted_portfolios, vec![id]);
        assert_eq!(*log.lock().unwrap(), ["onboard"]);
    }

    #[tokio::test]
    async fn v2_stale_retry_and_pull_only_emit_sync_events() {
        // GIVEN an apply that fails once with a stale snapshot and a second
        // snapshot whose plan writes nothing,
        // WHEN the service synchronizes under a local metrics recorder,
        // THEN one stale_retry and one pull_only event, and load and apply
        // stage durations, are exported.
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let handle = recorder.handle();
        let _guard = metrics::set_default_local_recorder(&recorder);

        let id = Uuid::new_v4();
        let log = Arc::new(Mutex::new(Vec::new()));
        let assets = logging_assets(&log);
        let mut repository = MockPortfolioRepository::new();
        let mut loads = 0;
        repository
            .expect_load_sync_snapshot()
            .times(2)
            .returning(move |_| {
                loads += 1;
                let snapshot = if loads == 1 {
                    SyncSnapshot::default()
                } else {
                    SyncSnapshot {
                        portfolios: vec![stored_tombstone(id)],
                    }
                };
                Box::pin(async move { Ok(snapshot) })
            });
        repository
            .expect_apply_sync_plan()
            .times(1)
            .returning(|_, _| Box::pin(async { Err(PortfolioRepositoryError::StaleSnapshot) }));
        let command = v2_command(
            &command_repository(),
            &assets,
            vec![v2_portfolio(id, Timestamp::now())],
            Vec::new(),
        )
        .await;
        let service = PortfolioService::new(Arc::new(repository), assets.clone());

        service.sync_portfolios_v2(command).await.unwrap();

        let text = handle.render();
        assert!(
            text.contains("dcapal_sync_events_total{event=\"stale_retry\"} 1"),
            "{text}"
        );
        assert!(
            text.contains("dcapal_sync_events_total{event=\"pull_only\"} 1"),
            "{text}"
        );
        assert!(
            text.contains("dcapal_sync_stage_seconds_count{stage=\"load\"} 2"),
            "{text}"
        );
        assert!(
            text.contains("dcapal_sync_stage_seconds_count{stage=\"apply\"} 1"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn v2_pull_only_sync_answers_from_the_snapshot_without_applying() {
        // GIVEN a stored Portfolio the client does not mention, and a request
        // that submits and deletes nothing,
        // WHEN the service synchronizes,
        // THEN the Portfolio is returned from the snapshot and the repository
        // is never asked to apply a plan (no transaction, no locks).
        let id = Uuid::new_v4();
        let assets = unknown_free_assets();
        let mut repository = MockPortfolioRepository::new();
        repository
            .expect_load_sync_snapshot()
            .times(1)
            .returning(move |_| {
                let snapshot = SyncSnapshot {
                    portfolios: vec![stored_tombstone(id)],
                };
                Box::pin(async move { Ok(snapshot) })
            });
        repository.expect_apply_sync_plan().never();
        let command = v2_command(&command_repository(), &assets, Vec::new(), Vec::new()).await;
        let service = PortfolioService::new(Arc::new(repository), assets.clone());

        let response = service
            .sync_portfolios_v2(command)
            .await
            .expect("pull-only sync should succeed");

        assert!(response.updated_portfolios.is_empty());
        assert_eq!(response.deleted_portfolios, vec![id]);
    }

    #[tokio::test]
    async fn v2_persistent_stale_snapshot_returns_conflict() {
        // GIVEN an apply that is always rejected as stale,
        // WHEN the service synchronizes,
        // THEN every attempt reloads and re-plans, and after the last attempt
        // the service returns Conflict.
        let mut repository = MockPortfolioRepository::new();
        repository
            .expect_load_sync_snapshot()
            .times(3)
            .returning(|_| Box::pin(async { Ok(SyncSnapshot::default()) }));
        repository
            .expect_apply_sync_plan()
            .times(3)
            .returning(|_, _| Box::pin(async { Err(PortfolioRepositoryError::StaleSnapshot) }));
        let assets = unknown_free_assets();
        let command = v2_command(
            &command_repository(),
            &assets,
            vec![v2_portfolio(Uuid::new_v4(), Timestamp::now())],
            Vec::new(),
        )
        .await;
        let service = PortfolioService::new(Arc::new(repository), assets.clone());

        let error = service
            .sync_portfolios_v2(command)
            .await
            .expect_err("persistent staleness should conflict");

        assert!(matches!(
            error,
            PortfolioServiceError::Conflict(PortfolioRepositoryError::StaleSnapshot)
        ));
    }

    #[tokio::test]
    async fn v2_plan_applies_last_write_wins_and_tombstones() {
        // GIVEN stored Portfolios: one newer than the submitted copy, one live
        // that the request deletes, and a request that also deletes an unknown id,
        // WHEN the service synchronizes,
        // THEN the plan writes nothing, marks the stored id, creates a tombstone
        // for the unknown id, and the response returns the server copy and
        // acknowledges both deletions.
        let newer = Uuid::from_u128(1);
        let doomed = Uuid::from_u128(2);
        let unknown = Uuid::from_u128(3);
        let now = Timestamp::now();
        let mut repository = MockPortfolioRepository::new();
        repository
            .expect_load_sync_snapshot()
            .times(1)
            .returning(move |_| {
                let snapshot = SyncSnapshot {
                    portfolios: vec![
                        stored_portfolio(newer, now + jiff::Span::new().hours(24)),
                        stored_portfolio(doomed, now),
                    ],
                };
                Box::pin(async move { Ok(snapshot) })
            });
        repository
            .expect_apply_sync_plan()
            .times(1)
            .withf(move |_, plan: &SyncPlan| {
                plan.writes.is_empty()
                    && plan
                        .tombstones
                        .iter()
                        .map(|t| (t.id, t.kind))
                        .collect::<Vec<_>>()
                        == vec![
                            (doomed, TombstoneKind::Mark),
                            (unknown, TombstoneKind::Create),
                        ]
            })
            .returning(|_, _| Box::pin(async { Ok(()) }));
        let assets = unknown_free_assets();
        let command = v2_command(
            &command_repository(),
            &assets,
            vec![v2_portfolio(newer, now)],
            vec![doomed, unknown],
        )
        .await;
        let service = PortfolioService::new(Arc::new(repository), assets.clone());

        let response = service
            .sync_portfolios_v2(command)
            .await
            .expect("sync should succeed");

        assert_eq!(response.updated_portfolios.len(), 1);
        assert_eq!(response.updated_portfolios[0].id, newer);
        assert_eq!(response.updated_portfolios[0].name, "Stored");
        assert_eq!(response.deleted_portfolios, vec![doomed, unknown]);
    }

    #[derive(Debug, thiserror::Error)]
    #[error("test database error {code}")]
    struct TestDatabaseError {
        code: &'static str,
    }

    impl sqlx::error::DatabaseError for TestDatabaseError {
        fn message(&self) -> &str {
            "test database error"
        }

        fn code(&self) -> Option<Cow<'_, str>> {
            Some(Cow::Borrowed(self.code))
        }

        fn as_error(&self) -> &(dyn StdError + Send + Sync + 'static) {
            self
        }

        fn as_error_mut(&mut self) -> &mut (dyn StdError + Send + Sync + 'static) {
            self
        }

        fn into_error(self: Box<Self>) -> Box<dyn StdError + Send + Sync + 'static> {
            self
        }

        fn kind(&self) -> sqlx::error::ErrorKind {
            sqlx::error::ErrorKind::Other
        }
    }

    struct RetryRepository {
        failures_before_success: usize,
        error_code: &'static str,
        upsert_attempts: AtomicUsize,
        last_upserted_portfolio: Mutex<Option<PortfolioRequest>>,
        /// Optional shared event log; each v2 attempt appends `"load"` and `"apply"`.
        log: Option<Arc<Mutex<Vec<&'static str>>>>,
    }

    impl RetryRepository {
        fn new(failures_before_success: usize, error_code: &'static str) -> Self {
            Self {
                failures_before_success,
                error_code,
                upsert_attempts: AtomicUsize::new(0),
                last_upserted_portfolio: Mutex::new(None),
                log: None,
            }
        }

        fn with_log(mut self, log: Arc<Mutex<Vec<&'static str>>>) -> Self {
            self.log = Some(log);
            self
        }
    }

    #[async_trait]
    impl PortfolioRepository for RetryRepository {
        async fn find_owners(
            &self,
            _portfolio_ids: &[Uuid],
        ) -> crate::ports::outbound::repository::portfolio::Result<
            std::collections::HashMap<Uuid, Uuid>,
        > {
            Ok(std::collections::HashMap::new())
        }

        async fn get_user_portfolios_with_assets(
            &self,
            _user_id: Uuid,
        ) -> crate::ports::outbound::repository::portfolio::Result<
            Vec<(PortfolioRow, Vec<PortfolioAssetRow>)>,
        > {
            Ok(Vec::new())
        }

        async fn soft_delete(
            &self,
            _user_id: Uuid,
            _portfolio_id: Uuid,
        ) -> crate::ports::outbound::repository::portfolio::Result<()> {
            Ok(())
        }

        async fn upsert(
            &self,
            user_id: Uuid,
            portfolio: PortfolioRequest,
        ) -> crate::ports::outbound::repository::portfolio::Result<(
            PortfolioRow,
            Vec<PortfolioAssetRow>,
        )> {
            *self.last_upserted_portfolio.lock().unwrap() = Some(portfolio.clone());
            let attempt = self.upsert_attempts.fetch_add(1, Ordering::Relaxed) + 1;
            if attempt <= self.failures_before_success {
                return Err(PortfolioRepositoryError::Database(sqlx::Error::Database(
                    Box::new(TestDatabaseError {
                        code: self.error_code,
                    }),
                )));
            }

            let now = Timestamp::now();
            Ok((
                PortfolioRow {
                    id: portfolio.id,
                    user_id,
                    name: portfolio.name,
                    currency: portfolio.quote_ccy,
                    deleted: false,
                    last_updated_at: portfolio.last_updated_at,
                    fees: FeeFields {
                        max_fee_impact: None,
                        fee_type: None,
                        fee_amount: None,
                        fee_rate: None,
                        min_fee: None,
                        max_fee: None,
                    },
                    created_at: now,
                    updated_at: now,
                },
                Vec::new(),
            ))
        }

        async fn load_sync_snapshot(
            &self,
            _user_id: Uuid,
        ) -> crate::ports::outbound::repository::portfolio::Result<SyncSnapshot> {
            if let Some(log) = &self.log {
                log.lock().unwrap().push("load");
            }
            Ok(SyncSnapshot::default())
        }

        async fn load_portfolio(
            &self,
            _portfolio_id: Uuid,
        ) -> crate::ports::outbound::repository::portfolio::Result<
            Option<crate::app::domain::portfolio_sync::OwnedPortfolio>,
        > {
            Ok(None)
        }

        async fn apply_sync_plan(
            &self,
            _user_id: Uuid,
            _plan: &SyncPlan,
        ) -> crate::ports::outbound::repository::portfolio::Result<()> {
            if let Some(log) = &self.log {
                log.lock().unwrap().push("apply");
            }
            let attempt = self.upsert_attempts.fetch_add(1, Ordering::Relaxed) + 1;
            if attempt <= self.failures_before_success {
                return Err(PortfolioRepositoryError::Database(sqlx::Error::Database(
                    Box::new(TestDatabaseError {
                        code: self.error_code,
                    }),
                )));
            }
            Ok(())
        }
    }

    fn valid_request() -> SyncPortfoliosRequest {
        SyncPortfoliosRequest {
            portfolios: vec![PortfolioRequest {
                id: Uuid::new_v4(),
                name: "Portfolio".to_string(),
                quote_ccy: "EUR".to_string(),
                fees: None,
                assets: vec![PortfolioAssetRequest {
                    symbol: "VWCE".to_string(),
                    name: "Asset".to_string(),
                    aclass: "EQUITY".to_string(),
                    base_ccy: "EUR".to_string(),
                    provider: "YF".to_string(),
                    qty: Decimal::ONE,
                    target_weight: Decimal::ONE,
                    price: Decimal::ONE,
                    average_buy_price: Decimal::ONE,
                    fees: None,
                }],
                last_updated_at: Timestamp::now(),
            }],
            deleted_portfolios: Vec::new(),
        }
    }
}
