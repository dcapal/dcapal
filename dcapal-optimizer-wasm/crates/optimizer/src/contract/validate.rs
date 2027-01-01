//! Turns a wire [`AdvancedInput`] into a solver [`ProblemOptions`], collecting
//! every blocking problem as a structured [`ContractError`].

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::{Decimal, prelude::FromPrimitive};
use rust_decimal_macros::dec;

use super::{
    input::{
        AdvancedInput, AssetFeeOverride, AssetInput, CONTRACT_VERSION, FeePolicy,
        FeeStructureInput, TargetMode,
    },
    output::{ContractError, ErrorCode},
};
use crate::{
    AMOUNT_DECIMALS, PERCENTAGE_DECIMALS, PRICE_DECIMALS, SHARES_DECIMALS,
    optimize::{
        AssetId, FeeStructure, FeeStructureFixed, FeeStructureVariable, TransactionFees,
        advanced::{ProblemAsset, ProblemOptions},
    },
};

/// Largest accepted distance, in percentage points, between a weight total and 100.
/// Absorbs the floating point noise of weights typed or computed by the caller.
pub const WEIGHT_SUM_TOLERANCE: Decimal = dec!(0.005);

/// A validated problem plus what the result builder needs to echo back.
pub(crate) struct ValidatedProblem {
    pub options: ProblemOptions,
    /// Resolved absolute target weight (percent) per asset.
    pub target_percent: BTreeMap<AssetId, Decimal>,
}

/// Validate `input`. Returns all the blocking errors found, never just the first.
pub(crate) fn validate(input: &AdvancedInput) -> Result<ValidatedProblem, Vec<ContractError>> {
    let mut errors = Vec::new();

    if input.version != CONTRACT_VERSION {
        errors.push(ContractError::new(
            ErrorCode::UnsupportedVersion,
            format!(
                "Unsupported contract version {}. Expected {CONTRACT_VERSION}",
                input.version
            ),
        ));
    }

    // Checked even in buy-only, so a bad band never goes unnoticed
    let drift_band = input.drift_band.and_then(|band| {
        let fraction = parse_percent(band).map(|b| b / dec!(100));
        if fraction.is_none() {
            errors.push(ContractError::new(
                ErrorCode::InvalidDriftBand,
                format!("Invalid drift band ({band}). Must be between 0 and 100"),
            ));
        }
        fraction
    });

    let budget = match parse_finite(input.budget).filter(|b| *b >= Decimal::ZERO) {
        Some(b) => b.round_dp(AMOUNT_DECIMALS),
        None => {
            errors.push(ContractError::new(
                ErrorCode::InvalidBudget,
                format!(
                    "Invalid budget ({}). Must be zero or positive",
                    input.budget
                ),
            ));
            Decimal::ZERO
        }
    };

    if input.currency.trim().is_empty() {
        errors.push(ContractError::new(
            ErrorCode::InvalidCurrency,
            "Invalid currency. Must not be empty",
        ));
    }

    let pfolio_fees = match &input.fees {
        Some(policy) => parse_transaction_fees(policy, "portfolio fees")
            .map_err(|e| errors.push(e))
            .unwrap_or_default(),
        None => TransactionFees::default(),
    };

    if input.assets.is_empty() {
        errors.push(ContractError::new(
            ErrorCode::NoAssets,
            "At least one asset is required",
        ));
    }

    let mut assets = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for a in &input.assets {
        parse_asset(a, &mut assets, &mut seen, &mut errors);
    }

    let target_percent = resolve_targets(input, &mut errors);

    let current_total = assets
        .values()
        .map(|a| (a.price * a.shares).round_dp(AMOUNT_DECIMALS))
        .sum::<Decimal>()
        .round_dp(AMOUNT_DECIMALS);
    if errors.is_empty() && budget + current_total <= Decimal::ZERO {
        errors.push(ContractError::new(
            ErrorCode::NonPositiveProjectedValue,
            format!(
                "Budget + portfolio value must be positive (budget={budget} portfolio_value={current_total})"
            ),
        ));
    }

    if !errors.is_empty() {
        // Report in an order that does not depend on the order of the input
        errors.sort_by(|a, b| {
            (&a.asset_id, &a.asset_class, a.code).cmp(&(&b.asset_id, &b.asset_class, b.code))
        });
        return Err(errors);
    }

    // Totals are accepted within WEIGHT_SUM_TOLERANCE of 100: rescale so the
    // solver always targets exactly the whole portfolio, and the weights echoed
    // in the result are the ones the solver used
    let weight_sum: Decimal = target_percent.values().sum();
    let target_percent: BTreeMap<AssetId, Decimal> = target_percent
        .into_iter()
        .map(|(id, w)| (id, w * dec!(100) / weight_sum))
        .collect();

    // A positive weight that rounds to zero as a fraction would silently turn
    // into "sell everything": reject it instead
    let mut weight_errors = Vec::new();
    for (id, asset) in assets.iter_mut() {
        // Resolved above for every asset when there are no errors
        let percent = target_percent[id];
        let weight = (percent / dec!(100)).round_dp(PERCENTAGE_DECIMALS);
        if percent > Decimal::ZERO && weight.is_zero() {
            weight_errors.push(
                ContractError::new(
                    ErrorCode::TargetWeightTooSmall,
                    format!(
                        "Target weight ({}%) is too small. The smallest supported positive weight is {}%",
                        percent.normalize(),
                        min_weight_percent().normalize()
                    ),
                )
                .for_asset(id),
            );
        }
        asset.target_weight = weight;
    }
    if !weight_errors.is_empty() {
        weight_errors.sort_by(|a, b| (&a.asset_id, a.code).cmp(&(&b.asset_id, b.code)));
        return Err(weight_errors);
    }

    Ok(ValidatedProblem {
        options: ProblemOptions {
            pfolio_ccy: input.currency.clone(),
            current_pfolio_amount: current_total,
            assets,
            budget,
            fees: pfolio_fees,
            use_all_budget: input.use_all_budget,
            selling_band: drift_band.filter(|_| !input.buy_only),
        },
        target_percent,
    })
}

