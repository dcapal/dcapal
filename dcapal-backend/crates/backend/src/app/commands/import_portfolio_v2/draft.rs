//! Mapping of the stored v1 transfer document to a v2 Portfolio aggregate.

use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
};

use jiff::Timestamp;
use rust_decimal::Decimal;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::{
    app::{
        commands::sync_portfolios_v2::{
            FieldPath, ValidationError, ValidationIssue, validation::MESSAGE_UNRESOLVED_ASSET,
        },
        domain::{
            asset::AssetRef,
            fiat::is_fiat,
            portfolio::{
                AllocationMode, AssetClass, FeeStructure, PortfolioAssetV2, PortfolioV2, Provider,
                TransactionFees,
            },
        },
    },
    ports::outbound::repository::postgres::types::{
        AssetClass as StoredAssetClass, Provider as StoredProvider,
    },
};

/// Message for an imported asset that is held but cannot be priced.
pub const MESSAGE_PRICE_REQUIRED: &str =
    "must be positive, or the asset must have a usable provider price";
const MESSAGE_REQUIRED: &str = "is required";
const MESSAGE_DECIMAL: &str = "must be a non-negative decimal number";
const MESSAGE_TEXT: &str = "must be a string";
const MESSAGE_OBJECT: &str = "must be an object";
const MESSAGE_FEE_TYPE: &str = "must be one of zeroFee, fixed, variable";

/// Name given to an imported Portfolio whose document carries none.
const DEFAULT_NAME: &str = "Imported portfolio";

/// The v2 aggregate being built from an imported document.
#[derive(Debug, Clone)]
pub(super) struct ImportDraft {
    pub(super) aggregate: PortfolioV2,
}

/// Returns the path of the asset at `index` of the aggregate being imported.
///
/// Issues are reported against the intermediate v2 aggregate, the same way
/// synchronization reports them, with unsupported assets already filtered out.
pub(super) fn asset_path(index: usize) -> FieldPath {
    portfolio_path().field("assets").index(index)
}

fn portfolio_path() -> FieldPath {
    FieldPath::root().field("portfolios").index(0)
}

/// Collects the issues found while reading the document.
struct DocumentReader {
    issues: Vec<ValidationIssue>,
}

impl DocumentReader {
    fn issue(&mut self, path: FieldPath, message: &'static str) {
        self.issues.push(ValidationIssue { path, message });
    }

    /// Reads a required decimal string.
    fn read_decimal(
        &mut self,
        object: &Map<String, Value>,
        key: &str,
        path: FieldPath,
    ) -> Option<Decimal> {
        match object.get(key) {
            None | Some(Value::Null) => {
                self.issue(path, MESSAGE_REQUIRED);
                None
            }
            Some(value) => self.parse_decimal(value, path),
        }
    }

    /// Reads a decimal string that may be absent.
    fn read_optional_decimal(
        &mut self,
        object: &Map<String, Value>,
        key: &str,
        path: FieldPath,
    ) -> Option<Decimal> {
        match object.get(key) {
            None | Some(Value::Null) => None,
            Some(value) => self.parse_decimal(value, path),
        }
    }

    fn parse_decimal(&mut self, value: &Value, path: FieldPath) -> Option<Decimal> {
        let parsed = value
            .as_str()
            .and_then(|text| Decimal::from_str(text.trim()).ok())
            .filter(|decimal| !decimal.is_sign_negative());
        if parsed.is_none() {
            self.issue(path, MESSAGE_DECIMAL);
        }
        parsed
    }

