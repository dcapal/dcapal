use std::{cmp::Ordering, collections::BTreeMap};

use log::debug;
use rust_decimal::prelude::*;
use rust_decimal_macros::dec;

use super::{
    AssetId, ReasonCode, TransactionFees,
    selling::{sell_to_target, take_sellers},
};
use crate::{AMOUNT_DECIMALS, PERCENTAGE_DECIMALS, SHARES_DECIMALS};

/// Upper bound of rounds of the budget allocation loop. Normal runs converge in
/// a handful of steps; the cap only guards against pathological inputs.
const MAX_ALLOCATION_STEPS: usize = 10_000;

/// Validated, normalized input of the advanced allocation solver.
///
/// Assets are keyed by [`AssetId`] in a `BTreeMap` so every iteration, and
/// therefore every tie-break, follows the deterministic (provider, symbol)
/// order regardless of the order in which the caller supplied the assets.
#[derive(Debug, Clone)]
pub struct ProblemOptions {
    pub pfolio_ccy: String,
    pub current_pfolio_amount: Decimal,
    pub assets: BTreeMap<AssetId, ProblemAsset>,
    pub budget: Decimal,
    pub fees: TransactionFees,
    pub use_all_budget: bool,
    /// The drift band to sell with, as a fraction of the projected portfolio
    /// value. `None` when selling is off: buy-only, or no drift band set.
    pub selling_band: Option<Decimal>,
}

/// An asset to allocate to. `target_weight` is an absolute weight expressed as
/// a fraction in the `[0, 1]` range.
#[derive(Debug, Clone)]
pub struct ProblemAsset {
    pub id: AssetId,
    pub shares: Decimal,
    pub price: Decimal,
    pub target_weight: Decimal,
    pub is_whole_shares: bool,
    pub fees: Option<TransactionFees>,
    /// Whether the asset may be sold when it is beyond the drift band.
    pub sell_eligible: bool,
}

/// Per-asset working state of the solver, and its final result.
#[derive(Debug, Clone)]
pub struct Asset {
    pub id: AssetId,
    pub price: Decimal,
    pub current_shares: Decimal,
    pub current_amount: Decimal,
    pub current_weight: Decimal,
    pub target_amount: Decimal,
    pub target_weight: Decimal,
    pub is_whole_shares: bool,
    pub shares: Decimal,
    pub amount: Decimal,
    pub weight: Decimal,
    pub fees: Option<TransactionFees>,
    pub sell_eligible: bool,
    pub state: SolutionState,
    /// Fee of the proposed buy. Zero when the asset is not bought: sells carry no fee.
    pub fee: Decimal,
}

/// The holding a candidate buy would have reached, had its fee impact not
/// exceeded the accepted maximum. Includes the shares already held; fees are
/// those of the buy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TheoreticalAllocation {
    pub shares: Decimal,
    pub amount: Decimal,
    pub fees: Decimal,
}

/// Where an asset stands in the allocation, with what explains it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SolutionState {
    Open,
    /// Over its target, or on it with selling off: never bought. Carries why it
    /// was left overbalanced, if it was.
    DoNotAllocate(Option<ReasonCode>),
    FullyAllocated,
    PriceTooHigh,
    /// Its buy was dropped because of its fee impact.
    FeesTooHigh(TheoreticalAllocation),
    TieBreaker,
}

impl Asset {
    pub fn new(asset: ProblemAsset, current_pfolio_amount: Decimal, budget: Decimal) -> Self {
        let ProblemAsset {
            id,
            shares,
            price,
            target_weight,
            is_whole_shares,
            fees,
            sell_eligible,
        } = asset;

        let pfolio_amount = current_pfolio_amount + budget;

        let current_shares = shares;
        let current_amount = (price * shares).round_dp(AMOUNT_DECIMALS);
        let current_weight = if current_pfolio_amount > Decimal::ZERO {
            (current_amount / current_pfolio_amount).round_dp(PERCENTAGE_DECIMALS)
        } else {
            Decimal::ZERO
        };
        let target_amount = (target_weight * pfolio_amount).round_dp(AMOUNT_DECIMALS);
        let amount = current_amount;
        let weight = current_weight;

        Asset {
            id,
            price,
            current_shares,
            current_amount,
            current_weight,
            target_amount,
            target_weight,
            is_whole_shares,
            shares,
            amount,
            weight,
            fees,
            sell_eligible,
            state: SolutionState::Open,
            fee: Decimal::ZERO,
        }
    }

