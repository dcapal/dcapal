//! The command that turns an Imported portfolio into a new saved v2 Portfolio.
//!
//! The imported payload is the normalized v1 transfer document stored by
//! `POST /import/portfolio`. The command maps it to a complete v2 aggregate
//! with a fresh identity and hands it to the regular v2 synchronization
//! command, so validation, asset resolution and ownership checks are shared
//! with synchronization.

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::sync_portfolios_v2::{
    SyncPortfoliosV2Command, SyncPortfoliosV2CommandError, ValidationError, ValidationIssue,
};
use crate::{
    app::{
        domain::{
            asset::AssetRef,
            fiat::is_fiat,
            listed::FirstListedQuote,
            market_quote::{PriceFailure, QuoteStatus},
            portfolio::{PortfolioV2, Provider, SyncPortfoliosV2Request},
        },
        services::{asset::AssetService, market_data::MarketDataService},
    },
    error::DcaError,
    ports::outbound::repository::{ImportedRepository, portfolio::PortfolioRepository},
};

mod draft;

pub use draft::MESSAGE_PRICE_REQUIRED;

/// The read-only ports an import consults while it is validated.
#[derive(Clone, Copy)]
pub struct ImportDependencies<'a> {
    /// Store of the temporary Imported portfolios.
    pub imported: &'a ImportedRepository,
    /// Store of saved Portfolios, used for ownership checks.
    pub portfolios: &'a dyn PortfolioRepository,
    /// Resolver of the shared metadata of referenced assets.
    pub assets: &'a AssetService,
    /// Source of the stored provider prices that replace imported prices.
    pub market_data: &'a MarketDataService,
}

/// A validated request to save an Imported portfolio as a new v2 Portfolio.
///
/// It owns the aggregate to store (with its new identity) and the asset
/// metadata resolved for it; building it performs reads only.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportPortfolioV2Command {
    portfolio_id: Uuid,
    sync: SyncPortfoliosV2Command,
}

impl ImportPortfolioV2Command {
    /// Reads the Imported portfolio `import_id` and builds the aggregate to save as
    /// `portfolio_id`, stamped with `now`.
    ///
    /// - A missing, expired or malformed `import_id` is [`ImportPortfolioV2CommandError::NotFound`].
    /// - Assets of unsupported providers are dropped. Duplicate assets, malformed
    ///   fields, invalid fees or targets and unknown assets reject the whole import.
    /// - A zero-quantity asset that no provider knows is dropped instead of rejecting.
    /// - More than 50 assets (held or not) reject the import.
    /// - Every asset, held or not, is priced from storage (no provider is asked): a
    ///   usable stored price wins and the imported price is dropped; a positive imported
    ///   price is kept when there is none. A held asset with no price from either side
    ///   rejects the import (502 when the stored refresh failed with a provider error).
    pub async fn try_new(
        user_id: Uuid,
        import_id: &str,
        portfolio_id: Uuid,
        now: Timestamp,
        deps: ImportDependencies<'_>,
    ) -> Result<Self, ImportPortfolioV2CommandError> {
        let ImportDependencies {
            imported,
            portfolios,
            assets,
            market_data,
        } = deps;
        let payload = imported
            .find_portfolio(import_id)
            .await
            .map_err(ImportPortfolioV2CommandError::Storage)?
            .ok_or(ImportPortfolioV2CommandError::NotFound)?;
        let mut portfolio = draft::from_payload(&payload, portfolio_id, now)
            .map_err(ImportPortfolioV2CommandError::Validation)?;

        // The cap bounds the provider and directory fan-out of one request, so it is
        // checked before any asset is resolved or priced.
        if let Some(error) = asset_cap_violation(&portfolio.aggregate) {
            return Err(ImportPortfolioV2CommandError::Validation(error));
        }

        let request = |portfolio: &draft::ImportDraft| SyncPortfoliosV2Request {
            schema_version: super::sync_portfolios_v2::validation::SCHEMA_VERSION,
            portfolios: vec![portfolio.aggregate.clone()],
            deleted_portfolios: Vec::new(),
        };

        let sync = match SyncPortfoliosV2Command::try_new(
            user_id,
            request(&portfolio),
            portfolios,
            assets,
        )
        .await
        {
            Ok(sync) => sync,
            Err(SyncPortfoliosV2CommandError::Validation(error)) => {
                // The only unknown assets that may be dropped are the ones
                // that are not held; any other issue rejects the import.
                let Some(droppable) = portfolio.droppable_unheld_assets(&error) else {
                    return Err(SyncPortfoliosV2CommandError::Validation(error).into());
                };
                portfolio.remove_assets(&droppable);
                SyncPortfoliosV2Command::try_new(user_id, request(&portfolio), portfolios, assets)
                    .await?
            }
            Err(error) => return Err(error.into()),
        };

        // The imported price only stands in for a provider price that is missing, so
        // it is dropped from every asset the provider can price. The validated command
        // is edited in place: its assets are already resolved.
        let priced_by_provider = select_provider_priced_assets(
            &portfolio.aggregate,
            market_data,
            sync.first_listed_quotes(),
        )
        .await?;
        let sync = sync.drop_manual_prices(portfolio_id, &priced_by_provider);
        Ok(Self { portfolio_id, sync })
    }