/// Smallest positive target weight, in percent, that survives the rounding of
/// weights to [`PERCENTAGE_DECIMALS`] as a fraction.
fn min_weight_percent() -> Decimal {
    Decimal::new(1, PERCENTAGE_DECIMALS - 2)
}

/// Smallest supported unit price (`10^-PRICE_DECIMALS`).
fn min_price() -> Decimal {
    Decimal::new(1, PRICE_DECIMALS)
}

/// Parse one asset into a `ProblemAsset`, keeping it in `out` when valid and unique.
fn parse_asset(
    a: &AssetInput,
    out: &mut BTreeMap<AssetId, ProblemAsset>,
    seen: &mut BTreeSet<AssetId>,
    errors: &mut Vec<ContractError>,
) {
    let before = errors.len();
    let id = &a.id;

    if id.provider.is_empty() || id.symbol.is_empty() {
        errors.push(
            ContractError::new(
                ErrorCode::InvalidAssetId,
                "Invalid asset id. Provider and symbol must not be empty",
            )
            .for_asset(id),
        );
    }

    let shares = parse_finite(a.quantity).filter(|q| *q >= Decimal::ZERO);
    if shares.is_none() {
        errors.push(
            ContractError::new(
                ErrorCode::InvalidQuantity,
                format!(
                    "Invalid quantity ({}). Must be zero or positive",
                    a.quantity
                ),
            )
            .for_asset(id),
        );
    }

    // Positivity is checked after rounding: a price below the supported
    // precision would otherwise become zero and break the solver
    let price = parse_finite(a.price)
        .map(|p| p.round_dp(PRICE_DECIMALS))
        .filter(|p| *p > Decimal::ZERO);
    if price.is_none() {
        errors.push(
            ContractError::new(
                ErrorCode::InvalidPrice,
                format!(
                    "Invalid price ({}). Must be positive and at least {}",
                    a.price,
                    min_price().normalize()
                ),
            )
            .for_asset(id),
        );
    }

    let fees = match &a.fees {
        AssetFeeOverride::Inherit => None,
        AssetFeeOverride::Zero => Some(TransactionFees::default()),
        AssetFeeOverride::Explicit {
            max_fee_impact,
            fee_structure,
        } => match parse_transaction_fees(
            &FeePolicy {
                max_fee_impact: *max_fee_impact,
                fee_structure: fee_structure.clone(),
            },
            "asset fees",
        ) {
            Ok(f) => Some(f),
            Err(e) => {
                errors.push(e.for_asset(id));
                None
            }
        },
    };

    // Tracked apart from `out`, so a duplicate is reported even when the first
    // copy was invalid and never inserted
    if !seen.insert(id.clone()) {
        errors.push(
            ContractError::new(
                ErrorCode::DuplicateAsset,
                format!("Duplicate asset {}/{}", id.provider, id.symbol),
            )
            .for_asset(id),
        );
    }

    if errors.len() == before
        && let (Some(shares), Some(price)) = (shares, price)
    {
        out.insert(
            id.clone(),
            ProblemAsset {
                id: id.clone(),
                // Existing holdings are kept as they are, whatever the unit rule
                shares: shares.round_dp(SHARES_DECIMALS),
                price,
                target_weight: Decimal::ZERO,
                is_whole_shares: a.unit.is_whole_only(),
                fees,
                sell_eligible: a.sell_eligible,
            },
        );
    }
}

