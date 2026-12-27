//! Scenario-driven integration tests of the advanced optimizer.
//!
//! Every `tests/scenarios/**/*.json` is solved through the public contract
//! ([`solve_advanced`]) and checked against its expectations. On top of those,
//! every scenario is re-solved with its assets in other orders (the result must
//! be identical) and checked against invariants that must hold for any input.
//!
//! Scenarios are independent: each runs on its own thread, a failure (assertion,
//! panic or a solve that does not finish in [`SCENARIO_TIMEOUT`]) is collected,
//! and the test fails once at the end listing every failing scenario.

mod scenario;

use std::{
    fs::File,
    io::BufReader,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

use dcapal_optimizer_wasm::contract::{
    AdvancedInput, AdvancedResult, AssetAction, AssetFeeOverride, AssetInput, AssetStatus,
    ResultStatus, UnitRule, solve_advanced,
};
use glob::glob;
use log::info;
use scenario::{Expect, Scenario};
use serde_json::Value;

const SCENARIOS_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/scenarios");
const EPSILON: f64 = 1e-6;
/// Largest error accepted on a wire number that is exact as a decimal, such as
/// a cash amount that should be zero.
const FLOAT_NOISE: f64 = 1e-9;
/// Longest accepted time to check one scenario. A solve that does not finish
/// is reported as a failure instead of blocking the other scenarios.
const SCENARIO_TIMEOUT: Duration = Duration::from_secs(60);

/// GIVEN every scenario file
/// WHEN it is solved through the typed contract
/// THEN the result matches the scenario expectations, is independent of the
/// order of the input assets, and satisfies the contract invariants.
#[test_log::test]
fn test_runner() -> anyhow::Result<()> {
    let pattern = if let Ok(single_test_path) = std::env::var("SINGLE_TEST") {
        single_test_path
    } else {
        let path = Path::new(SCENARIOS_PATH).canonicalize()?;
        info!("Loading test scenarios from \"{}\"", path.display());
        format!("{SCENARIOS_PATH}/**/*.json")
    };

    let mut count = 0;
    let mut failures = Vec::new();
    for path in glob(&pattern)?.filter_map(|e| e.ok()) {
        let name = path
            .strip_prefix(SCENARIOS_PATH)
            .unwrap_or(&path)
            .display()
            .to_string();
        info!("Running scenario {name}");
        if let Err(failure) = run_scenario_isolated(&name, path) {
            failures.push(failure);
        }
        count += 1;
    }

    assert!(count > 0, "no scenario found for {pattern}");
    assert!(
        failures.is_empty(),
        "{} of {count} scenarios failed:\n{}",
        failures.len(),
        failures.join("\n---\n")
    );
    Ok(())
}

/// Run one scenario on its own thread so a panic or a solver that never
/// returns fails that scenario only. A timed out thread is left running: the
/// test process ends shortly after.
fn run_scenario_isolated(name: &str, path: PathBuf) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let thread_name = name.to_string();
    thread::spawn(move || {
        let outcome = catch_unwind(AssertUnwindSafe(|| run_scenario(&thread_name, &path)))
            .map_err(|panic| {
                panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_else(|| "panicked".to_string())
            })
            .and_then(|r| r);
        let _ = tx.send(outcome);
    });
    rx.recv_timeout(SCENARIO_TIMEOUT).unwrap_or_else(|_| {
        Err(format!(
            "{name}: did not finish within {SCENARIO_TIMEOUT:?}"
        ))
    })
}

fn run_scenario(name: &str, path: &Path) -> Result<(), String> {
    let file = File::open(path).map_err(|e| format!("{name}: {e}"))?;
    let scenario: Scenario = serde_json::from_reader(BufReader::new(file))
        .map_err(|e| format!("{name}: does not match the contract: {e}"))?;
    if scenario.description.trim().is_empty() {
        return Err(format!("{name}: missing description"));
    }

    let result = solve_advanced(&scenario.input);
    info!("status={:?} totals={:?}", result.status, result.totals);
    log::debug!("result={}", serde_json::to_string(&result).unwrap());
    check_expectations(name, &scenario.expect, &result);
    check_invariants(name, &scenario.input, &result);
    check_order_independence(name, &scenario.input, &result);
    Ok(())
}

