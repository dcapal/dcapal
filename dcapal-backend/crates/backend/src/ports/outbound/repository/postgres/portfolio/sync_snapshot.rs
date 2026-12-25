//! Loading of the complete v2 synchronization snapshot of one user.
//!
//! This module only maps stored rows to the domain snapshot, strictly. Enum
//! codes are decoded by SQLx and fail the load as database errors; values that
//! cannot belong to a valid aggregate are reported as corrupt data.

use std::collections::HashSet;

use itertools::Itertools;
use jiff_sqlx::Timestamp as SqlTimestamp;
use rust_decimal::Decimal;
use sqlx::{AssertSqlSafe, query_as, query_scalar};
use uuid::Uuid;

use crate::app::domain::{
    asset::AssetRef,
    portfolio::{
        FeeType as AppFeeType, PortfolioAssetV2, StrategicAssetClassTargetV2, TransactionFees,
        is_percentage,
    },
    portfolio_sync::{
        OwnedPortfolio, PortfolioContent, PortfolioVersion, StoredAsset, StoredPortfolio,
        SyncSnapshot,
    },
};
use crate::ports::outbound::repository::portfolio::PortfolioRepositoryError;
use crate::ports::outbound::repository::portfolio::Result;
use crate::ports::outbound::repository::postgres::types::{
    AllocationMode as DbAllocationMode, AssetClass as DbAssetClass, FeeFields,
    FeeType as DbFeeType, Provider as DbProvider,
};

use super::SqlxPortfolioRepository;

/// A row from the complete v2 synchronization snapshot: one Portfolio joined
/// with one of its assets, or alone when it has none.
#[derive(Debug, sqlx::FromRow)]
struct SnapshotRow {
    portfolio_id: Uuid,
    portfolio_name: String,
    portfolio_currency: String,
    portfolio_deleted: bool,
    portfolio_last_updated_at: SqlTimestamp,
    portfolio_updated_at: SqlTimestamp,
    portfolio_allocation_mode: DbAllocationMode,
    portfolio_drift_band: Option<Decimal>,
    portfolio_strategic_allocation_present: bool,
    portfolio_max_fee_impact: Option<Decimal>,
    portfolio_fee_type: Option<DbFeeType>,
    portfolio_fee_amount: Option<Decimal>,
    portfolio_fee_rate: Option<Decimal>,
    portfolio_min_fee: Option<Decimal>,
    portfolio_max_fee: Option<Decimal>,
    asset_id: Option<Uuid>,
    asset_symbol: Option<String>,
    asset_class_override: Option<DbAssetClass>,
    asset_provider: Option<DbProvider>,
    asset_quantity: Option<Decimal>,
    asset_target_weight: Option<Decimal>,
    asset_manual_price: Option<Decimal>,
    asset_max_fee_impact: Option<Decimal>,
    asset_fee_type: Option<DbFeeType>,
    asset_fee_amount: Option<Decimal>,
    asset_fee_rate: Option<Decimal>,
    asset_min_fee: Option<Decimal>,
    asset_max_fee: Option<Decimal>,
    asset_average_buy_price: Option<Decimal>,
}

/// A stored Strategic Asset Class target of one Portfolio.
#[derive(Debug, sqlx::FromRow)]
struct ClassTargetRow {
    portfolio_id: Uuid,
    asset_class: DbAssetClass,
    target_weight: Decimal,
}

fn corrupt_data(message: impl Into<String>) -> PortfolioRepositoryError {
    PortfolioRepositoryError::CorruptData(message.into())
}