    pub fn compute_fee(&self, amount: &Decimal, general_fees: &TransactionFees) -> Decimal {
        if let Some(ref fee) = self.fees {
            fee.fee_structure.compute_fee(amount)
        } else {
            general_fees.fee_structure.compute_fee(amount)
        }
    }

    pub fn get_max_fee_impact(&self, general_fees: &TransactionFees) -> Decimal {
        if let Some(ref fee) = self.fees {
            fee.max_fee_impact
        } else {
            general_fees.max_fee_impact
        }
    }

    pub fn get_allocated_amount(&self) -> Decimal {
        self.amount - self.current_amount
    }

    /// Why the solver could not do (all of) what the targets ask for. Only
    /// meaningful once solved.
    pub fn reason(&self) -> Option<ReasonCode> {
        match &self.state {
            SolutionState::DoNotAllocate(reason) => *reason,
            SolutionState::FeesTooHigh(_) => Some(ReasonCode::FeeImpactTooHigh),
            // Only when nothing at all could be bought towards the target
            SolutionState::PriceTooHigh
                if self.get_allocated_amount().is_zero() && self.amount < self.target_amount =>
            {
                Some(ReasonCode::PriceTooHigh)
            }
            _ => None,
        }
    }
}

pub struct Problem {
    pub(crate) options: ProblemOptions,
}

/// Outcome of [`Problem::solve`]. Assets are ordered by [`AssetId`].
#[derive(Debug, Clone)]
pub struct Solution {
    pub assets: BTreeMap<AssetId, Asset>,
    /// Cash not allocated, including unspent sale proceeds.
    pub budget_left: Decimal,
    /// Gross amount raised by selling over-allocated assets.
    pub sale_proceeds: Decimal,
}

impl Solution {
    pub fn new(options: ProblemOptions) -> Self {
        let (pfolio_amount, budget) = (options.current_pfolio_amount, options.budget);

        let assets = options
            .assets
            .into_iter()
            .map(|(aid, asset)| (aid, Asset::new(asset, pfolio_amount, budget)))
            .collect::<BTreeMap<_, _>>();

        Self {
            assets,
            budget_left: Decimal::ZERO,
            sale_proceeds: Decimal::ZERO,
        }
    }
}

impl Problem {
    pub fn new(options: ProblemOptions) -> Self {
        Self { options }
    }

    pub fn solve(&self) -> Solution {
        debug!("[Options] {:?}", self.options);

        let mut solution = Solution::new(self.options.clone());

        // New portfolio amount
        let pfolio_amount = self.options.current_pfolio_amount + self.options.budget;

        // Without a selling band no quantity ever decreases. Otherwise the
        // over-allocated assets beyond the band are sold first, and their gross
        // proceeds fund the buys.
        let sold_amount = match self.options.selling_band {
            None => {
                close_fully_allocated_assets(&mut solution.assets);
                Decimal::ZERO
            }
            Some(band) => take_sellers(&mut solution.assets, pfolio_amount, band)
                .into_iter()
                .map(|asset| sell_to_target(asset, pfolio_amount, band))
                .sum::<Decimal>()
                .round_dp(AMOUNT_DECIMALS),
        };

        // Budget available to allocate
        let mut budget_left = self.options.budget + sold_amount;

        debug!(
            "[Init] solution={solution:?} pfolio_amount={pfolio_amount} sold_amount={sold_amount} budget_left={budget_left}"
        );

        // Run main budget allocation algorithm
        Self::allocate_budget_capped(
            &mut solution.assets,
            &mut budget_left,
            &self.options.fees,
            MAX_ALLOCATION_STEPS,
        );

        if self.options.use_all_budget && !is_negligible(&budget_left) {
            Self::exhaust_budget_left(&mut solution.assets, &mut budget_left);
        }

        // Reconcile solution weights and fees
        for asset in solution.assets.values_mut() {
            asset.weight = (asset.amount / pfolio_amount).round_dp(PERCENTAGE_DECIMALS);

            let allocated = asset.get_allocated_amount();
            if allocated > Decimal::ZERO {
                asset.fee = asset.compute_fee(&allocated, &self.options.fees);
            }
        }

        solution.budget_left = budget_left;
        solution.sale_proceeds = sold_amount;

        debug!("[Solution] solution={solution:?}");

        solution
    }