fn check_expectations(name: &str, expect: &Expect, result: &AdvancedResult) {
    let actual = serde_json::to_value(result).unwrap();

    if let Some(status) = &expect.status {
        assert_eq!(
            actual["status"].as_str(),
            Some(status.as_str()),
            "{name}: status. errors={:?}",
            result.errors
        );
    }

    if let Some(reason) = &expect.no_op_reason {
        assert_eq!(
            actual["noOpReason"].as_str(),
            Some(reason.as_str()),
            "{name}: noOpReason"
        );
    }

    if let Some(codes) = &expect.errors {
        let mut actual_codes = actual["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["code"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        let mut expected = codes.clone();
        actual_codes.sort();
        expected.sort();
        assert_eq!(actual_codes, expected, "{name}: error codes");
    }

    if let Some(totals) = &expect.totals {
        assert_subset(name, "totals", totals, &actual["totals"]);
    }

    for exp in expect.assets.iter().flatten() {
        let id = &exp["id"];
        let row = actual["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| &r["id"] == id)
            .unwrap_or_else(|| panic!("{name}: no row for asset {id}"));
        assert_subset(name, &format!("asset {id}"), exp, row);
    }
}

/// Check that every field of `expected` is present in `actual` with the same
/// value. Numbers are compared within [`EPSILON`].
fn assert_subset(name: &str, path: &str, expected: &Value, actual: &Value) {
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            for (k, ev) in e {
                let av = a
                    .get(k)
                    .unwrap_or_else(|| panic!("{name}: {path}.{k} missing in {actual}"));
                assert_subset(name, &format!("{path}.{k}"), ev, av);
            }
        }
        (Value::Number(e), Value::Number(a)) => {
            let (e, a) = (e.as_f64().unwrap(), a.as_f64().unwrap());
            assert!(
                (e - a).abs() <= EPSILON,
                "{name}: {path}: expected={e} actual={a}"
            );
        }
        _ => assert_eq!(expected, actual, "{name}: {path}"),
    }
}

