//! Typed wire contract of the advanced allocation optimizer: [`AdvancedInput`]
//! in, [`AdvancedResult`] out, with structured errors instead of strings.

mod input;
mod output;
mod validate;

pub use input::*;
pub use output::*;
pub use validate::WEIGHT_SUM_TOLERANCE;

use rust_decimal::{Decimal, prelude::ToPrimitive};

use crate::{
    PERCENTAGE_DECIMALS,
    optimize::{
        ReasonCode,
        advanced::{Asset, Problem, Solution},
    },
};

/// Validate `input`, solve it and build the recommendation.
///
/// Never fails: invalid input yields a result with status `invalidInput`, the
/// blocking `errors`, and no rows. The result does not depend on the order of
/// `input.assets`.
pub fn solve_advanced(input: &AdvancedInput) -> AdvancedResult {
    let validated = match validate::validate(input) {
        Ok(v) => v,
        Err(errors) => {
            return AdvancedResult {
                version: CONTRACT_VERSION,
                status: ResultStatus::InvalidInput,
                currency: input.currency.clone(),
                errors,
                no_op_reason: None,
                assets: Vec::new(),
                totals: AllocationTotals::default(),
            };
        }
    };

    let options = validated.options;
    let (budget, current_total) = (options.budget, options.current_pfolio_amount);
    let is_buy_only = options.is_buy_only;
    let solution = Problem::new(options).solve();

    let assets = solution
        .assets
        .values()
        .map(|a| build_asset_result(a, validated.target_percent[&a.id], is_buy_only))
        .collect::<Vec<_>>();

    let status = if assets.iter().any(|a| a.status == AssetStatus::Blocked) {
        ResultStatus::Partial
    } else if assets.iter().all(|a| a.action == AssetAction::Hold) {
        ResultStatus::NoOp
    } else {
        ResultStatus::Solved
    };

    let totals = build_totals(&solution, budget, current_total);
    let no_op_reason = (status == ResultStatus::NoOp).then_some(if is_on_target(&assets) {
        NoOpReason::OnTarget
    } else {
        NoOpReason::BudgetTooSmall
    });

    AdvancedResult {
        version: CONTRACT_VERSION,
        status,
        currency: input.currency.clone(),
        errors: Vec::new(),
        no_op_reason,
        totals,
        assets,
    }
}

/// Largest gap, in percentage points, between a proposed and a target weight
/// that still counts as being on target.
const ON_TARGET_TOLERANCE: f64 = 0.01;

/// Whether every row ends within [`ON_TARGET_TOLERANCE`] of its target weight.
/// A recommendation without trades that is off target is held back by the
/// budget or the settings, not by an already balanced portfolio.
fn is_on_target(assets: &[AssetResult]) -> bool {
    assets
        .iter()
        .all(|a| (a.proposed_weight - a.target_weight).abs() <= ON_TARGET_TOLERANCE)
}

/// Portfolio-level totals of the solved allocation.
fn build_totals(solution: &Solution, budget: Decimal, current_total: Decimal) -> AllocationTotals {
    let allocated: Decimal = solution
        .assets
        .values()
        .map(|a| a.get_allocated_amount().max(Decimal::ZERO))
        .sum();
    let fees: Decimal = solution.assets.values().map(|a| a.fee).sum();

    AllocationTotals {
        projected_value: decimal_to_f64(current_total + budget),
        allocated_budget: decimal_to_f64(allocated),
        unallocated_cash: decimal_to_f64(solution.budget_left),
        total_fees: decimal_to_f64(fees),
        sale_proceeds: decimal_to_f64(solution.sale_proceeds),
    }
}

/// Recommendation for one asset: its trade, resulting weights, action and status.
fn build_asset_result(a: &Asset, target_percent: Decimal, is_buy_only: bool) -> AssetResult {
    let trade_value = a.amount - a.current_amount;
    let trade_quantity = a.shares - a.current_shares;
    let mut reason_codes = a.reasons.clone();

    // `SellUnitTooLarge` is informational: the asset is left slightly overbalanced
    // (a hold), as `AboveTarget` does for buy-only. Other reasons are real blockers.
    let blocked = reason_codes
        .iter()
        .any(|r| *r != ReasonCode::SellUnitTooLarge);
    // The action follows the trade, so a blocked row that still changes quantity
    // is applied by the caller; the blocker is carried by the row status.
    let action = if blocked && trade_quantity.is_zero() {
        AssetAction::Blocked
    } else if trade_quantity > Decimal::ZERO {
        AssetAction::Buy
    } else if trade_quantity < Decimal::ZERO {
        AssetAction::Sell
    } else {
        AssetAction::Hold
    };

    // Informational: buy-only leaves an over-allocated asset alone
    if is_buy_only && a.current_amount > a.target_amount && trade_quantity.is_zero() {
        reason_codes.push(ReasonCode::AboveTarget);
    }

    let fee_impact = if trade_value.is_zero() {
        Decimal::ZERO
    } else {
        (a.fee / trade_value.abs()).round_dp(PERCENTAGE_DECIMALS)
    };

    AssetResult {
        id: a.id.clone(),
        current_quantity: decimal_to_f64(a.current_shares),
        proposed_quantity: decimal_to_f64(a.shares),
        current_value: decimal_to_f64(a.current_amount),
        proposed_value: decimal_to_f64(a.amount),
        current_weight: fraction_to_percentage(a.current_weight),
        proposed_weight: fraction_to_percentage(a.weight),
        target_weight: decimal_to_f64(target_percent.round_dp(PERCENTAGE_DECIMALS)),
        trade_quantity: decimal_to_f64(trade_quantity),
        trade_value: decimal_to_f64(trade_value),
        fee: decimal_to_f64(a.fee),
        fee_impact: decimal_to_f64(fee_impact),
        action,
        status: if blocked {
            AssetStatus::Blocked
        } else {
            AssetStatus::Ok
        },
        reason_codes,
        fee_rejected_allocation: a.theo_alloc.as_ref().map(|t| FeeRejectedAllocation {
            quantity: decimal_to_f64(t.shares - a.current_shares),
            value: decimal_to_f64(t.amount - a.current_amount),
            fee: decimal_to_f64(t.fees),
        }),
    }
}

/// A solver value as a wire number. Zero when it cannot be represented.
fn decimal_to_f64(d: Decimal) -> f64 {
    d.to_f64().unwrap_or(0.)
}

/// A solver fraction as a wire percentage.
fn fraction_to_percentage(fraction: Decimal) -> f64 {
    decimal_to_f64((fraction * Decimal::ONE_HUNDRED).round_dp(PERCENTAGE_DECIMALS - 2))
}