    /// Allocate the budget left to the open assets in at most `max_steps`
    /// rounds. Assets still open at the cap are closed as fully allocated.
    fn allocate_budget_capped(
        assets: &mut BTreeMap<AssetId, Asset>,
        budget_left: &mut Decimal,
        pfolio_fees: &TransactionFees,
        max_steps: usize,
    ) {
        // Assets still open to purchases
        let mut open_assets = assets
            .values_mut()
            .filter(|a| a.state == SolutionState::Open)
            .collect::<Vec<_>>();

        // Rescale target weights for open assets only
        let mut w_sum: Decimal = open_assets.iter().map(|a| a.target_weight).sum();
        let mut adjusted_weights = rescaled_weights(&open_assets, w_sum);

        let mut step = 0;
        while !open_assets.is_empty() {
            // Safety net against a loop that keeps shaving ever smaller slices
            // off the budget without converging
            if step >= max_steps {
                debug!(
                    "[Step {step}] Reached the allocation step cap ({max_steps}). Closing {} open assets",
                    open_assets.len()
                );
                for asset in &mut open_assets {
                    asset.state = SolutionState::FullyAllocated;
                }
                break;
            }
            debug!(
                "[Step {step}] budget_left={budget_left} open_assets={open_assets:?} w_sum={w_sum} adjusted_weights={adjusted_weights:?}"
            );

            let mut budget_left_next = *budget_left;
            let mut is_all_unallocated = true;

            if !is_negligible(budget_left) {
                // Allocate budget depending on target weight
                for (asset, &w_i) in open_assets.iter_mut().zip(&adjusted_weights) {
                    // The asset's part of the round's budget, capped at what the
                    // previous assets left of it
                    let wanted = amount_to_allocate(asset, *budget_left, w_i);
                    if buy(asset, wanted, &mut budget_left_next) {
                        is_all_unallocated = false;
                    }
                }
            }

            // Check asset constraints
            let mut freed_budget =
                check_fully_allocated_assets(&mut open_assets, budget_left, pfolio_fees);

            // Nothing was allocated nor freed, as there was nothing left to
            // allocate: only the fee impact of the open assets is left to check
            if freed_budget == Decimal::ZERO && is_negligible(budget_left) {
                freed_budget = reject_costly_buys(&mut open_assets, budget_left, pfolio_fees);

                if is_negligible(budget_left) {
                    for asset in &mut open_assets {
                        asset.state = SolutionState::FullyAllocated;
                    }
                    break;
                }
            } else {
                // If the previous step freed some budget, do another round of
                // allocation unconditionally. Otherwise, try to break ties
                if freed_budget == Decimal::ZERO && is_all_unallocated {
                    freed_budget = unblock_ties(&mut open_assets, pfolio_fees);
                }
                *budget_left = budget_left_next + freed_budget;
            }

            // Refresh open_assets
            if freed_budget > Decimal::ZERO {
                debug!(
                    "[Step {step}] Before refresh: budget_left={budget_left} freed_budget={freed_budget} count={} open_assets={open_assets:?}",
                    open_assets.len()
                );
                open_assets = refresh_open_assets(assets, budget_left);
                debug!(
                    "[Step {step}] After refresh: budget_left={budget_left} freed_budget={freed_budget} count={} open_assets={open_assets:?}",
                    open_assets.len()
                );
            }

            // Update open_assets rescaled weights
            w_sum = open_assets.iter().map(|a| a.target_weight).sum();
            adjusted_weights = rescaled_weights(&open_assets, w_sum);

            step += 1;
        }

        debug!(
            "[End] budget_left={budget_left} open_assets={open_assets:?} w_sum={w_sum} adjusted_weights={adjusted_weights:?}"
        );
    }

