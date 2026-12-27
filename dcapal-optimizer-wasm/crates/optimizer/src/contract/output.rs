//! Wire output of the advanced allocation optimizer. See [`super::input`] for
//! the unit conventions, which apply here too.

use serde::{Deserialize, Serialize};

use crate::optimize::{AssetId, ReasonCode};

/// A typed allocation recommendation. Rows are ordered by (provider, symbol).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdvancedResult {
    pub version: u32,
    pub status: ResultStatus,
    pub currency: String,
    /// Blocking problems with the input. Non-empty only when `status` is `invalidInput`.
    pub errors: Vec<ContractError>,
    /// Why nothing is traded. Present only when `status` is `noOp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_op_reason: Option<NoOpReason>,
    /// One row per input asset. Empty when the input is invalid.
    pub assets: Vec<AssetResult>,
    pub totals: AllocationTotals,
}

/// Why a valid recommendation contains no trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoOpReason {
    /// The portfolio is already on target and there is no cash left to place.
    OnTarget,
    /// The portfolio is off target and nothing is traded because over-allocated
    /// assets are held back by the drift band or by their sell eligibility
    /// (a row has `withinDriftBand` or `sellNotEligible`).
    SalesHeld,
    /// The portfolio is off target, but the budget and the other settings (unit
    /// rules, fees, buy-only) allow no trade.
    BudgetTooSmall,
}

/// Overall outcome of a recommendation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResultStatus {
    /// Trades were recommended and no asset is blocked.
    Solved,
    /// At least one asset is blocked (see its `reasonCodes`); the other rows are valid.
    Partial,
    /// Valid input, but nothing to trade and nothing blocked.
    NoOp,
    /// The input is invalid; no rows were computed.
    InvalidInput,
}

/// Portfolio-level totals of a recommendation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllocationTotals {
    /// Current portfolio value plus the budget. Unallocated cash is part of it.
    pub projected_value: f64,
    /// Gross value of all recommended buys.
    pub allocated_budget: f64,
    /// Cash left after all buys: the purchase budget minus the buys.
    pub unallocated_cash: f64,
    /// Fees of all recommended buys. Sells carry no fee. Fees are reported, not
    /// reserved from the budget.
    pub total_fees: f64,
    /// Gross value of all recommended sells (zero when selling is off).
    pub sale_proceeds: f64,
    /// Cash available to buy: the investment budget plus the gross sale proceeds.
    /// Always `allocatedBudget + unallocatedCash`.
    pub purchase_budget: f64,
}

/// What to do with an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssetAction {
    Buy,
    Sell,
    Hold,
    /// The asset needs a trade that the unit rule or fee policy prevents.
    Blocked,
}

/// Whether the row could be computed as the targets ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssetStatus {
    Ok,
    Blocked,
}

/// Recommendation for a single asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetResult {
    pub id: AssetId,
    pub current_quantity: f64,
    pub proposed_quantity: f64,
    pub current_value: f64,
    pub proposed_value: f64,
    /// Percent of the current portfolio value.
    pub current_weight: f64,
    /// Percent of the projected portfolio value.
    pub proposed_weight: f64,
    /// Absolute target weight in percent (derived from class targets if strategic).
    pub target_weight: f64,
    /// Signed quantity to trade: positive buys, negative sells.
    pub trade_quantity: f64,
    /// Signed value to trade: positive buys, negative sells.
    pub trade_value: f64,
    /// Fee of the recommended trade. Zero without a trade and for sells.
    pub fee: f64,
    /// `fee / |tradeValue|` as a fraction. Zero without a trade.
    pub fee_impact: f64,
    /// Signed distance from the target after the recommendation, in percentage
    /// points: `proposedWeight - targetWeight`. Positive means still above target.
    pub residual_drift: f64,
    pub action: AssetAction,
    pub status: AssetStatus,
    pub reason_codes: Vec<ReasonCode>,
    /// The buy that was dropped because of its fee impact, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee_rejected_allocation: Option<FeeRejectedAllocation>,
}

/// A candidate buy excluded because its fee impact exceeds the accepted maximum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeeRejectedAllocation {
    pub quantity: f64,
    pub value: f64,
    pub fee: f64,
}

/// Machine-readable input problem codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    UnsupportedVersion,
    InvalidBudget,
    InvalidCurrency,
    NoAssets,
    DuplicateAsset,
    InvalidAssetId,
    InvalidQuantity,
    InvalidPrice,
    InvalidFee,
    InvalidTargetWeight,
    /// A positive target weight is below the smallest supported one and would
    /// round to zero (4 decimals of a percent), liquidating the asset.
    TargetWeightTooSmall,
    MissingTarget,
    MissingAssetClass,
    UnknownAssetClass,
    DuplicateAssetClass,
    /// Absolute target weights do not sum to 100.
    TargetSumInvalid,
    /// Asset Class target weights do not sum to 100.
    ClassTargetSumInvalid,
    /// Relative weights of the assets of a class do not sum to 100.
    RelativeTargetSumInvalid,
    /// A class with a positive target has no assets to allocate it to.
    ClassWithoutAssets,
    NonPositiveProjectedValue,
    /// The drift band is not a finite number in `[0, 100]`.
    InvalidDriftBand,
}

/// A blocking problem with the input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<AssetId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_class: Option<String>,
}

impl ContractError {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            asset_id: None,
            asset_class: None,
        }
    }

    pub(crate) fn for_asset(mut self, id: &AssetId) -> Self {
        self.asset_id = Some(id.clone());
        self
    }

    pub(crate) fn for_class(mut self, class: &str) -> Self {
        self.asset_class = Some(class.to_string());
        self
    }
}
