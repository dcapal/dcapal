//! Test suite for the Web and headless browsers: exercises the real wasm
//! boundary (JS values in, JS values out) the frontend worker uses.

#![cfg(target_arch = "wasm32")]

use dcapal_optimizer_wasm::Solver;
use serde::Serialize;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

/// Convert a JSON document to a plain JS object, as a JS caller would build it.
fn to_js(value: &Value) -> JsValue {
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .unwrap()
}

/// Solve an advanced problem across the wasm boundary and return the result
/// as JSON. Always releases the problem.
fn solve(input: Value) -> Value {
    let handle = Solver::build_problem(to_js(&input)).expect("problem is built");
    let result = Solver::solve(&handle).expect("problem is solved");
    assert!(Solver::delete_problem(&handle).unwrap());
    serde_wasm_bindgen::from_value(result).expect("result is a plain object")
}

fn advanced_input(budget: f64, assets: Value) -> Value {
    json!({
        "type": "advanced",
        "version": 1,
        "budget": budget,
        "currency": "eur",
        "buyOnly": true,
        "targets": { "type": "absolute" },
        "assets": assets,
    })
}

/// GIVEN a typed advanced input made of plain JS objects
/// WHEN it is built and solved through the `Solver` wasm API
/// THEN a typed camelCase result comes back with status, rows and totals.
#[wasm_bindgen_test]
fn solves_advanced_input_across_the_wasm_boundary() {
    let result = solve(advanced_input(
        100.,
        json!([
            { "id": { "provider": "p", "symbol": "WHOLE" }, "quantity": 2.5, "price": 30,
              "unit": "wholeOnly", "targetWeight": 60 },
            { "id": { "provider": "p", "symbol": "FRAC" }, "quantity": 0, "price": 1,
              "unit": "fractional", "targetWeight": 40 },
        ]),
    ));

    assert_eq!(result["version"], 1);
    assert_eq!(result["status"], "solved");
    assert_eq!(result["errors"], json!([]));
    let rows = result["assets"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    // Rows are ordered by (provider, symbol)
    assert_eq!(rows[0]["id"]["symbol"], "FRAC");
    assert_eq!(rows[1]["id"]["symbol"], "WHOLE");
    // The existing fractional holding is kept and only whole units are bought
    assert_eq!(rows[1]["currentQuantity"], 2.5);
    assert_eq!(rows[1]["proposedQuantity"].as_f64().unwrap().fract(), 0.5);
    assert_eq!(rows[1]["action"], "buy");
    assert!(result["totals"]["allocatedBudget"].as_f64().unwrap() > 0.);
}

/// GIVEN an input whose target weights do not sum to 100
/// WHEN it is solved through the `Solver` wasm API
/// THEN no exception is thrown: the result has status `invalidInput`, a
/// structured error and no rows.
#[wasm_bindgen_test]
fn reports_domain_errors_as_a_result_not_an_exception() {
    let result = solve(advanced_input(
        100.,
        json!([
            { "id": { "provider": "p", "symbol": "A" }, "quantity": 0, "price": 1,
              "unit": "fractional", "targetWeight": 50 },
        ]),
    ));

    assert_eq!(result["status"], "invalidInput");
    assert_eq!(result["errors"][0]["code"], "targetSumInvalid");
    assert_eq!(result["assets"], json!([]));
}

/// GIVEN input that does not match the contract shape (missing `assets`)
/// WHEN the problem is built
/// THEN the boundary rejects it with an error before any problem is stored.
#[wasm_bindgen_test]
fn rejects_malformed_shape() {
    let input = json!({ "type": "advanced", "version": 1, "budget": 1 });
    assert!(Solver::build_problem(to_js(&input)).is_err());
}

/// Three assets worth 1000 EUR in total: OVER is 60 EUR above its target,
/// EDGE exactly 50 EUR above it and UNDER 110 EUR below it.
fn drifted_assets() -> Value {
    json!([
        { "id": { "provider": "p", "symbol": "OVER" }, "quantity": 360, "price": 1,
          "unit": "fractional", "targetWeight": 30 },
        { "id": { "provider": "p", "symbol": "EDGE" }, "quantity": 250, "price": 1,
          "unit": "fractional", "targetWeight": 20 },
        { "id": { "provider": "p", "symbol": "UNDER" }, "quantity": 390, "price": 1,
          "unit": "fractional", "targetWeight": 50 },
    ])
}

/// GIVEN a buy-and-sell input with a 5 point drift band, sent as plain JS
/// objects, where one asset is beyond the band, one is exactly at it and one is
/// below its target
/// WHEN it is solved through the `Solver` wasm API
/// THEN only the asset strictly beyond the band is sold, the one exactly at the
/// band is held with `withinDriftBand`, the sale proceeds fund the purchase and
/// the totals and residual drift come back as camelCase numbers.
#[wasm_bindgen_test]
fn rebalances_beyond_the_drift_band_with_mixed_rows() {
    let mut input = advanced_input(0., drifted_assets());
    input["buyOnly"] = json!(false);
    input["driftBand"] = json!(5);
    let result = solve(input);

    assert_eq!(result["status"], "solved");
    let rows = result["assets"].as_array().unwrap();
    assert_eq!(rows[0]["id"]["symbol"], "EDGE");
    assert_eq!(rows[0]["action"], "hold");
    assert_eq!(rows[0]["reasonCodes"], json!(["withinDriftBand"]));
    assert_eq!(rows[0]["residualDrift"], 5.);
    assert_eq!(rows[1]["id"]["symbol"], "OVER");
    assert_eq!(rows[1]["action"], "sell");
    assert_eq!(rows[1]["tradeValue"], -60.);
    assert_eq!(rows[1]["fee"], 0.);
    assert_eq!(rows[2]["id"]["symbol"], "UNDER");
    assert_eq!(rows[2]["action"], "buy");
    assert_eq!(rows[2]["tradeValue"], 60.);
    assert_eq!(result["totals"]["saleProceeds"], 60.);
    assert_eq!(result["totals"]["purchaseBudget"], 60.);
    assert_eq!(result["totals"]["unallocatedCash"], 0.);
}

/// GIVEN a buy-and-sell input with a 5 point drift band (50 EUR of 1000 EUR)
/// where INELIG is 100 EUR above its target but marked `sellEligible: false`,
/// WHOLE is a whole-unit asset (100 EUR a unit, 6.9 held) 190 EUR above its
/// target, and UNDER is below its target, sent as plain JS objects
/// WHEN it is solved through the `Solver` wasm API
/// THEN INELIG is held with `sellNotEligible`, WHOLE sells one whole unit only
/// and stays beyond the band with `sellUnitTooLarge` (the result stays
/// `solved`: both reasons are informational), and the proceeds buy UNDER.
#[wasm_bindgen_test]
fn holds_ineligible_assets_and_reports_truncated_whole_unit_sales() {
    let mut input = advanced_input(
        0.,
        json!([
            { "id": { "provider": "p", "symbol": "INELIG" }, "quantity": 300, "price": 1,
              "unit": "fractional", "targetWeight": 20, "sellEligible": false },
            { "id": { "provider": "p", "symbol": "WHOLE" }, "quantity": 6.9, "price": 100,
              "unit": "wholeOnly", "targetWeight": 50 },
            { "id": { "provider": "p", "symbol": "UNDER" }, "quantity": 10, "price": 1,
              "unit": "fractional", "targetWeight": 30 },
        ]),
    );
    input["buyOnly"] = json!(false);
    input["driftBand"] = json!(5);
    let result = solve(input);

    assert_eq!(result["status"], "solved");
    let rows = result["assets"].as_array().unwrap();
    assert_eq!(rows[0]["id"]["symbol"], "INELIG");
    assert_eq!(rows[0]["action"], "hold");
    assert_eq!(rows[0]["status"], "ok");
    assert_eq!(rows[0]["reasonCodes"], json!(["sellNotEligible"]));
    assert_eq!(rows[1]["id"]["symbol"], "UNDER");
    assert_eq!(rows[1]["action"], "buy");
    assert_eq!(rows[1]["tradeValue"], 100.);
    assert_eq!(rows[2]["id"]["symbol"], "WHOLE");
    assert_eq!(rows[2]["action"], "sell");
    assert_eq!(rows[2]["tradeQuantity"], -1.);
    assert_eq!(rows[2]["status"], "ok");
    assert_eq!(rows[2]["reasonCodes"], json!(["sellUnitTooLarge"]));
    assert_eq!(result["totals"]["saleProceeds"], 100.);
    assert_eq!(result["totals"]["unallocatedCash"], 0.);
}

/// GIVEN a buy-and-sell input with a budget whose `driftBand` is omitted, or
/// explicitly `null`
/// WHEN it is solved through the `Solver` wasm API
/// THEN selling is off: nothing is sold, the over-allocated assets are held
/// with `aboveTarget` and the budget buys the under-allocated one.
#[wasm_bindgen_test]
fn null_drift_band_never_sells() {
    let mut omitted = advanced_input(100., drifted_assets());
    omitted["buyOnly"] = json!(false);
    let mut null = omitted.clone();
    null["driftBand"] = Value::Null;

    for input in [omitted, null] {
        let result = solve(input);

        assert_eq!(result["status"], "solved");
        let rows = result["assets"].as_array().unwrap();
        assert_eq!(rows[0]["reasonCodes"], json!(["aboveTarget"]));
        assert_eq!(rows[1]["reasonCodes"], json!(["aboveTarget"]));
        assert_eq!(rows[2]["action"], "buy");
        assert_eq!(result["totals"]["saleProceeds"], 0.);
        assert_eq!(result["totals"]["purchaseBudget"], 100.);
    }
}

/// GIVEN an input with a drift band of 101 percentage points
/// WHEN it is solved through the `Solver` wasm API
/// THEN no exception is thrown: the result is `invalidInput` with an
/// `invalidDriftBand` error and no rows.
#[wasm_bindgen_test]
fn reports_an_invalid_drift_band_as_a_result() {
    let mut input = advanced_input(0., drifted_assets());
    input["buyOnly"] = json!(false);
    input["driftBand"] = json!(101);
    let result = solve(input);

    assert_eq!(result["status"], "invalidInput");
    assert_eq!(result["errors"][0]["code"], "invalidDriftBand");
    assert_eq!(result["assets"], json!([]));
}

/// GIVEN an Analyze problem
/// WHEN it is built and solved
/// THEN the suggestion path still works next to the advanced contract.
#[wasm_bindgen_test]
fn analyze_path_still_works() {
    let input = json!({
        "type": "analyze",
        "assets": {
            "A": { "symbol": "A", "shares": 10, "price": 10, "target_weight": 0.5, "is_whole_shares": true },
            "B": { "symbol": "B", "shares": 5, "price": 10, "target_weight": 0.5, "is_whole_shares": true },
        },
    });
    let handle = Solver::build_problem(to_js(&input)).unwrap();
    let amount: f64 = serde_wasm_bindgen::from_value(Solver::solve(&handle).unwrap()).unwrap();
    assert!(amount > 0.);
    assert!(Solver::delete_problem(&handle).unwrap());
}