/// Resolve the absolute target weight (percent) of every asset, validating
/// weights and totals. Entries are produced only for assets with a usable target.
fn resolve_targets(
    input: &AdvancedInput,
    errors: &mut Vec<ContractError>,
) -> BTreeMap<AssetId, Decimal> {
    let mut resolved = BTreeMap::new();
    match &input.targets {
        TargetMode::Absolute => {
            for a in &input.assets {
                match a.target_weight {
                    None => errors.push(
                        ContractError::new(
                            ErrorCode::MissingTarget,
                            "Missing targetWeight (required with absolute targets)",
                        )
                        .for_asset(&a.id),
                    ),
                    Some(w) => {
                        if let Some(w) = parse_target_percentage(w, &a.id, "target weight", errors)
                        {
                            resolved.insert(a.id.clone(), w);
                        }
                    }
                }
            }
            check_weights_sum_to_100(
                resolved.values().sum(),
                resolved.len() == input.assets.len(),
                ErrorCode::TargetSumInvalid,
                "Target weights",
                None,
                errors,
            );
        }
        TargetMode::Strategic { class_targets } => {
            resolve_strategic_targets(input, class_targets, &mut resolved, errors)
        }
    }
    resolved
}

/// Resolve the absolute target weight (percent) of every asset from Asset Class
/// targets and per-class relative targets, reporting invalid or inconsistent ones.
fn resolve_strategic_targets(
    input: &AdvancedInput,
    class_targets: &[super::input::ClassTarget],
    resolved: &mut BTreeMap<AssetId, Decimal>,
    errors: &mut Vec<ContractError>,
) {
    let mut classes: BTreeMap<&str, Decimal> = BTreeMap::new();
    let mut classes_ok = true;
    for ct in class_targets {
        let w = match parse_percent(ct.target_weight) {
            Some(w) => w.round_dp(PERCENTAGE_DECIMALS),
            None => {
                classes_ok = false;
                errors.push(
                    ContractError::new(
                        ErrorCode::InvalidTargetWeight,
                        format!(
                            "Invalid class target weight ({}). Must be in [0, 100]",
                            ct.target_weight
                        ),
                    )
                    .for_class(&ct.asset_class),
                );
                continue;
            }
        };
        if classes.insert(&ct.asset_class, w).is_some() {
            classes_ok = false;
            errors.push(
                ContractError::new(
                    ErrorCode::DuplicateAssetClass,
                    format!("Duplicate class target for {}", ct.asset_class),
                )
                .for_class(&ct.asset_class),
            );
        }
    }
    check_weights_sum_to_100(
        classes.values().sum(),
        classes_ok,
        ErrorCode::ClassTargetSumInvalid,
        "Asset Class target weights",
        None,
        errors,
    );

    // Relative weights per class
    let mut relative_sums: BTreeMap<&str, (Decimal, bool)> = BTreeMap::new();
    let mut relative: BTreeMap<&AssetId, (&str, Decimal)> = BTreeMap::new();
    for a in &input.assets {
        let Some(class) = a.asset_class.as_deref() else {
            errors.push(
                ContractError::new(
                    ErrorCode::MissingAssetClass,
                    "Missing assetClass (required with strategic targets)",
                )
                .for_asset(&a.id),
            );
            continue;
        };
        if !classes.contains_key(class) {
            errors.push(
                ContractError::new(
                    ErrorCode::UnknownAssetClass,
                    format!("Asset class {class} has no class target"),
                )
                .for_asset(&a.id)
                .for_class(class),
            );
            continue;
        }
        let Some(rel) = a.relative_target else {
            errors.push(
                ContractError::new(
                    ErrorCode::MissingTarget,
                    "Missing relativeTarget (required with strategic targets)",
                )
                .for_asset(&a.id),
            );
            relative_sums
                .entry(class)
                .or_insert((Decimal::ZERO, true))
                .1 = false;
            continue;
        };
        let Some(rel) = parse_target_percentage(rel, &a.id, "relative target", errors) else {
            relative_sums
                .entry(class)
                .or_insert((Decimal::ZERO, true))
                .1 = false;
            continue;
        };
        let entry = relative_sums.entry(class).or_insert((Decimal::ZERO, true));
        entry.0 += rel;
        relative.insert(&a.id, (class, rel));
    }

    let with_assets: BTreeSet<&str> = input
        .assets
        .iter()
        .filter_map(|a| a.asset_class.as_deref())
        .collect();
    for (class, target) in &classes {
        if *target <= Decimal::ZERO {
            continue;
        }
        if !with_assets.contains(class) {
            errors.push(
                ContractError::new(
                    ErrorCode::ClassWithoutAssets,
                    format!("Asset class {class} has a positive target but no assets"),
                )
                .for_class(class),
            );
        } else if let Some((sum, complete)) = relative_sums.get(class) {
            check_weights_sum_to_100(
                *sum,
                *complete,
                ErrorCode::RelativeTargetSumInvalid,
                &format!("Relative target weights of {class}"),
                Some(class),
                errors,
            );
        }
    }

    for (id, (class, rel)) in relative {
        resolved.insert(id.clone(), classes[class] * rel / dec!(100));
    }
}