/// Decodes the fee columns of a Portfolio or Portfolio Asset, rejecting
/// combinations no valid fee policy can produce.
///
/// Unlike the lenient [`FeeFields::into_fees`] the v1 API uses, this checks
/// ranges and that no column unused by the fee type is set.
fn decode_fees(fields: FeeFields) -> Result<Option<TransactionFees>> {
    let FeeFields {
        max_fee_impact,
        fee_type,
        fee_amount,
        fee_rate,
        min_fee,
        max_fee,
    } = fields.clone();
    let Some(fee_type) = fee_type else {
        let orphan_fields = [max_fee_impact, fee_amount, fee_rate, min_fee, max_fee];
        return if orphan_fields.iter().any(Option::is_some) {
            Err(corrupt_data("fee fields without a fee type"))
        } else {
            Ok(None)
        };
    };
    if max_fee_impact.is_some_and(|value| !is_percentage(value)) {
        return Err(corrupt_data("maxFeeImpact out of range"));
    }
    let has_variable_fields = fee_rate.is_some() || min_fee.is_some() || max_fee.is_some();
    match AppFeeType::from(fee_type) {
        AppFeeType::ZeroFee if fee_amount.is_some() || has_variable_fields => {
            return Err(corrupt_data("ZeroFee with fee amounts"));
        }
        AppFeeType::ZeroFee => {}
        AppFeeType::Fixed if has_variable_fields => {
            return Err(corrupt_data("Fixed fee with variable fields"));
        }
        AppFeeType::Fixed => {
            if !fee_amount.is_some_and(|amount| amount >= Decimal::ZERO) {
                return Err(corrupt_data("Fixed fee needs a non-negative feeAmount"));
            }
        }
        AppFeeType::Variable if fee_amount.is_some() => {
            return Err(corrupt_data("Variable fee with a fixed amount"));
        }
        AppFeeType::Variable => {
            if !fee_rate.is_some_and(is_percentage) {
                return Err(corrupt_data("Variable fee needs a feeRate within 0..100"));
            }
            let bounds_ok = [min_fee, max_fee]
                .into_iter()
                .flatten()
                .all(|bound| bound >= Decimal::ZERO)
                && min_fee.zip(max_fee).is_none_or(|(min, max)| max >= min);
            if !bounds_ok {
                return Err(corrupt_data("Variable fee has invalid bounds"));
            }
        }
    }
    fields
        .into_fees()
        .map_err(|error| corrupt_data(error.to_string()))
}

/// Decodes the stored Strategic Asset Class targets of one Portfolio, ignoring
/// repeated classes.
fn decode_class_targets(rows: Vec<ClassTargetRow>) -> Result<Vec<StrategicAssetClassTargetV2>> {
    let mut seen = HashSet::new();
    let mut targets = Vec::new();
    for row in rows.into_iter().filter(|row| seen.insert(row.asset_class)) {
        if !is_percentage(row.target_weight) {
            return Err(corrupt_data("Strategic target weight out of range"));
        }
        targets.push(StrategicAssetClassTargetV2 {
            asset_class: row.asset_class.into(),
            target_weight: row.target_weight,
        });
    }
    Ok(targets)
}

fn has_partial_asset_data(row: &SnapshotRow) -> bool {
    row.asset_symbol.is_some()
        || row.asset_class_override.is_some()
        || row.asset_provider.is_some()
        || row.asset_quantity.is_some()
        || row.asset_target_weight.is_some()
        || row.asset_manual_price.is_some()
        || row.asset_max_fee_impact.is_some()
        || row.asset_fee_type.is_some()
        || row.asset_fee_amount.is_some()
        || row.asset_fee_rate.is_some()
        || row.asset_min_fee.is_some()
        || row.asset_max_fee.is_some()
        || row.asset_average_buy_price.is_some()
}

/// Decodes the asset part of a snapshot row, or `None` when the Portfolio has
/// no asset in this row.
fn decode_asset(row: &mut SnapshotRow) -> Result<Option<StoredAsset>> {
    if row.asset_id.is_none() {
        return if has_partial_asset_data(row) {
            Err(corrupt_data("asset fields without an asset id"))
        } else {
            Ok(None)
        };
    }
    let symbol = row
        .asset_symbol
        .take()
        .ok_or_else(|| corrupt_data("asset without a symbol"))?;
    let provider = row
        .asset_provider
        .ok_or_else(|| corrupt_data("asset without a provider"))?;
    let quantity = row
        .asset_quantity
        .ok_or_else(|| corrupt_data("asset without a quantity"))?;
    let fees = decode_fees(FeeFields {
        max_fee_impact: row.asset_max_fee_impact,
        fee_type: row.asset_fee_type,
        fee_amount: row.asset_fee_amount,
        fee_rate: row.asset_fee_rate,
        min_fee: row.asset_min_fee,
        max_fee: row.asset_max_fee,
    })?;
    Ok(Some(StoredAsset {
        asset: PortfolioAssetV2 {
            asset: AssetRef::new(provider.into(), &symbol),
            asset_class_override: row.asset_class_override.map(Into::into),
            quantity,
            target_weight: None,
            manual_price: row.asset_manual_price,
            average_buy_price: row.asset_average_buy_price,
            fees,
        },
        weight: row.asset_target_weight.unwrap_or_default(),
    }))
}