    /// Reads a required string.
    fn read_text<'a>(
        &mut self,
        object: &'a Map<String, Value>,
        key: &str,
        path: FieldPath,
    ) -> Option<&'a str> {
        match object.get(key) {
            None | Some(Value::Null) => {
                self.issue(path, MESSAGE_REQUIRED);
                None
            }
            Some(Value::String(text)) => Some(text),
            Some(_) => {
                self.issue(path, MESSAGE_TEXT);
                None
            }
        }
    }

    /// Reads the optional fee policy of a Portfolio or asset.
    fn read_fees(
        &mut self,
        object: &Map<String, Value>,
        path: FieldPath,
    ) -> Option<TransactionFees> {
        let path = path.field("fees");
        let value = match object.get("fees") {
            None | Some(Value::Null) => return None,
            Some(value) => value,
        };
        let Some(fees) = value.as_object() else {
            self.issue(path, MESSAGE_OBJECT);
            return None;
        };
        let max_fee_impact =
            self.read_optional_decimal(fees, "maxFeeImpact", path.clone().field("maxFeeImpact"));

        let structure_path = path.field("feeStructure");
        let Some(structure) = fees.get("feeStructure").and_then(Value::as_object) else {
            self.issue(structure_path, MESSAGE_OBJECT);
            return None;
        };
        let fee_structure = match structure.get("type").and_then(Value::as_str) {
            Some("zeroFee") => Some(FeeStructure::ZeroFee),
            Some("fixed") => self
                .read_decimal(
                    structure,
                    "feeAmount",
                    structure_path.clone().field("feeAmount"),
                )
                .map(|fee_amount| FeeStructure::Fixed { fee_amount }),
            Some("variable") => {
                let fee_rate = self.read_decimal(
                    structure,
                    "feeRate",
                    structure_path.clone().field("feeRate"),
                );
                let min_fee =
                    self.read_decimal(structure, "minFee", structure_path.clone().field("minFee"));
                let max_fee = self.read_optional_decimal(
                    structure,
                    "maxFee",
                    structure_path.clone().field("maxFee"),
                );
                fee_rate
                    .zip(min_fee)
                    .map(|(fee_rate, min_fee)| FeeStructure::Variable {
                        fee_rate,
                        min_fee: Some(min_fee),
                        max_fee,
                    })
            }
            _ => {
                self.issue(structure_path.field("type"), MESSAGE_FEE_TYPE);
                None
            }
        };
        fee_structure.map(|fee_structure| TransactionFees {
            max_fee_impact,
            fee_structure,
        })
    }
}

/// Builds the v2 aggregate for an imported v1 document.
///
/// The Portfolio is saved in Simple allocation mode, because the document only
/// carries absolute targets. Every issue found is reported, not only the first.
pub(super) fn from_payload(
    payload: &Value,
    id: Uuid,
    now: Timestamp,
) -> Result<ImportDraft, ValidationError> {
    let mut reader = DocumentReader { issues: Vec::new() };
    let Some(document) = payload.as_object() else {
        reader.issue(portfolio_path(), MESSAGE_OBJECT);
        return Err(ValidationError {
            issues: reader.issues,
        });
    };

    let name = match document.get("name") {
        None | Some(Value::Null) => DEFAULT_NAME.to_string(),
        Some(_) => reader
            .read_text(document, "name", portfolio_path().field("name"))
            .unwrap_or_default()
            .to_string(),
    };
    let quote_currency = reader
        .read_text(
            document,
            "quoteCcy",
            portfolio_path().field("quoteCurrency"),
        )
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    let fees = reader.read_fees(document, portfolio_path());

    let mut assets = Vec::new();
    match document.get("assets").and_then(Value::as_array) {
        Some(items) => {
            // Malformed assets keep their position so later issue paths stay
            // distinct; unsupported providers are filtered and take none.
            let mut malformed = 0;
            for item in items {
                let issues_before = reader.issues.len();
                match read_asset(&mut reader, item, assets.len() + malformed) {
                    Some(asset) => assets.push(asset),
                    None if reader.issues.len() > issues_before => malformed += 1,
                    None => {}
                }
            }
        }
        None => reader.issue(portfolio_path().field("assets"), MESSAGE_REQUIRED),
    }

    if !reader.issues.is_empty() {
        return Err(ValidationError {
            issues: reader.issues,
        });
    }
    Ok(ImportDraft {
        aggregate: PortfolioV2 {
            id,
            name,
            quote_currency,
            allocation_mode: AllocationMode::Simple,
            drift_band: None,
            fees,
            assets,
            strategic_allocation: None,
            last_updated_at: now,
        },
    })
}