/// Report `code` when the weights do not sum to 100 within
/// [`WEIGHT_SUM_TOLERANCE`]. Skipped when some were already reported.
fn check_weights_sum_to_100(
    sum: Decimal,
    complete: bool,
    code: ErrorCode,
    what: &str,
    class: Option<&str>,
    errors: &mut Vec<ContractError>,
) {
    if complete && (sum - dec!(100)).abs() > WEIGHT_SUM_TOLERANCE {
        let mut e = ContractError::new(
            code,
            format!("{what} must sum to 100 ({} instead)", sum.normalize()),
        );
        if let Some(c) = class {
            e = e.for_class(c);
        }
        errors.push(e);
    }
}

/// Parse a target weight percentage in `[0, 100]`, reporting `invalidTargetWeight` otherwise.
fn parse_target_percentage(
    w: f64,
    id: &AssetId,
    what: &str,
    errors: &mut Vec<ContractError>,
) -> Option<Decimal> {
    let parsed = parse_percent(w);
    if parsed.is_none() {
        errors.push(
            ContractError::new(
                ErrorCode::InvalidTargetWeight,
                format!("Invalid {what} ({w}). Must be in [0, 100]"),
            )
            .for_asset(id),
        );
    }
    parsed.map(|w| w.round_dp(PERCENTAGE_DECIMALS))
}

/// Parse a wire percentage, unrounded. `None` when not a number in `[0, 100]`.
fn parse_percent(v: f64) -> Option<Decimal> {
    parse_finite(v).filter(|v| (Decimal::ZERO..=dec!(100)).contains(v))
}