    fn exhaust_budget_left(assets: &mut BTreeMap<AssetId, Asset>, budget_left: &mut Decimal) {
        // For starters, allocate remaining budget to under-allocated assets,
        // prioritizing assets farther from their target allocation
        let mut candidates = assets
            .values_mut()
            .filter(|a| takes_leftover(a))
            .filter(|a| (a.target_amount - a.amount) > Decimal::ZERO)
            .collect::<Vec<_>>();

        // Order by distance from target allocation, descending
        candidates.sort_by(|a, b| {
            (a.target_amount - a.amount)
                .cmp(&(b.target_amount - b.amount))
                .reverse()
        });

        debug!("[Exhaust/1] Before: budget_left={budget_left} candidates={candidates:?}");
        for asset in &mut candidates {
            buy(asset, asset.target_amount - asset.amount, budget_left);
        }
        debug!("[Exhaust/1] After: budget_left={budget_left} candidates={candidates:?}");

        if is_negligible(budget_left) {
            return;
        }

        // Then, spread remaining budget by target weight
        let mut candidates = assets
            .values_mut()
            .filter(|a| takes_leftover(a))
            .collect::<Vec<_>>();

        let w_sum: Decimal = candidates.iter().map(|a| a.target_weight).sum();
        let adjusted_weights = rescaled_weights(&candidates, w_sum);

        // Every asset gets its weighted share of the same leftover, not of what
        // the assets before it left over
        let budget_snapshot = *budget_left;

        debug!("[Exhaust/2] Before: budget_left={budget_left} candidates={candidates:?}");
        for (asset, w_i) in candidates.iter_mut().zip(adjusted_weights) {
            buy(asset, w_i * budget_snapshot, budget_left);
        }
        debug!("[Exhaust/2] After: budget_left={budget_left} candidates={candidates:?}");

        if is_negligible(budget_left) {
            return;
        }

        // Finally just drop everything on most allocated assets
        candidates.sort_by(|a, b| {
            a.get_allocated_amount()
                .cmp(&b.get_allocated_amount())
                .reverse()
        });

        debug!("[Exhaust/3] Before: budget_left={budget_left} candidates={candidates:?}");
        for asset in &mut candidates {
            buy(asset, *budget_left, budget_left);
        }
        debug!("[Exhaust/3] After: budget_left={budget_left} candidates={candidates:?}");
    }
}

/// Whether the leftover budget may still be pushed into the asset.
fn takes_leftover(asset: &Asset) -> bool {
    !matches!(
        asset.state,
        SolutionState::DoNotAllocate(_)
            | SolutionState::FeesTooHigh(_)
            | SolutionState::PriceTooHigh
    )
}

/// Rescale the target weights of `assets` so they sum to one. Yields zeros when
/// every target weight is zero, instead of dividing by zero.
fn rescaled_weights(assets: &[&mut Asset], w_sum: Decimal) -> Vec<Decimal> {
    assets
        .iter()
        .map(|a| {
            if w_sum.is_zero() {
                Decimal::ZERO
            } else {
                (a.target_weight / w_sum).round_dp(PERCENTAGE_DECIMALS)
            }
        })
        .collect()
}

fn is_negligible(budget: &Decimal) -> bool {
    *budget < dec!(0.01)
}

fn refresh_open_assets<'a>(
    assets: &'a mut BTreeMap<AssetId, Asset>,
    budget_left: &Decimal,
) -> Vec<&'a mut Asset> {
    #[allow(clippy::manual_inspect)]
    assets
        .values_mut()
        .filter(|a| {
            a.state == SolutionState::Open
                || a.state == SolutionState::TieBreaker
                || (a.state == SolutionState::PriceTooHigh
                    && (!a.is_whole_shares || a.price <= *budget_left))
        })
        .map(|a| {
            a.state = SolutionState::Open;
            a
        })
        .collect::<_>()
}

/// Leave every asset at or above its target untouched, and explain the
/// ones strictly above it with [`ReasonCode::AboveTarget`].
fn close_fully_allocated_assets(assets: &mut BTreeMap<AssetId, Asset>) {
    for asset in assets.values_mut() {
        match asset.current_amount.cmp(&asset.target_amount) {
            Ordering::Greater => {
                asset.state = SolutionState::DoNotAllocate(Some(ReasonCode::AboveTarget));
            }
            Ordering::Equal => asset.state = SolutionState::DoNotAllocate(None),
            Ordering::Less => {}
        }
    }
}

/// Get amount to allocate
fn amount_to_allocate(asset: &Asset, budget: Decimal, w_i: Decimal) -> Decimal {
    Decimal::min(w_i * budget, asset.target_amount - asset.amount)
}

/// Number of shares an `amount` buys, rounded down so a purchase never costs
/// more than the amount (whole units for whole-unit assets).
fn shares_to_buy(asset: &Asset, amount: Decimal) -> Decimal {
    round_to_unit(asset, amount / asset.price, RoundingStrategy::ToZero)
}

