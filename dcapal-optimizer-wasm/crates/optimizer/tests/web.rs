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