/// Builds the stored Portfolio from its first row, with the assets and class
/// targets decoded so far.
fn finish_portfolio(
    head: SnapshotRow,
    assets: Vec<StoredAsset>,
    class_target_rows: Vec<ClassTargetRow>,
) -> Result<StoredPortfolio> {
    let version = PortfolioVersion {
        deleted: head.portfolio_deleted,
        last_updated_at: head.portfolio_last_updated_at.to_jiff(),
        updated_at: head.portfolio_updated_at.to_jiff(),
    };
    if head.portfolio_deleted {
        return Ok(StoredPortfolio {
            id: head.portfolio_id,
            version,
            content: None,
        });
    }
    Ok(StoredPortfolio {
        id: head.portfolio_id,
        version,
        content: Some(PortfolioContent {
            name: head.portfolio_name,
            quote_currency: head.portfolio_currency,
            allocation_mode: head.portfolio_allocation_mode.into(),
            drift_band: head.portfolio_drift_band,
            fees: decode_fees(FeeFields {
                max_fee_impact: head.portfolio_max_fee_impact,
                fee_type: head.portfolio_fee_type,
                fee_amount: head.portfolio_fee_amount,
                fee_rate: head.portfolio_fee_rate,
                min_fee: head.portfolio_min_fee,
                max_fee: head.portfolio_max_fee,
            })?,
            strategic_allocation_present: head.portfolio_strategic_allocation_present,
            assets,
            class_targets: decode_class_targets(class_target_rows)?,
        }),
    })
}

/// Groups the joined rows by Portfolio and decodes each one.
fn decode_snapshot(
    rows: Vec<SnapshotRow>,
    class_target_rows: Vec<ClassTargetRow>,
) -> Result<SyncSnapshot> {
    let mut class_targets_by_portfolio = class_target_rows
        .into_iter()
        .into_group_map_by(|row| row.portfolio_id);

    let mut portfolios = Vec::new();
    // The Portfolio being accumulated: its first row, its assets and their ids.
    let mut current: Option<(SnapshotRow, Vec<StoredAsset>)> = None;
    let mut asset_ids = HashSet::new();
    let mut complete = |current: Option<(SnapshotRow, Vec<StoredAsset>)>,
                        portfolios: &mut Vec<StoredPortfolio>|
     -> Result<()> {
        if let Some((head, assets)) = current {
            let class_targets = class_targets_by_portfolio
                .remove(&head.portfolio_id)
                .unwrap_or_default();
            portfolios.push(finish_portfolio(head, assets, class_targets)?);
        }
        Ok(())
    };

    for mut row in rows {
        if current.as_ref().map(|(head, _)| head.portfolio_id) != Some(row.portfolio_id) {
            complete(current.take(), &mut portfolios)?;
            asset_ids.clear();
        }
        let asset_id = row.asset_id;
        let asset = decode_asset(&mut row)?;
        if let Some(asset_id) = asset_id
            && !asset_ids.insert(asset_id)
        {
            return Err(corrupt_data("duplicate Portfolio Asset row"));
        }
        let (_, assets) = current.get_or_insert_with(|| (row, Vec::new()));
        assets.extend(asset);
    }
    complete(current.take(), &mut portfolios)?;
    Ok(SyncSnapshot { portfolios })
}

