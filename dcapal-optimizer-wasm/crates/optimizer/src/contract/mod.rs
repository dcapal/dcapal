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
                totals: Totals::default(),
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
        .map(|a| asset_result(a, validated.target_percent[&a.id], is_buy_only))
        .collect::<Vec<_>>();

    let status = if assets.iter().any(|a| a.status == AssetStatus::Blocked) {
        ResultStatus::Partial
    } else if assets.iter().all(|a| a.action == Action::Hold) {
        ResultStatus::NoOp
    } else {
        ResultStatus::Solved
    };

    let totals = totals(&solution, budget, current_total);
    let no_op_reason = (status == ResultStatus::NoOp).then_some(if totals.unallocated_cash > 0. {
        NoOpReason::BudgetTooSmall
    } else {
        NoOpReason::OnTarget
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

fn totals(solution: &Solution, budget: Decimal, current_total: Decimal) -> Totals {
    let allocated: Decimal = solution
        .assets
        .values()
        .map(|a| a.get_allocated_amount().max(Decimal::ZERO))
        .sum();
    let fees: Decimal = solution.assets.values().map(|a| a.fee).sum();

    Totals {
        projected_value: f(current_total + budget),
        allocated_budget: f(allocated),
        unallocated_cash: f(solution.budget_left),
        total_fees: f(fees),
        sale_proceeds: f(solution.sale_proceeds),
    }
}

fn asset_result(a: &Asset, target_percent: Decimal, is_buy_only: bool) -> AssetResult {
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
        Action::Blocked
    } else if trade_quantity > Decimal::ZERO {
        Action::Buy
    } else if trade_quantity < Decimal::ZERO {
        Action::Sell
    } else {
        Action::Hold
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
        current_quantity: f(a.current_shares),
        proposed_quantity: f(a.shares),
        current_value: f(a.current_amount),
        proposed_value: f(a.amount),
        current_weight: pct(a.current_weight),
        proposed_weight: pct(a.weight),
        target_weight: f(target_percent.round_dp(PERCENTAGE_DECIMALS)),
        trade_quantity: f(trade_quantity),
        trade_value: f(trade_value),
        fee: f(a.fee),
        fee_impact: f(fee_impact),
        action,
        status: if blocked {
            AssetStatus::Blocked
        } else {
            AssetStatus::Ok
        },
        reason_codes,
        fee_rejected_allocation: a.theo_alloc.as_ref().map(|t| FeeRejectedAllocation {
            quantity: f(t.shares - a.current_shares),
            value: f(t.amount - a.current_amount),
            fee: f(t.fees),
        }),
    }
}

/// Decimal to `f64`.
fn f(d: Decimal) -> f64 {
    d.to_f64().unwrap_or(0.)
}

/// A fraction as a percentage.
fn pct(fraction: Decimal) -> f64 {
    f((fraction * Decimal::ONE_HUNDRED).round_dp(PERCENTAGE_DECIMALS - 2))
}