    /// Returns the identity the imported Portfolio is saved under.
    pub const fn portfolio_id(&self) -> Uuid {
        self.portfolio_id
    }

    /// Consumes the command and returns the synchronization that saves it.
    pub fn into_sync(self) -> SyncPortfoliosV2Command {
        self.sync
    }
}

/// The most assets an imported Portfolio may hold. Larger imports are rejected, so one
/// request cannot fan out into unbounded asset resolution and provider lookups.
const MAX_IMPORTED_ASSETS: usize = 50;

const MESSAGE_TOO_MANY_ASSETS: &str = "is beyond the 50 assets an imported portfolio can hold";

/// Rejects an imported `portfolio` with more than [`MAX_IMPORTED_ASSETS`] assets (held or
/// not), reporting the first asset beyond the cap.
fn asset_cap_violation(portfolio: &PortfolioV2) -> Option<ValidationError> {
    (portfolio.assets.len() > MAX_IMPORTED_ASSETS).then(|| ValidationError {
        issues: vec![ValidationIssue {
            path: draft::asset_path(MAX_IMPORTED_ASSETS),
            message: MESSAGE_TOO_MANY_ASSETS,
        }],
    })
}

/// Reads the stored provider price of every asset of the imported `portfolio`, held or
/// not, and returns the assets whose imported manual price must be dropped.
///
/// Nothing is requested from a provider: prices come from storage, kept fresh by the
/// price worker. An asset this very request resolved is not stored yet (it is onboarded
/// when the Portfolio is saved), so the first price its lookup carried stands in for it.
///
/// - An asset with a usable stored (or just resolved) provider price loses its imported
///   manual price, provided that price converts into the Portfolio currency (an FX rate
///   exists); otherwise the imported price stays, as v1 would show 0 without any.
/// - An asset without one keeps a positive imported price.
/// - A catalog fiat cash asset always loses its imported manual price and never needs
///   one: clients value it through the FX rate, whatever class the document labelled it
///   with.
/// - A held asset with neither is rejected; an unheld one is allowed to stay unpriced.
/// - When the stored refresh failed with a provider error (not "no price"), a held asset
///   with no imported price to fall back on makes the import fail as
///   provider-unavailable instead.
async fn select_provider_priced_assets(
    portfolio: &PortfolioV2,
    market_data: &MarketDataService,
    first_listed_quotes: &[FirstListedQuote],
) -> Result<HashSet<AssetRef>, ImportPortfolioV2CommandError> {
    if portfolio.assets.is_empty() {
        return Ok(HashSet::new());
    }
    let references = portfolio
        .assets
        .iter()
        .map(|asset| asset.asset.clone())
        .collect::<Vec<AssetRef>>();
    // Stored prices only: an asset this request resolved is priced by its first price,
    // never by a request to the provider.
    let quotes = market_data
        .stored_prices(&references)
        .await
        .map_err(ImportPortfolioV2CommandError::MarketData)?;

    // The usable first prices read from this request's resolution, with their currency.
    let now = Timestamp::now();
    let first_priced = first_listed_quotes
        .iter()
        .filter_map(|first| {
            let quote = first.quote.normalized(now).ok()?;
            Some((&first.asset, quote.currency))
        })
        .collect::<HashMap<_, _>>();
    // Whether a price in a currency converts into the Portfolio currency, per currency.
    let mut convertible: HashMap<String, bool> = HashMap::new();

    let mut issues = Vec::new();
    let mut priced_by_provider = HashSet::new();
    for (index, (asset, quote)) in portfolio.assets.iter().zip(quotes).enumerate() {
        let held = asset.quantity > Decimal::ZERO;
        // A zero imported price was already read as no price.
        let has_imported_price = asset.manual_price.is_some();
        let provider_currency = match first_priced.get(&asset.asset) {
            Some(currency) => Some(currency.clone()),
            None => (quote.status == QuoteStatus::Usable && quote.price.is_some_and(|p| p > 0.0))
                .then(|| quote.currency.clone().unwrap_or_default()),
        };
        if is_catalog_fiat_cash(&asset.asset) {
            // Cash is valued at the current FX rate, never at the rate of the export:
            // it loses any imported price and never needs one.
            priced_by_provider.insert(asset.asset.clone());
        } else if let Some(currency) = provider_currency
            && (!has_imported_price
                || provider_price_converts(
                    market_data,
                    &mut convertible,
                    &currency,
                    &portfolio.quote_currency,
                )
                .await?)
        {
            // The imported price is dropped only when the provider price can be shown in
            // the Portfolio currency: without an FX rate it would read as no price at all.
            priced_by_provider.insert(asset.asset.clone());
        } else if !held || has_imported_price {
            // Nothing needs a price, or the imported one stands in.
        } else if quote.status == QuoteStatus::ProviderError {
            // The provider could not answer, so the asset may well be priceable.
            return Err(ImportPortfolioV2CommandError::PriceProviderUnavailable(
                quote
                    .failure
                    .unwrap_or_else(|| PriceFailure::provider_error("price provider failed")),
            ));
        } else {
            issues.push(ValidationIssue {
                path: draft::asset_path(index).field("manualPrice"),
                message: MESSAGE_PRICE_REQUIRED,
            });
        }
    }
    if issues.is_empty() {
        Ok(priced_by_provider)
    } else {
        Err(ImportPortfolioV2CommandError::Validation(ValidationError {
            issues,
        }))
    }
}

