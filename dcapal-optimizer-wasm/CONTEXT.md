# DcaPal Optimizer

DcaPal Optimizer calculates allocation recommendations from a portfolio's current holdings, target weights, investment budget, unit rules, and transaction fee policies. It can recommend buying and, when buy-only mode is off, selling existing holdings; it never executes trades or owns portfolio data.

## Allocation language

**Projected portfolio value**:
The current portfolio value plus the investment budget used as the basis for target weights in an allocation recommendation. Unallocated cash remains part of the projected value.
_Avoid_: Portfolio amount, post-trade balance

**Allocation feasibility**:
The ability to produce a recommendation within the active hard rules while moving holdings towards their target weights. A recommendation can leave cash unallocated, remain slightly away from target weights because of unit prices, unit rules, or fee limits, or exceed a target weight when the investor chooses to use all the budget.
_Avoid_: Exact rebalancing, guaranteed full allocation

**Suggested investment amount**:
An estimate of new money that would reduce the portfolio's most-weighted asset above its target weight to that target weight, based on current holdings and target weights. It is zero when no asset is above target, and otherwise is a planning suggestion, not a required contribution or an executed trade.
_Avoid_: Required investment, guaranteed minimum

## Contract language

**Allocation recommendation**:
The typed result of one optimizer run: an overall status, global errors, one row per asset, and totals. It is a recommendation only; the optimizer never executes trades.
_Avoid_: Solution, plan

**Recommendation status**:
`solved` (trades recommended, nothing blocked), `partial` (at least one asset is blocked, the other rows are still valid), `noOp` (valid input, nothing to trade, nothing blocked) or `invalidInput` (a blocking input error, no rows computed).

**No-op reason**:
Why a `noOp` recommendation trades nothing. `noOpReason` is `onTarget` only when every row's proposed weight is within 0.01 percentage points of its target; otherwise it is `salesHeld` when a row is held back by the drift band or by its sell eligibility (`withinDriftBand` or `sellNotEligible`), and `budgetTooSmall` for the rest: the budget and the other settings (unit rules, fees, buy-only) leave the portfolio off target, whether or not cash is left. The rows' reason codes say which setting held an asset back.

**Blocked asset**:
An asset that needs a trade the unit rule or fee policy prevents: a whole-unit asset priced above the cash available to it, or a purchase whose fee impact is too high. An over-allocated asset left as it is (above target with selling off, within the drift band, not sellable, or a whole-unit asset whose excess is smaller than one unit) is not blocked: it is a hold with an informational reason code. Every reason is reported, never silently dropped.
_Avoid_: Skipped asset

**Absolute targets**:
Every asset carries its own target weight; the weights sum to 100%.

**Strategic targets**:
Asset Classes carry a target weight and every asset carries a weight inside its class. The optimizer derives each asset's absolute target as class target x relative weight / 100. Both levels must sum to exactly 100% (within a small tolerance for rounding noise), and a class with a positive target and no assets is a blocking input error.

**Precision**:
Target weights are exact to 4 decimals of a percent (6 decimals as a fraction). A positive weight that would round to zero is rejected with `targetWeightTooSmall`, never rounded to zero, because a zero target liquidates the asset in buy-and-sell. Prices keep 10 decimals (smallest supported price 1e-10; one that rounds to zero is `invalidPrice`), amounts (budget, values, fees) 4 decimals, and share quantities 8. Weight totals are accepted within 0.005 percentage points of 100 and rescaled to exactly 100. The allocation loop stops at 10,000 rounds as a safety net, closing the assets still open.

**Buy-only** and **buy-and-sell**:
Settings of one optimizer, not separate modes. Buy-only never decreases a quantity. Buy-and-sell may sell over-allocated assets beyond the drift band (under the same unit rules as buys, with no sell fee), and the gross sale proceeds fund buys. Without a drift band nothing is sold, as in buy-only. Product names for these choices live in the frontend, not here.

**Drift band**:
How far above its target an asset may be before it is sold, in percentage points of the projected portfolio value. Portfolio-wide and nullable. `0` sells every eligible over-allocated asset; null disables selling.
_Avoid_: Threshold, tolerance

**Seller**:
An asset that is sellable, above its target by more than the drift band, and therefore sold down to its target (a zero-target seller is sold whole). Sellers are ranked by value drift, then by (provider, symbol), and are never purchase candidates. A whole-unit seller still beyond the band after its sale (only whole units can be sold) is reported with `sellUnitTooLarge`, or with `remainderBelowOneUnit` when its target is zero and less than one unit is left; fractional assets get neither.
_Avoid_: Overweight asset (an overweight asset within the band is not a seller)

**Purchase budget**:
The cash available to buy: the investment budget plus the gross sale proceeds. It is spent on buys or left as unallocated cash, and never changes the projected portfolio value.
_Avoid_: Net proceeds

**Residual drift**:
How far an asset ends from its target weight after the recommendation: proposed weight minus target weight, signed, in percentage points.

**Unit rule**:
`wholeOnly` (trades are whole units; existing fractional holdings are preserved), `fractional`, or `forceFractional` (the investor overrides a whole-unit class default; behaves as `fractional`). Resolving an unknown rule from the Asset Class is the caller's job.

**Deterministic ordering**:
Assets are ordered by (provider, symbol) everywhere. Ties are broken by that order, so the same portfolio gives the same recommendation whatever the order it was supplied in.

## Fee language

**Fee impact**:
The estimated transaction fee divided by the amount allocated to an asset (buys only: sales carry no fee). The optimizer compares it with the maximum fee impact in the applicable transaction fee policy before accepting an allocation.
_Avoid_: Fee rate, fee amount

**Asset fee override**:
How an asset's fees relate to the portfolio fee policy: `inherit` it, `zero` it (free trades regardless of the policy), or `explicit` (the asset's own policy). Fees are reported for each trade but are not reserved out of the budget.

**Fee-rejected allocation**:
A candidate allocation that is excluded because its fee impact exceeds the accepted maximum. It shows the candidate holdings and estimated fee so the investor can understand the trade-off. The solver calls it a theoretical allocation.
_Avoid_: Rejected transaction