/// Reads one imported asset that will sit at `index`, or `None` when its
/// provider is not supported (the asset is filtered) or it is malformed
/// (issues are recorded).
fn read_asset(reader: &mut DocumentReader, item: &Value, index: usize) -> Option<PortfolioAssetV2> {
    let path = asset_path(index);
    let Some(object) = item.as_object() else {
        reader.issue(path, MESSAGE_OBJECT);
        return None;
    };

    let provider = object
        .get("provider")
        .and_then(Value::as_str)
        .and_then(StoredProvider::from_legacy)
        .map(|provider| match provider {
            StoredProvider::Kraken => Provider::Kraken,
            StoredProvider::YF => Provider::YF,
        })?;
    let symbol = reader.read_text(object, "symbol", path.clone().field("asset"));
    let class = object
        .get("aclass")
        .and_then(Value::as_str)
        .map_or(StoredAssetClass::Other, StoredAssetClass::from_legacy);
    let class = match class {
        StoredAssetClass::Other => AssetClass::Other,
        StoredAssetClass::Equity => AssetClass::Equity,
        StoredAssetClass::Bond => AssetClass::Bond,
        StoredAssetClass::Cash => AssetClass::Cash,
        StoredAssetClass::Crypto => AssetClass::Crypto,
        StoredAssetClass::Commodity => AssetClass::Commodity,
    };
    // Fiat currencies are Yahoo assets: documents that still list them as
    // Kraken cash are mapped so no new Kraken cash assets appear.
    let provider = match (provider, symbol) {
        (Provider::Kraken, Some(symbol)) if class == AssetClass::Cash && is_fiat(symbol.trim()) => {
            Provider::YF
        }
        _ => provider,
    };

    let quantity = reader.read_decimal(object, "qty", path.clone().field("quantity"));
    let target_weight =
        reader.read_decimal(object, "targetWeight", path.clone().field("targetWeight"));
    let price = reader.read_decimal(object, "price", path.clone().field("manualPrice"));
    let fees = reader.read_fees(object, path);

    let (symbol, quantity, target_weight, price) = (symbol?, quantity?, target_weight?, price?);
    Some(PortfolioAssetV2 {
        asset: AssetRef::new(provider, symbol),
        // The document's class is the user's choice for this Portfolio.
        asset_class_override: Some(class),
        quantity,
        target_weight: Some(target_weight),
        // A zero price is no price; the provider price, if any, applies then.
        manual_price: (!price.is_zero()).then_some(price),
        average_buy_price: None,
        fees,
    })
}

impl ImportDraft {
    /// Returns the indexes of the assets named by the unresolved-asset issues
    /// of `error`, provided that every issue is one and every named asset is
    /// not held; otherwise `None`.
    pub(super) fn droppable_unheld_assets(
        &self,
        error: &ValidationError,
    ) -> Option<HashSet<usize>> {
        // Each asset's `asset` field path, built once for all issues.
        let index_of_path = (0..self.aggregate.assets.len())
            .map(|index| (asset_path(index).field("asset"), index))
            .collect::<HashMap<_, _>>();
        let mut indexes = HashSet::new();
        for issue in &error.issues {
            let index = *index_of_path.get(&issue.path)?;
            if issue.message != MESSAGE_UNRESOLVED_ASSET
                || !self.aggregate.assets[index].quantity.is_zero()
            {
                return None;
            }
            indexes.insert(index);
        }
        (!indexes.is_empty()).then_some(indexes)
    }

    /// Drops the assets at `indexes`.
    pub(super) fn remove_assets(&mut self, indexes: &HashSet<usize>) {
        let mut position = 0;
        self.aggregate.assets.retain(|_| {
            let keep = !indexes.contains(&position);
            position += 1;
            keep
        });
    }
}
