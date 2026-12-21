use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

use contract::AdvancedInput;
use rand::{RngExt, distr};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utils::{parse_amount, parse_percentage, parse_shares};
use wasm_bindgen::prelude::*;

use crate::optimize::suggestions;

pub mod contract;
pub mod optimize;
mod utils;

/// Decimal places of monetary amounts (budget, values, fees).
const AMOUNT_DECIMALS: u32 = 4;
/// Decimal places of unit prices. Higher than amounts so that sub-cent prices
/// (e.g. 0.0000813) are not distorted. The smallest supported price is 1e-10.
const PRICE_DECIMALS: u32 = 10;
/// Decimal places of fractions (weights, fee rates): 6, i.e. 4 decimals of a percent.
const PERCENTAGE_DECIMALS: u32 = 6;
/// Decimal places of share quantities.
const SHARES_DECIMALS: u32 = 8;

static ADVANCED_PROBLEMS: LazyLock<Mutex<HashMap<String, AdvancedInput>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static SUGGESTION_PROBLEMS: LazyLock<Mutex<HashMap<String, optimize::suggestions::Problem>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NUMERIC_DIST: LazyLock<distr::Uniform<u8>> =
    LazyLock::new(|| distr::Uniform::new_inclusive(0, 9).unwrap());

/// Entry point of the optimizer for the JS caller.
///
/// Build a problem with [`Solver::build_problem`], solve it with
/// [`Solver::solve`] and always release it with [`Solver::delete_problem`].
#[wasm_bindgen]
pub struct Solver {}

#[wasm_bindgen]
impl Solver {
    /// Register a problem described by a [`JsProblemOptions`] object.
    ///
    /// Only a value that does not match the contract shape is rejected here.
    /// Domain problems of an `advanced` input (bad weights, negative prices,
    /// ...) are reported by [`Solver::solve`] as structured errors.
    pub fn build_problem(options: JsValue) -> Result<ProblemHandle, JsValue> {
        utils::require_init();

        let options: JsProblemOptions =
            serde_wasm_bindgen::from_value(options).map_err(|e| e.to_string())?;

        let id = generate_problem_id();

        match options {
            JsProblemOptions::Advanced(input) => {
                // Domain validation is deferred to `solve`, which reports it as
                // structured errors in the result
                let mut problems = ADVANCED_PROBLEMS.lock().unwrap();
                problems.insert(id.clone(), input);

                Ok(ProblemHandle {
                    id,
                    kind: ProblemKind::Advanced,
                })
            }
            JsProblemOptions::Analyze(options) => {
                let options = suggestions::ProblemOptions::try_from(options)?;
                let problem = optimize::suggestions::Problem::new(options);

                let mut problems = SUGGESTION_PROBLEMS.lock().unwrap();
                problems.insert(id.clone(), problem);

                Ok(ProblemHandle {
                    id,
                    kind: ProblemKind::Analyze,
                })
            }
        }
    }

    /// Solve a registered problem. An `advanced` problem yields an
    /// [`contract::AdvancedResult`]; an `analyze` problem yields the suggested
    /// amount to invest.
    pub fn solve(handle: &ProblemHandle) -> Result<JsValue, JsValue> {
        utils::require_init();

        match handle.kind {
            ProblemKind::Advanced => Self::solve_advanced(&handle.id),
            ProblemKind::Analyze => Self::suggest_amount_to_invest(&handle.id),
        }
    }

    fn solve_advanced(id: &str) -> Result<JsValue, JsValue> {
        let problems = ADVANCED_PROBLEMS.lock().unwrap();
        let input = problems
            .get(id)
            .ok_or_else(|| format!("Invalid problem id {id}"))?;

        let result = contract::solve_advanced(input);

        serde_wasm_bindgen::to_value(&result).map_err(|e| e.to_string().into())
    }

    fn suggest_amount_to_invest(id: &str) -> Result<JsValue, JsValue> {
        let problems = SUGGESTION_PROBLEMS.lock().unwrap();
        let problem = problems
            .get(id)
            .ok_or_else(|| format!("Invalid problem id {id}"))?;

        let solution = problem.suggest_invest_amount().round_dp(AMOUNT_DECIMALS);

        Ok(serde_wasm_bindgen::to_value(&solution).unwrap())
    }