/// Invariants that hold for every valid input, whatever the targets.
///
/// - Rows: one per asset, ordered by (provider, symbol), no negative holding,
///   quantities add up, the status matches the rows, the action follows the sign of the trade, blocked rows
///   do not trade, whole-unit assets trade whole units, buy-only never sells.
/// - Values: each value is its quantity times the input price, fees are not
///   negative and a traded row respects the maximum fee impact that applies to
///   it (asset override, else portfolio policy, else unlimited).
/// - Cash: totals are the sums of the rows, and the purchase budget (budget
///   plus gross sale proceeds) is exactly the buys plus the unallocated cash.
///   Equivalently, proposed holdings + unallocated cash equal the projected
///   portfolio value.
/// - Selling: sells carry no fee, and happen only when buy-and-sell has a
///   drift band, the asset is sellable and it is above its target by more
///   than the band.
/// - Weights: echoed target weights sum to 100, the residual drift is the
///   proposed weight minus the target weight, and a sell never takes an asset
///   below its own target value.
fn check_invariants(name: &str, input: &AdvancedInput, result: &AdvancedResult) {
    if result.status == ResultStatus::InvalidInput {
        assert!(
            !result.errors.is_empty(),
            "{name}: invalidInput without errors"
        );
        assert!(result.assets.is_empty(), "{name}: rows on invalid input");
        return;
    }

    assert!(result.errors.is_empty(), "{name}: errors on valid input");
    assert_eq!(result.assets.len(), input.assets.len(), "{name}: row count");
    assert!(
        result.assets.windows(2).all(|w| w[0].id < w[1].id),
        "{name}: rows not ordered by (provider, symbol)"
    );

    // Money is rounded to 4 decimals at every step, so sums of n rows may
    // drift by a few units of the last decimal
    let n = result.assets.len() as f64;
    let money_tol = 1e-4 * n.max(1.) + EPSILON;
    let t = &result.totals;

    let (mut buys, mut sells, mut fees) = (0., 0., 0.);
    let (mut current_value, mut proposed_value) = (0., 0.);
    let (mut target_sum, mut current_weight_sum) = (0., 0.);
    for row in &result.assets {
        let id = &row.id;
        let asset = input
            .assets
            .iter()
            .find(|a| a.id == *id)
            .unwrap_or_else(|| panic!("{name}: row {id:?} is not an input asset"));

        assert!(
            (row.proposed_quantity - row.current_quantity - row.trade_quantity).abs() < EPSILON,
            "{name}: {id:?} quantity does not add up"
        );
        assert!(
            row.proposed_quantity >= 0.,
            "{name}: {id:?} negative holding"
        );
        assert_eq!(
            row.action == AssetAction::Buy,
            row.trade_quantity > 0.,
            "{name}: {id:?} action/trade mismatch"
        );
        assert_eq!(
            row.action == AssetAction::Sell,
            row.trade_quantity < 0.,
            "{name}: {id:?} action/trade mismatch"
        );
        if row.action == AssetAction::Blocked {
            assert_eq!(row.trade_quantity, 0., "{name}: {id:?} blocked but trades");
        }
        let selling_on = !input.buy_only && input.drift_band.is_some();
        if !selling_on {
            assert!(
                row.trade_quantity >= 0.,
                "{name}: {id:?} sold while selling is off"
            );
            assert!(
                row.proposed_quantity >= row.current_quantity,
                "{name}: {id:?} sold while selling is off"
            );
        }
        if matches!(asset.unit, UnitRule::WholeOnly) {
            assert!(
                (row.trade_quantity - row.trade_quantity.round()).abs() < EPSILON,
                "{name}: {id:?} whole-unit asset trades {}",
                row.trade_quantity
            );
        }

        // Values follow quantity x price. Every allocation step rounds amounts
        // to 4 decimals and quantities to 8, and the errors add up over steps.
        let value_tol = 0.01 + asset.price * 1e-7;
        assert!(
            (row.current_value - row.current_quantity * asset.price).abs() < value_tol,
            "{name}: {id:?} current value {} != {} x {}",
            row.current_value,
            row.current_quantity,
            asset.price
        );
        assert!(
            (row.proposed_value - row.proposed_quantity * asset.price).abs() < value_tol,
            "{name}: {id:?} proposed value {} != {} x {}",
            row.proposed_value,
            row.proposed_quantity,
            asset.price
        );
        assert!(
            (row.trade_value - (row.proposed_value - row.current_value)).abs() < money_tol,
            "{name}: {id:?} trade value does not add up"
        );

        // Fees
        assert!(row.fee >= 0., "{name}: {id:?} negative fee");
        if row.trade_quantity == 0. {
            assert_eq!(row.fee, 0., "{name}: {id:?} fee without a trade");
        } else {
            assert!(
                row.fee_impact <= max_fee_impact(input, asset) + EPSILON,
                "{name}: {id:?} fee impact {} above the maximum {}",
                row.fee_impact,
                max_fee_impact(input, asset)
            );
        }

        // A sell never goes below the asset's own target value. The slack covers
        // the rounding of weights to 6 decimals, of amounts to 4 and of
        // quantities to 8.
        if row.action == AssetAction::Sell {
            // Only sellable assets beyond the drift band are sold, and sells
            // carry no fee
            assert!(asset.sell_eligible, "{name}: {id:?} sold but not eligible");
            assert_eq!(row.fee, 0., "{name}: {id:?} sell with a fee");
            assert_eq!(row.fee_impact, 0., "{name}: {id:?} sell with a fee impact");
            let band_value = input.drift_band.unwrap_or(f64::INFINITY) / 100. * t.projected_value;
            let band_slack = 0.01 + t.projected_value * 5e-7;
            let excess = row.current_value - row.target_weight / 100. * t.projected_value;
            assert!(
                excess > band_value - band_slack,
                "{name}: {id:?} sold with an excess of {excess} within the band {band_value}"
            );

            let target_value = row.target_weight / 100. * t.projected_value;
            let slack = 0.01 + asset.price * 1e-8 + t.projected_value * 5e-7;
            assert!(
                row.proposed_value >= target_value - slack,
                "{name}: {id:?} sold down to {} below its target value {target_value}",
                row.proposed_value
            );
        }

        if row.trade_value > 0. {
            buys += row.trade_value;
        } else {
            sells -= row.trade_value;
        }
        fees += row.fee;
        current_value += row.current_value;
        proposed_value += row.proposed_value;
        assert!(
            (row.residual_drift - (row.proposed_weight - row.target_weight)).abs() < EPSILON,
            "{name}: {id:?} residual drift {} != {} - {}",
            row.residual_drift,
            row.proposed_weight,
            row.target_weight
        );
        target_sum += row.target_weight;
        current_weight_sum += row.current_weight;
    }

    // The status summarises the rows
    let status = if result
        .assets
        .iter()
        .any(|r| r.status == AssetStatus::Blocked)
    {
        ResultStatus::Partial
    } else if result.assets.iter().all(|r| r.action == AssetAction::Hold) {
        ResultStatus::NoOp
    } else {
        ResultStatus::Solved
    };
    assert_eq!(
        result.status, status,
        "{name}: status does not match the rows"
    );

    // Totals are the sums of the rows
    assert!(
        (t.allocated_budget - buys).abs() < money_tol,
        "{name}: allocatedBudget {} != buys {buys}",
        t.allocated_budget
    );
    assert!(
        (t.sale_proceeds - sells).abs() < money_tol,
        "{name}: saleProceeds {} != sells {sells}",
        t.sale_proceeds
    );
    assert!(
        (t.total_fees - fees).abs() < money_tol,
        "{name}: totalFees {} != fees {fees}",
        t.total_fees
    );
    assert!(
        (t.projected_value - (current_value + input.budget)).abs() < money_tol,
        "{name}: projectedValue {} != holdings {current_value} + budget {}",
        t.projected_value,
        input.budget
    );

    // Cash conservation: what is not spent stays unallocated
    // Buys never spend more than the purchase budget: the cash left is not
    // negative beyond the float noise of the wire numbers
    assert!(
        t.unallocated_cash >= -FLOAT_NOISE,
        "{name}: negative cash {}",
        t.unallocated_cash
    );
    assert!(
        (t.purchase_budget - (input.budget + t.sale_proceeds)).abs() < money_tol,
        "{name}: purchaseBudget {} != budget {} + sales {}",
        t.purchase_budget,
        input.budget,
        t.sale_proceeds
    );
    assert!(
        (t.purchase_budget - (t.allocated_budget + t.unallocated_cash)).abs() < money_tol,
        "{name}: purchaseBudget {} != buys {} + unallocatedCash {}",
        t.purchase_budget,
        t.allocated_budget,
        t.unallocated_cash
    );
    assert!(
        (proposed_value + t.unallocated_cash - t.projected_value).abs() < money_tol,
        "{name}: holdings {proposed_value} + cash {} != projected {}",
        t.unallocated_cash,
        t.projected_value
    );
    if input.buy_only || input.drift_band.is_none() {
        assert_eq!(t.sale_proceeds, 0., "{name}: sales while selling is off");
    }

    // Weights
    assert!(
        (target_sum - 100.).abs() < 1e-6 * n.max(1.) + EPSILON,
        "{name}: target weights sum to {target_sum}"
    );
    if current_value > 0. {
        assert!(
            (current_weight_sum - 100.).abs() < 1e-4 * n.max(1.) + EPSILON,
            "{name}: current weights sum to {current_weight_sum}"
        );
    }
}