/// The columns and joins of the snapshot rows; callers add the `WHERE` and `ORDER BY`.
const SNAPSHOT_ROWS_SQL: &str = "SELECT p.id AS portfolio_id,
                    p.name AS portfolio_name, p.currency AS portfolio_currency,
                    p.deleted AS portfolio_deleted,
                    p.last_updated_at AS portfolio_last_updated_at,
                    p.updated_at AS portfolio_updated_at,
                    p.allocation_mode AS portfolio_allocation_mode,
                    p.drift_band AS portfolio_drift_band,
                    p.strategic_allocation_present AS portfolio_strategic_allocation_present,
                    p.max_fee_impact AS portfolio_max_fee_impact,
                    p.fee_type AS portfolio_fee_type, p.fee_amount AS portfolio_fee_amount,
                    p.fee_rate AS portfolio_fee_rate, p.min_fee AS portfolio_min_fee,
                    p.max_fee AS portfolio_max_fee,
                    pa.id AS asset_id, ad.symbol AS asset_symbol,
                    pa.asset_class_override AS asset_class_override,
                    ad.provider AS asset_provider,
                    pa.quantity AS asset_quantity, paa.weight AS asset_target_weight,
                    pa.manual_price AS asset_manual_price,
                    pa.max_fee_impact AS asset_max_fee_impact, pa.fee_type AS asset_fee_type,
                    pa.fee_amount AS asset_fee_amount, pa.fee_rate AS asset_fee_rate,
                    pa.min_fee AS asset_min_fee, pa.max_fee AS asset_max_fee,
                    pa.average_buy_price AS asset_average_buy_price
             FROM portfolios AS p
             LEFT JOIN portfolio_asset AS pa ON pa.portfolio_id = p.id AND NOT p.deleted
             LEFT JOIN assets_data AS ad ON ad.id = pa.assets_data_id
             LEFT JOIN portfolio_asset_allocation AS paa
               ON paa.portfolio_id = pa.portfolio_id
              AND paa.portfolio_asset_id = pa.id";

/// The class-target columns and joins; callers add the `WHERE` and `ORDER BY`.
const CLASS_TARGET_ROWS_SQL: &str = "SELECT t.portfolio_id, t.asset_class, t.target_weight
     FROM strategic_asset_class_targets AS t
     JOIN portfolios AS p ON p.id = t.portfolio_id";

impl SqlxPortfolioRepository {
    /// Loads and decodes the complete v2 aggregate snapshot for one user in a
    /// single repeatable-read, read-only transaction, so that the Portfolio
    /// rows and their class targets come from the same state.
    pub(super) async fn load_snapshot(&self, user_id: Uuid) -> Result<SyncSnapshot> {
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await?;
        let rows = query_as::<_, SnapshotRow>(AssertSqlSafe(format!(
            "{SNAPSHOT_ROWS_SQL}
             WHERE p.user_id = $1
             ORDER BY p.id, pa.id"
        )))
        .bind(user_id)
        .fetch_all(&mut *tx)
        .await?;
        // Class targets are loaded apart so they do not multiply the asset rows;
        // soft-deleted Portfolios are tombstones and need neither assets nor targets.
        let class_target_rows = query_as::<_, ClassTargetRow>(AssertSqlSafe(format!(
            "{CLASS_TARGET_ROWS_SQL}
             WHERE p.user_id = $1 AND NOT p.deleted
             ORDER BY t.portfolio_id, t.asset_class"
        )))
        .bind(user_id)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        decode_snapshot(rows, class_target_rows)
    }

    /// Loads and decodes the one Portfolio `portfolio_id` (a tombstone included) with its
    /// owner, in a single repeatable-read, read-only transaction, or `None` when no such
    /// Portfolio exists. No other Portfolio of the owner is read.
    pub(super) async fn load_owned_portfolio(
        &self,
        portfolio_id: Uuid,
    ) -> Result<Option<OwnedPortfolio>> {
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await?;
        let owner = query_scalar::<_, Uuid>("SELECT user_id FROM portfolios WHERE id = $1")
            .bind(portfolio_id)
            .fetch_optional(&mut *tx)
            .await?;
        let Some(owner) = owner else {
            return Ok(None);
        };
        let rows = query_as::<_, SnapshotRow>(AssertSqlSafe(format!(
            "{SNAPSHOT_ROWS_SQL}
             WHERE p.id = $1
             ORDER BY pa.id"
        )))
        .bind(portfolio_id)
        .fetch_all(&mut *tx)
        .await?;
        let class_target_rows = query_as::<_, ClassTargetRow>(AssertSqlSafe(format!(
            "{CLASS_TARGET_ROWS_SQL}
             WHERE p.id = $1 AND NOT p.deleted
             ORDER BY t.asset_class"
        )))
        .bind(portfolio_id)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let portfolio = decode_snapshot(rows, class_target_rows)?
            .portfolios
            .into_iter()
            .next();
        Ok(portfolio.map(|portfolio| OwnedPortfolio { owner, portfolio }))
    }
}