/// Round a quantity of `asset` to one it can be traded in: truncated to whole
/// units for whole-unit assets, otherwise to [`SHARES_DECIMALS`] with `strategy`.
pub(super) fn round_to_unit(asset: &Asset, shares: Decimal, strategy: RoundingStrategy) -> Decimal {
    if asset.is_whole_shares {
        shares.trunc()
    } else {
        shares.round_dp_with_strategy(SHARES_DECIMALS, strategy)
    }
}

/// Buy as many shares of `asset` as `wanted` pays for, without ever spending
/// more than `cash`, which is reduced by the cost. Returns whether any share was
/// bought, even one so cheap that its cost rounds to zero.
fn buy(asset: &mut Asset, wanted: Decimal, cash: &mut Decimal) -> bool {
    let shares = shares_to_buy(asset, Decimal::min(wanted, *cash));
    let cost = (shares * asset.price).round_dp(AMOUNT_DECIMALS);

    asset.amount += cost;
    asset.shares += shares;
    *cash -= cost;

    shares > Decimal::ZERO
}

/// Remove fully allocated assets. Returns budget freed from assets with too
/// high fee impact.
fn check_fully_allocated_assets(
    open_assets: &mut Vec<&mut Asset>,
    budget_left: &Decimal,
    fees: &TransactionFees,
) -> Decimal {
    let mut freed_budget = Decimal::ZERO;

    // Remove fully-allocated assets
    let mut i = 0;
    while i < open_assets.len() {
        let asset = &mut open_assets[i];

        let to_remove = || -> bool {
            // Fully allocated
            if asset.amount >= asset.target_amount {
                asset.state = SolutionState::FullyAllocated;
                return true;
            }

            // The remaining gap is smaller than the smallest share quantity of a
            // fractional asset: nothing more can ever be allocated to it
            if !asset.is_whole_shares
                && shares_to_buy(asset, asset.target_amount - asset.amount).is_zero()
            {
                asset.state = SolutionState::FullyAllocated;
                return true;
            }

            // Cannot allocate more -- Budget left higher than asset price
            if asset.is_whole_shares && asset.price > *budget_left {
                asset.state = SolutionState::PriceTooHigh;
                return true;
            }

            false
        }();

        if to_remove {
            freed_budget += reject_if_fee_too_high(asset, fees);
            open_assets.remove(i);
        } else {
            i += 1;
        }
    }

    freed_budget
}

fn unblock_ties(open_assets: &mut Vec<&mut Asset>, fees: &TransactionFees) -> Decimal {
    let mut freed_budget = Decimal::ZERO;
    let mut not_enough_budget_idx = None;
    let mut min_key: Option<(Decimal, &AssetId)> = None;

    // Otherwise, just find the asset closest to target allocation to remove.
    // Ties are broken explicitly by (provider, symbol), so the outcome does not
    // depend on the order of `open_assets`.
    for (i, asset) in open_assets.iter().enumerate() {
        let key = (asset.target_amount - asset.amount, &asset.id);
        if min_key.is_none_or(|min| key < min) {
            // Cannot allocate more to this asset -- not enough budget
            min_key = Some(key);
            not_enough_budget_idx = Some(i);
        }
    }

    if let Some(idx) = not_enough_budget_idx {
        let asset = &mut open_assets[idx];
        asset.state = SolutionState::TieBreaker;

        freed_budget = reject_if_fee_too_high(asset, fees);
        open_assets.remove(idx);
    }

    freed_budget
}

/// Drop the candidate buy of `asset` if its fee impact exceeds the accepted
/// maximum, keeping it as the fee-rejected allocation. Returns the cash this
/// frees, zero when the asset keeps its buy.
fn reject_if_fee_too_high(asset: &mut Asset, general_fees: &TransactionFees) -> Decimal {
    let allocated = asset.get_allocated_amount();
    if allocated <= Decimal::ZERO {
        return Decimal::ZERO;
    }

    let fees = asset.compute_fee(&allocated, general_fees);
    let impact = (fees / allocated).round_dp(PERCENTAGE_DECIMALS);
    let max_fee_impact = asset.get_max_fee_impact(general_fees);

    debug!("allocated={allocated} fees={fees} impact={impact} max_fee_impact={max_fee_impact}");

    if impact <= max_fee_impact {
        return Decimal::ZERO;
    }

    let rejected = TheoreticalAllocation {
        shares: asset.shares,
        amount: asset.amount,
        fees,
    };

    asset.amount = asset.current_amount;
    asset.shares = asset.current_shares;

    asset.state = SolutionState::FeesTooHigh(rejected);

    allocated
}

