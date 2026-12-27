//! Scenario file format of the test runner.
//!
//! A scenario is a JSON document with a plain-English `description` written as
//! GIVEN / WHEN / THEN, the wire `input` handed to the optimizer, and the
//! `expect`ations. Expectations are partial: only what is listed is checked.

use dcapal_optimizer_wasm::contract::AdvancedInput;
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scenario {
    /// GIVEN / WHEN / THEN description of the scenario.
    pub description: String,
    /// Exactly what the frontend sends over the wasm boundary.
    pub input: AdvancedInput,
    pub expect: Expect,
}

/// Expected outcome. Every field is optional.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expect {
    /// `solved` | `partial` | `noOp` | `invalidInput`.
    pub status: Option<String>,
    /// `onTarget` | `salesHeld` | `budgetTooSmall`. Absent from the result unless `noOp`.
    pub no_op_reason: Option<String>,
    /// The exact set of error codes. `[]` asserts there are none.
    pub errors: Option<Vec<String>>,
    /// Subset of the result totals.
    pub totals: Option<Value>,
    /// Subset of the rows, matched by asset id. Each entry holds an `id` and
    /// any row fields to check.
    pub assets: Option<Vec<Value>>,
}
