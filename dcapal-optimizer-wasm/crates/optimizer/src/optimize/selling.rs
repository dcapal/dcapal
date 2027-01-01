//! Selling side of the solver: which over-allocated assets are sold, why the
//! others are left as they are, and how much of each seller is sold.

use std::collections::BTreeMap;

use log::debug;
use rust_decimal::prelude::*;

use super::{
    AssetId, ReasonCode,
    advanced::{Asset, SolutionState, round_to_unit},
};
use crate::AMOUNT_DECIMALS;

/// Value an asset is above its target by. Positive means over-allocated.
fn value_drift(asset: &Asset) -> Decimal {
    asset.current_amount - asset.target_amount
}

/// Whether an asset holding `amount` is beyond the drift band `band` (a
/// fraction of the projected portfolio value `pfolio_amount`): above its
/// rounded target amount, and above its exact target value by strictly more
/// than the band. Taking the amount as an argument lets it judge both the
/// holding before a sale and what is left after it.
fn is_beyond_band(asset: &Asset, amount: Decimal, pfolio_amount: Decimal, band: Decimal) -> bool {
    amount > asset.target_amount
        && amount - asset.target_weight * pfolio_amount > band * pfolio_amount
}

/// Why an over-allocated asset is not sold, or `None` when it is to be sold.
/// The drift band comes before the sell eligibility.
fn hold_reason(asset: &Asset, pfolio_amount: Decimal, band: Decimal) -> Option<ReasonCode> {
    if !is_beyond_band(asset, asset.current_amount, pfolio_amount, band) {
        Some(ReasonCode::WithinDriftBand)
    } else if !asset.sell_eligible {
        Some(ReasonCode::SellNotEligible)
    } else {
        None
    }
}

/// Close every over-allocated asset to purchases, explain the ones that are
/// held, and return those to sell: most drifted first, ties ordered by
/// (provider, symbol).
pub(super) fn take_sellers(
    assets: &mut BTreeMap<AssetId, Asset>,
    pfolio_amount: Decimal,
    band: Decimal,
) -> Vec<&mut Asset> {
    let mut sellers = Vec::new();
    for asset in assets.values_mut() {
        if asset.current_amount <= asset.target_amount {
            continue;
        }
        let reason = hold_reason(asset, pfolio_amount, band);
        asset.state = SolutionState::DoNotAllocate(reason);
        if reason.is_none() {
            sellers.push(asset);
        }
    }

    sellers.sort_by(|a, b| {
        value_drift(b)
            .cmp(&value_drift(a))
            .then_with(|| a.id.cmp(&b.id))
    });
    sellers
}

/// Sell a seller down to its target under the unit rule. An asset with a zero
/// target is sold whole. Sales carry no fee. A whole-unit asset that is still
/// beyond the drift band afterwards is explained by
/// [`ReasonCode::SellUnitTooLarge`] or [`ReasonCode::RemainderBelowOneUnit`].
/// Returns the gross amount sold.
pub(super) fn sell_to_target(asset: &mut Asset, pfolio_amount: Decimal, band: Decimal) -> Decimal {
    let sell_shares = if asset.target_weight.is_zero() {
        // Sell the whole holding, not what its rounded value converts to
        round_to_unit(
            asset,
            asset.current_shares,
            RoundingStrategy::MidpointNearestEven,
        )
    } else {
        // Never sell more than what is held
        round_to_unit(
            asset,
            value_drift(asset) / asset.price,
            RoundingStrategy::MidpointNearestEven,
        )
        .min(asset.current_shares)
    };
    let sell_amount = (sell_shares * asset.price).round_dp(AMOUNT_DECIMALS);

    let sold_amount = if sell_shares.is_zero() {
        debug!("[Rebalance] Cannot sell over allocated asset: {asset:?}");
        Decimal::ZERO
    } else if sell_amount.is_zero() {
        // Negligible excess: rounds to no amount, so there is nothing to sell
        debug!("[Rebalance] Negligible over allocation, not selling: {asset:?}");
        Decimal::ZERO
    } else {
        // Update solution values
        asset.amount -= sell_amount;
        asset.shares -= sell_shares;
        sell_amount
    };

    // A whole-unit asset may stay above the band by a fraction of a unit, which
    // cannot be sold: leaving it slightly overweight beats selling past target
    if asset.is_whole_shares && is_beyond_band(asset, asset.amount, pfolio_amount, band) {
        let reason = if asset.target_weight.is_zero() {
            ReasonCode::RemainderBelowOneUnit
        } else {
            ReasonCode::SellUnitTooLarge
        };
        asset.state = SolutionState::DoNotAllocate(Some(reason));
    }

    sold_amount
}

#[cfg(test)]
mod tests {
    use rust_decimal_macros::dec;

    use super::{super::advanced::ProblemAsset, *};

    /// Build a held asset worth `value` EUR (price 1) against a 1000 EUR
    /// portfolio, with `target` EUR of target value (a `target / 1000` weight).
    fn held_asset(provider: &str, symbol: &str, value: Decimal, target: Decimal) -> Asset {
        Asset::new(
            ProblemAsset {
                id: AssetId {
                    provider: provider.into(),
                    symbol: symbol.into(),
                },
                shares: value,
                price: dec!(1),
                target_weight: target / dec!(1000),
                is_whole_shares: false,
                fees: None,
                sell_eligible: true,
            },
            dec!(1000),
            Decimal::ZERO,
        )
    }

    /// GIVEN assets with excesses over target of 50 (not sellable), 30, 10 and
    /// 10 (from two providers listed in reverse order), 5 and 4, and a band
    /// threshold of 5 EUR
    /// WHEN the sellers are taken
    /// THEN only the sellable assets strictly beyond the threshold are returned
    /// (the 5 EUR excess is exactly at it), ordered by excess descending, and
    /// the two equal excesses are ordered by (provider, symbol).
    #[test_log::test]
    fn it_ranks_sellers_by_drift_with_a_stable_tie_breaker() {
        let mut not_sellable = held_asset("p", "NOSELL", dec!(150), dec!(100));
        not_sellable.sell_eligible = false;
        let mut assets = [
            not_sellable,
            held_asset("p", "BIG", dec!(130), dec!(100)),
            held_asset("z", "TIE", dec!(110), dec!(100)),
            held_asset("a", "TIE", dec!(110), dec!(100)),
            held_asset("p", "AT_BAND", dec!(105), dec!(100)),
            held_asset("p", "BELOW", dec!(104), dec!(100)),
        ]
        .into_iter()
        .map(|a| (a.id.clone(), a))
        .collect::<BTreeMap<_, _>>();

        let ranked = take_sellers(&mut assets, dec!(1000), dec!(0.005))
            .into_iter()
            .map(|a| a.id.clone())
            .collect::<Vec<_>>();

        assert_eq!(
            ranked,
            vec![
                AssetId {
                    provider: "p".into(),
                    symbol: "BIG".into()
                },
                AssetId {
                    provider: "a".into(),
                    symbol: "TIE".into()
                },
                AssetId {
                    provider: "z".into(),
                    symbol: "TIE".into()
                },
            ]
        );
    }
}