/// Check the fee impact of the open assets when the cash left is negligible,
/// adding what the rejected buys free to `cash`. Rejected assets leave the open
/// set. Whole-unit assets go first: the cash their rejected buys free can
/// enlarge the fractional buys enough to bring their fee impact under the
/// maximum. Fractional assets are checked only if the cash is still negligible.
/// Returns the cash freed.
fn reject_costly_buys(
    open_assets: &mut Vec<&mut Asset>,
    cash: &mut Decimal,
    fees: &TransactionFees,
) -> Decimal {
    let mut freed_budget = Decimal::ZERO;

    for whole in [true, false] {
        open_assets.retain_mut(|asset| {
            if asset.is_whole_shares != whole {
                return true;
            }
            let freed = reject_if_fee_too_high(asset, fees);
            freed_budget += freed;
            *cash += freed;
            freed.is_zero()
        });
        if !is_negligible(cash) {
            break;
        }
    }

    freed_budget
}

#[cfg(test)]
mod tests {
    use rust_decimal_macros::dec;

    use super::*;

    fn id(symbol: &str) -> AssetId {
        AssetId {
            provider: "test".into(),
            symbol: symbol.into(),
        }
    }

    #[test_log::test]
    fn it_solves_60_40_portfolio_buy_only() {
        // Given
        let (problem, assets) = build_60_40_portfolio_no_allocation(true, false);
        let [vwce, aggh] = <[AssetId; 2]>::try_from(assets).ok().unwrap();

        // When
        let solution = problem.solve();

        // Expect
        {
            let sol = &solution.assets[&vwce];
            assert_eq!(sol.shares, dec!(11));
            assert_eq!(sol.amount, dec!(58.3));
            assert_eq!(sol.weight, dec!(0.583));
        }
        {
            let sol = &solution.assets[&aggh];
            assert_eq!(sol.shares, dec!(30));
            assert_eq!(sol.amount, dec!(39));
            assert_eq!(sol.weight, dec!(0.39));
        }
        assert_eq!(solution.budget_left, dec!(2.7));
    }

    #[test_log::test]
    fn it_solves_60_40_portfolio_buy_and_sell() {
        // Given
        let (problem, assets) = build_60_40_portfolio_no_allocation(false, false);
        let [vwce, aggh] = <[AssetId; 2]>::try_from(assets).ok().unwrap();

        // When
        let solution = problem.solve();

        // Expect
        {
            let sol = &solution.assets[&vwce];
            assert_eq!(sol.shares, dec!(11));
            assert_eq!(sol.amount, dec!(58.3));
            assert_eq!(sol.weight, dec!(0.583));
        }
        {
            let sol = &solution.assets[&aggh];
            assert_eq!(sol.shares, dec!(30));
            assert_eq!(sol.amount, dec!(39));
            assert_eq!(sol.weight, dec!(0.39));
        }
        assert_eq!(solution.budget_left, dec!(2.7));
    }

    #[test_log::test]
    fn it_solves_60_40_unbalanced_portfolio_buy_only() {
        // Given
        let (problem, assets) = build_60_40_portfolio_unbalanced(true, false, false);
        let [vwce, aggh] = <[AssetId; 2]>::try_from(assets).ok().unwrap();

        // When
        let solution = problem.solve();

        // Expect
        {
            let sol = &solution.assets[&vwce];
            assert_eq!(sol.shares, dec!(6));
            assert_eq!(sol.amount, dec!(63.6));
            assert_eq!(sol.weight, dec!(0.636));
        }
        {
            let sol = &solution.assets[&aggh];
            assert_eq!(sol.shares, dec!(28));
            assert_eq!(sol.amount, dec!(36.4));
            assert_eq!(sol.weight, dec!(0.364));
        }
        assert_eq!(solution.budget_left, Decimal::ZERO);
    }