/// The maximum fee impact (a fraction) that applies to `asset`: its own
/// override, else the portfolio policy, else unlimited.
fn max_fee_impact(input: &AdvancedInput, asset: &AssetInput) -> f64 {
    match &asset.fees {
        AssetFeeOverride::Zero => f64::INFINITY,
        AssetFeeOverride::Explicit { max_fee_impact, .. } => {
            max_fee_impact.unwrap_or(f64::INFINITY)
        }
        AssetFeeOverride::Inherit => input
            .fees
            .as_ref()
            .and_then(|f| f.max_fee_impact)
            .unwrap_or(f64::INFINITY),
    }
}

/// The result must not depend on the order in which assets are supplied.
fn check_order_independence(name: &str, input: &AdvancedInput, result: &AdvancedResult) {
    let expected = serde_json::to_value(result).unwrap();
    let n = input.assets.len();

    let mut variants = Vec::new();
    let mut reversed = input.clone();
    reversed.assets.reverse();
    variants.push(reversed);
    for k in 1..n {
        let mut rotated = input.clone();
        rotated.assets.rotate_left(k);
        variants.push(rotated);
    }

    for (i, variant) in variants.iter().enumerate() {
        let actual = serde_json::to_value(solve_advanced(variant)).unwrap();
        assert_eq!(
            actual, expected,
            "{name}: result differs for order variant {i}"
        );
    }
}