/// Tells whether a price quoted in `currency` can be converted into `portfolio_currency`
/// from the stored FX rates; answers are kept in `known` per quote currency.
async fn provider_price_converts(
    market_data: &MarketDataService,
    known: &mut HashMap<String, bool>,
    currency: &str,
    portfolio_currency: &str,
) -> Result<bool, ImportPortfolioV2CommandError> {
    if let Some(converts) = known.get(currency) {
        return Ok(*converts);
    }
    let fx = market_data
        .fx_rate(currency, portfolio_currency)
        .await
        .map_err(ImportPortfolioV2CommandError::MarketData)?;
    let converts = fx.rate.is_some_and(|rate| rate > 0.0);
    known.insert(currency.to_string(), converts);
    Ok(converts)
}

/// Tells whether `asset` is a catalog fiat currency held as cash: a Yahoo asset whose
/// symbol is a catalog currency. Decided from the reference, not from the document's
/// asset class, which is only the user's label.
fn is_catalog_fiat_cash(asset: &AssetRef) -> bool {
    asset.provider() == Provider::YF && is_fiat(asset.symbol())
}

/// Failure while building an [`ImportPortfolioV2Command`].
#[derive(Debug, thiserror::Error)]
pub enum ImportPortfolioV2CommandError {
    /// The Imported portfolio does not exist or has expired.
    #[error("the imported portfolio does not exist or has expired")]
    NotFound,
    /// The imported document cannot become a valid Portfolio.
    #[error("{0}")]
    Validation(#[from] ValidationError),
    /// The aggregate built from the import failed v2 synchronization checks.
    #[error("the imported Portfolio cannot be synchronized")]
    Sync(#[from] SyncPortfoliosV2CommandError),
    /// The imported-portfolio store could not be read.
    #[error("the imported portfolio could not be read")]
    Storage(#[source] DcaError),
    /// Stored market data could not be read to price the holdings.
    #[error("market data could not be read")]
    MarketData(#[source] DcaError),
    /// A price provider could not answer, so a held asset's price is undecided.
    #[error("a price provider is unavailable")]
    PriceProviderUnavailable(#[source] PriceFailure),
}

#[cfg(test)]
mod tests;