    #[test_log::test]
    fn it_solves_60_40_unbalanced_portfolio_buy_and_sell_price_too_high_to_sell() {
        // Given
        let (problem, assets) = build_60_40_portfolio_unbalanced(false, false, false);
        let [vwce, aggh] = <[AssetId; 2]>::try_from(assets).ok().unwrap();

        // When
        let solution = problem.solve();

        // Expect
        {
            let sol = &solution.assets[&vwce];
            assert_eq!(sol.shares, dec!(6));
            assert_eq!(sol.amount, dec!(63.6));
            assert_eq!(sol.weight, dec!(0.636));
        }
        {
            let sol = &solution.assets[&aggh];
            assert_eq!(sol.shares, dec!(28));
            assert_eq!(sol.amount, dec!(36.4));
            assert_eq!(sol.weight, dec!(0.364));
        }
        assert_eq!(solution.budget_left, Decimal::ZERO);
    }

    #[test_log::test]
    fn it_solves_60_40_unbalanced_portfolio_buy_and_sell() {
        // Given
        let (problem, assets) = build_60_40_portfolio_unbalanced(false, true, false);
        let [vwce, aggh] = <[AssetId; 2]>::try_from(assets).ok().unwrap();

        // When
        let solution = problem.solve();

        // Expect
        {
            let sol = &solution.assets[&vwce];
            assert_eq!(sol.shares, dec!(57));
            assert_eq!(sol.amount, dec!(60.42));
            assert_eq!(sol.weight, dec!(0.6042));
        }
        {
            let sol = &solution.assets[&aggh];
            assert_eq!(sol.shares, dec!(30.));
            assert_eq!(sol.amount, dec!(39.));
            assert_eq!(sol.weight, dec!(0.39));
        }
        assert_eq!(solution.budget_left, dec!(0.58));
    }

    fn build_60_40_portfolio_no_allocation(
        is_buy_only: bool,
        use_all_budget: bool,
    ) -> (Problem, Vec<AssetId>) {
        let budget = dec!(100.);
        let vwce = id("VWCE");
        let aggh = id("AGGH");
        let assets = BTreeMap::from([
            (
                vwce.clone(),
                ProblemAsset {
                    id: vwce.clone(),
                    shares: dec!(0.),
                    price: dec!(5.3),
                    target_weight: dec!(0.6),
                    is_whole_shares: true,
                    fees: None,
                    sell_eligible: true,
                },
            ),
            (
                aggh.clone(),
                ProblemAsset {
                    id: aggh.clone(),
                    shares: dec!(0.),
                    price: dec!(1.3),
                    target_weight: dec!(0.4),
                    is_whole_shares: true,
                    fees: None,
                    sell_eligible: true,
                },
            ),
        ]);

        let current_pfolio_amount = assets
            .values()
            .map(|a| (a.shares * a.price).round_dp(AMOUNT_DECIMALS))
            .sum();

        let options = ProblemOptions {
            pfolio_ccy: "eur".into(),
            current_pfolio_amount,
            assets,
            budget,
            fees: TransactionFees::default(),
            use_all_budget,
            selling_band: (!is_buy_only).then_some(Decimal::ZERO),
        };

        (Problem::new(options), vec![vwce, aggh])
    }

    fn build_60_40_portfolio_unbalanced(
        is_buy_only: bool,
        is_low_price: bool,
        use_all_budget: bool,
    ) -> (Problem, Vec<AssetId>) {
        let budget = dec!(10.4);
        let vwce = id("VWCE");
        let aggh = id("AGGH");

        let (vwce_shares, vwce_price) = if is_low_price {
            (dec!(60), dec!(1.06))
        } else {
            (dec!(6), dec!(10.6))
        };

        let assets = BTreeMap::from([
            (
                vwce.clone(),
                ProblemAsset {
                    id: vwce.clone(),
                    shares: vwce_shares,
                    price: vwce_price,
                    target_weight: dec!(0.6),
                    is_whole_shares: true,
                    fees: None,
                    sell_eligible: true,
                },
            ),
            (
                aggh.clone(),
                ProblemAsset {
                    id: aggh.clone(),
                    shares: dec!(20),
                    price: dec!(1.3),
                    target_weight: dec!(0.4),
                    is_whole_shares: true,
                    fees: None,
                    sell_eligible: true,
                },
            ),
        ]);

        let current_pfolio_amount = assets
            .values()
            .map(|a| (a.shares * a.price).round_dp(AMOUNT_DECIMALS))
            .sum();

        let options = ProblemOptions {
            pfolio_ccy: "eur".into(),
            current_pfolio_amount,
            assets,
            budget,
            fees: TransactionFees::default(),
            use_all_budget,
            selling_band: (!is_buy_only).then_some(Decimal::ZERO),
        };

        (Problem::new(options), vec![vwce, aggh])
    }