    pub fn delete_problem(handle: &ProblemHandle) -> Result<bool, JsValue> {
        utils::require_init();

        Ok(match handle.kind {
            ProblemKind::Advanced => delete_problem(&ADVANCED_PROBLEMS, &handle.id),
            ProblemKind::Analyze => delete_problem(&SUGGESTION_PROBLEMS, &handle.id),
        })
    }
}

fn delete_problem<P>(problems: &Mutex<HashMap<String, P>>, id: &str) -> bool {
    problems.lock().unwrap().remove(id).is_some()
}

#[wasm_bindgen]
pub enum ProblemKind {
    Advanced,
    Analyze,
}

#[wasm_bindgen]
pub struct ProblemHandle {
    id: String,
    kind: ProblemKind,
}

#[wasm_bindgen]
impl ProblemHandle {
    pub fn get_id(&self) -> String {
        self.id.clone()
    }
}

fn generate_problem_id() -> String {
    rand::rng()
        .sample_iter(&*NUMERIC_DIST)
        .take(10)
        .map(|n| n.to_string())
        .collect()
}

/// Problem description accepted by [`Solver::build_problem`], discriminated by `type`.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum JsProblemOptions {
    /// Typed buy-only / buy-and-sell allocation, see [`contract`].
    Advanced(AdvancedInput),
    /// Estimate of the amount to invest to bring the most over-weighted asset to target.
    Analyze(JsAnalyzeOptions),
}

#[derive(Serialize, Deserialize)]
pub struct JsAnalyzeOptions {
    pub assets: HashMap<String, JsAnalyzeAsset>,
}

#[derive(Serialize, Deserialize)]
pub struct JsAnalyzeAsset {
    pub symbol: String,
    pub shares: f64,
    pub price: f64,
    pub target_weight: f64,
    pub is_whole_shares: bool,
}

impl TryFrom<JsAnalyzeOptions> for suggestions::ProblemOptions {
    type Error = String;

    fn try_from(options: JsAnalyzeOptions) -> Result<Self, Self::Error> {
        let assets = options
            .assets
            .into_iter()
            .map(|(aid, a)| suggestions::ProblemAsset::try_from(a).map(|a| (aid, a)))
            .collect::<Result<HashMap<_, _>, _>>()?;

        let current_total = assets
            .values()
            .map(|a| a.price * a.shares)
            .sum::<Decimal>()
            .round_dp(AMOUNT_DECIMALS);

        Ok(suggestions::ProblemOptions {
            current_pfolio_amount: current_total,
            assets,
        })
    }
}

impl TryFrom<JsAnalyzeAsset> for suggestions::ProblemAsset {
    type Error = String;

    fn try_from(asset: JsAnalyzeAsset) -> Result<Self, Self::Error> {
        let JsAnalyzeAsset {
            symbol,
            shares,
            price,
            target_weight,
            is_whole_shares,
        } = asset;

        if symbol.is_empty() {
            return Err("Invalid symbol. Must not be empty".to_string());
        }

        if shares < 0. {
            return Err(format!(
                "Invalid shares ({shares}). Must be zero or positive"
            ));
        }

        if price < 0. {
            return Err(format!("Invalid price ({price}). Must be zero or positive"));
        }

        if target_weight < 0. {
            return Err(format!(
                "Invalid target weight ({target_weight}). Must be zero or positive"
            ));
        }

        if target_weight > 1. {
            return Err(format!(
                "Invalid target weight ({target_weight}). Must be less then or equal to 1."
            ));
        }

        let shares = if is_whole_shares {
            shares.trunc()
        } else {
            shares
        };

        Ok(suggestions::ProblemAsset {
            symbol,
            shares: parse_shares(shares),
            price: parse_amount(price),
            target_weight: parse_percentage(target_weight),
            is_whole_shares,
        })
    }
}