/// Parse a wire number. `None` when not finite or out of `Decimal` range.
fn parse_finite(v: f64) -> Option<Decimal> {
    if v.is_finite() {
        Decimal::from_f64(v)
    } else {
        None
    }
}

fn invalid_fee(what: &str, msg: String) -> ContractError {
    ContractError::new(ErrorCode::InvalidFee, format!("Invalid {what}: {msg}"))
}

/// Parse a wire fee policy into the solver's `TransactionFees`, or an `invalidFee` error.
fn parse_transaction_fees(
    policy: &FeePolicy,
    what: &str,
) -> Result<TransactionFees, ContractError> {
    let max_fee_impact = match policy.max_fee_impact {
        None => TransactionFees::default_max_fee_impact(),
        Some(m) => parse_finite(m)
            .filter(|m| (Decimal::ZERO..=Decimal::ONE).contains(m))
            .ok_or_else(|| invalid_fee(what, format!("maxFeeImpact ({m}) must be in [0, 1]")))?
            .round_dp(PERCENTAGE_DECIMALS),
    };

    let money = |v: f64, name: &str| -> Result<Decimal, ContractError> {
        parse_finite(v)
            .filter(|v| *v >= Decimal::ZERO)
            .map(|v| v.round_dp(AMOUNT_DECIMALS))
            .ok_or_else(|| invalid_fee(what, format!("{name} ({v}) must be zero or positive")))
    };

    let fee_structure = match &policy.fee_structure {
        FeeStructureInput::ZeroFee => FeeStructure::default(),
        FeeStructureInput::Fixed { fee_amount } => FeeStructure::Fixed(FeeStructureFixed {
            fee_amount: fee_amount
                .map(|v| money(v, "feeAmount"))
                .transpose()?
                .unwrap_or(Decimal::ZERO),
        }),
        FeeStructureInput::Variable {
            min_fee,
            max_fee,
            fee_rate,
        } => {
            let fee_rate = match fee_rate {
                None => Decimal::ZERO,
                Some(r) => parse_finite(*r)
                    .filter(|r| (Decimal::ZERO..=Decimal::ONE).contains(r))
                    .ok_or_else(|| invalid_fee(what, format!("feeRate ({r}) must be in [0, 1]")))?
                    .round_dp(PERCENTAGE_DECIMALS),
            };
            let min_fee = min_fee.map(|v| money(v, "minFee")).transpose()?;
            let max_fee = max_fee.map(|v| money(v, "maxFee")).transpose()?;
            if let (Some(min), Some(max)) = (min_fee, max_fee)
                && min > max
            {
                return Err(invalid_fee(
                    what,
                    format!("minFee ({min}) must not exceed maxFee ({max})"),
                ));
            }
            FeeStructure::Variable(FeeStructureVariable {
                min_fee,
                max_fee,
                fee_rate,
            })
        }
    };

    Ok(TransactionFees {
        max_fee_impact,
        fee_structure,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Build a buy-only absolute input from `(symbol, price, targetWeight)` rows.
    fn input(rows: &[(&str, f64, f64)]) -> AdvancedInput {
        serde_json::from_value(json!({
            "version": 1,
            "budget": 100,
            "currency": "eur",
            "buyOnly": true,
            "targets": {"type": "absolute"},
            "assets": rows.iter().map(|(symbol, price, weight)| json!({
                "id": {"provider": "t", "symbol": symbol},
                "quantity": 1,
                "price": price,
                "unit": "fractional",
                "targetWeight": weight,
            })).collect::<Vec<_>>(),
        }))
        .unwrap()
    }

    fn errors_of(input: &AdvancedInput) -> Vec<ContractError> {
        validate(input).err().unwrap_or_default()
    }

    /// GIVEN a price of 0.0000813, below the old 4 decimals but within 10
    /// WHEN the input is validated
    /// THEN the price is kept as typed.
    #[test]
    fn it_keeps_prices_with_ten_decimals() {
        let v = validate(&input(&[("A", 0.0000813, 50.0), ("B", 10.0, 50.0)]))
            .ok()
            .unwrap();
        let a = v
            .options
            .assets
            .values()
            .find(|a| a.id.symbol == "A")
            .unwrap();
        assert_eq!(a.price, dec!(0.0000813));
    }

    /// GIVEN a price of 4e-11 that rounds to zero at 10 decimals
    /// WHEN the input is validated
    /// THEN it is reported as invalidPrice for that asset, naming the smallest
    /// supported price, and nothing panics.
    #[test]
    fn it_rejects_a_price_that_rounds_to_zero() {
        let errors = errors_of(&input(&[("A", 4e-11, 50.0), ("B", 10.0, 50.0)]));
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].code, ErrorCode::InvalidPrice);
        assert_eq!(errors[0].asset_id.as_ref().unwrap().symbol, "A");
        assert!(
            errors[0].message.contains("0.0000000001"),
            "{}",
            errors[0].message
        );
    }

    /// GIVEN a price of exactly 1e-10, the smallest supported one
    /// WHEN the input is validated
    /// THEN it is accepted.
    #[test]
    fn it_accepts_the_smallest_supported_price() {
        assert!(validate(&input(&[("A", 1e-10, 50.0), ("B", 10.0, 50.0)])).is_ok());
    }

    /// GIVEN a 0.00001 percent target (below the 0.0001 percent precision) next
    /// to a valid one
    /// WHEN the input is validated
    /// THEN a targetWeightTooSmall error names the tiny asset only.
    #[test]
    fn it_rejects_a_positive_weight_that_rounds_to_zero() {
        let errors = errors_of(&input(&[("A", 1.0, 0.00001), ("B", 1.0, 99.99999)]));
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].code, ErrorCode::TargetWeightTooSmall);
        assert_eq!(errors[0].asset_id.as_ref().unwrap().symbol, "A");
    }

    /// GIVEN weights of 0 and 0.0001 percent
    /// WHEN the input is validated
    /// THEN a zero weight is still allowed and the smallest supported positive
    /// weight is accepted.
    #[test]
    fn it_accepts_zero_and_the_smallest_positive_weight() {
        let v = validate(&input(&[
            ("A", 1.0, 0.0),
            ("B", 1.0, 0.0001),
            ("C", 1.0, 99.9999),
        ]))
        .ok()
        .unwrap();
        let w = |s: &str| {
            v.options
                .assets
                .values()
                .find(|a| a.id.symbol == s)
                .unwrap()
                .target_weight
        };
        assert_eq!(w("A"), Decimal::ZERO);
        assert_eq!(w("B"), dec!(0.000001));
    }

    /// GIVEN drift bands of 0 and 100 (the limits), of 2.5 (inside the range),
    /// and of -0.1, 100.1, infinity and NaN (outside the range or not finite)
    /// WHEN the input is validated, buy-only or not
    /// THEN the limits and 2.5 are accepted, and become the selling band as
    /// fractions of the portfolio unless buy-only turns selling off, and the
    /// others are reported as invalidDriftBand.
    #[test]
    fn it_validates_the_drift_band_range() {
        for buy_only in [true, false] {
            for (band, accepted) in [
                (0., Some(dec!(0))),
                (100., Some(dec!(1))),
                (2.5, Some(dec!(0.025))),
                (-0.1, None),
                (100.1, None),
                (f64::INFINITY, None),
                (f64::NAN, None),
            ] {
                let mut i = input(&[("A", 1.0, 50.0), ("B", 10.0, 50.0)]);
                i.buy_only = buy_only;
                i.drift_band = Some(band);
                match (validate(&i), accepted) {
                    (Ok(v), Some(fraction)) => {
                        assert_eq!(v.options.selling_band, (!buy_only).then_some(fraction))
                    }
                    (Err(errors), None) => {
                        assert_eq!(errors.len(), 1);
                        assert_eq!(errors[0].code, ErrorCode::InvalidDriftBand);
                    }
                    (result, _) => panic!("band {band}: unexpected {:?}", result.err()),
                }
            }
        }
    }
}