    /// Build an open, empty asset with the given price and target amount.
    fn open_asset(symbol: &str, price: Decimal, whole: bool, target_weight: Decimal) -> Asset {
        Asset::new(
            ProblemAsset {
                id: id(symbol),
                shares: Decimal::ZERO,
                price,
                target_weight,
                is_whole_shares: whole,
                fees: None,
                sell_eligible: true,
            },
            Decimal::ZERO,
            dec!(100),
        )
    }

    /// GIVEN two open assets and a cap of zero allocation steps
    /// WHEN the budget is allocated
    /// THEN the loop stops at once, nothing is allocated and every open asset
    /// is closed as fully allocated instead of staying open.
    #[test_log::test]
    fn it_closes_open_assets_at_the_step_cap() {
        let mut assets = BTreeMap::from([
            (id("A"), open_asset("A", dec!(1), false, dec!(0.5))),
            (id("B"), open_asset("B", dec!(1), false, dec!(0.5))),
        ]);
        let mut budget_left = dec!(100);

        Problem::allocate_budget_capped(
            &mut assets,
            &mut budget_left,
            &TransactionFees::default(),
            0,
        );

        assert_eq!(budget_left, dec!(100));
        for asset in assets.values() {
            assert_eq!(asset.state, SolutionState::FullyAllocated);
            assert_eq!(asset.shares, Decimal::ZERO);
        }
    }

    /// GIVEN a fractional asset whose remaining gap (0.0001) buys less than one
    /// 8-decimal share at its price (50000), and a whole-unit asset in the same
    /// situation
    /// WHEN fully allocated assets are checked
    /// THEN the fractional asset is closed as fully allocated while the
    /// whole-unit asset stays open for the tie-breaker.
    #[test_log::test]
    fn it_closes_fractional_asset_with_gap_below_one_share() {
        let mut fractional = open_asset("F", dec!(50000), false, dec!(0.5));
        fractional.target_amount = dec!(0.0001);
        let mut whole = open_asset("W", dec!(0.00001), true, dec!(0.5));
        whole.target_amount = dec!(0.0001);
        let mut open = vec![&mut fractional, &mut whole];

        let freed =
            check_fully_allocated_assets(&mut open, &dec!(100), &TransactionFees::default());

        assert_eq!(freed, Decimal::ZERO);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, id("W"));
        assert_eq!(fractional.state, SolutionState::FullyAllocated);
        assert_eq!(whole.state, SolutionState::Open);
    }

    /// GIVEN the 3-asset portfolio that used to loop for tens of thousands of
    /// steps (whole-unit TINY sold, fractional OTHER and BIG bought)
    /// WHEN it is solved
    /// THEN it terminates with the exact allocation and 0.0002 of cash left.
    #[test_log::test]
    fn it_terminates_when_a_fractional_gap_is_below_one_share() {
        let asset = |symbol: &str, shares, price, weight, whole| {
            (
                id(symbol),
                ProblemAsset {
                    id: id(symbol),
                    shares,
                    price,
                    target_weight: weight,
                    is_whole_shares: whole,
                    fees: None,
                    sell_eligible: true,
                },
            )
        };
        let problem = Problem::new(ProblemOptions {
            pfolio_ccy: "eur".into(),
            current_pfolio_amount: dec!(1048213.77),
            assets: BTreeMap::from([
                asset("TINY", dec!(1), dec!(48213.77), dec!(0), true),
                asset("OTHER", dec!(0), dec!(10), dec!(0.000163), false),
                asset("BIG", dec!(20), dec!(50000), dec!(0.999837), false),
            ]),
            budget: Decimal::ZERO,
            fees: TransactionFees::default(),
            use_all_budget: false,
            selling_band: Some(Decimal::ZERO),
        });

        let solution = problem.solve();

        assert_eq!(solution.assets[&id("TINY")].shares, Decimal::ZERO);
        assert_eq!(solution.assets[&id("OTHER")].shares, dec!(17.08588445));
        assert_eq!(solution.assets[&id("BIG")].shares, dec!(20.96085822));
        assert_eq!(solution.budget_left, dec!(0.0002));
    }
}
