//! Wire input of the advanced allocation optimizer.
//!
//! Conventions: weights (`targetWeight`, `relativeTarget`, class target
//! weights) are percentages in `[0, 100]`. Rates (`maxFeeImpact`, `feeRate`)
//! are fractions in `[0, 1]`. Money and quantities are plain numbers.

use serde::{Deserialize, Serialize};

use crate::optimize::AssetId;

/// Version of the wire contract accepted by [`AdvancedInput`].
pub const CONTRACT_VERSION: u32 = 1;

/// Everything the optimizer needs to recommend an allocation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdvancedInput {
    /// Must equal [`CONTRACT_VERSION`].
    pub version: u32,
    /// Cash to invest. Zero or positive.
    pub budget: f64,
    /// Currency of the budget and of every asset price.
    pub currency: String,
    /// When true the optimizer never decreases a quantity.
    pub buy_only: bool,
    /// When true, leftover budget is pushed into assets even beyond their targets.
    #[serde(default)]
    pub use_all_budget: bool,
    /// Portfolio-wide transaction fee policy. Absent means no fees.
    #[serde(default)]
    pub fees: Option<FeePolicy>,
    /// How the target weights of `assets` are specified.
    pub targets: TargetMode,
    pub assets: Vec<AssetInput>,
    /// Portfolio-wide drift band, in percentage points of the projected
    /// portfolio value, in `[0, 100]`. With `buyOnly: false`, only assets above
    /// their target by more than the band are sold; `0` sells every eligible
    /// over-allocated asset. Absent (or null) disables selling, so the result is
    /// the same as the buy-only one. Out-of-range values are rejected with
    /// `invalidDriftBand`, even in buy-only.
    #[serde(default)]
    pub drift_band: Option<f64>,
}

/// Whether target weights are given per asset or derived from Asset Class targets.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TargetMode {
    /// Every asset carries its own `targetWeight`; they must sum to 100.
    Absolute,
    /// Asset Classes carry a target weight and every asset a `relativeTarget`
    /// inside its class. The optimizer derives the absolute weight of an asset
    /// as `classTarget * relativeTarget / 100`.
    #[serde(rename_all = "camelCase")]
    Strategic { class_targets: Vec<ClassTarget> },
}

/// Target weight of an Asset Class, in percent.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassTarget {
    pub asset_class: String,
    pub target_weight: f64,
}

/// A fee policy: a fee structure and the maximum acceptable fee impact.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeePolicy {
    /// Maximum acceptable fee impact (fee / trade value), in `[0, 1]`.
    /// Absent means unlimited.
    #[serde(default)]
    pub max_fee_impact: Option<f64>,
    #[serde(default)]
    pub fee_structure: FeeStructureInput,
}

/// Shape of the transaction fee.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FeeStructureInput {
    #[default]
    ZeroFee,
    /// A flat fee per trade.
    #[serde(rename_all = "camelCase")]
    Fixed {
        #[serde(default)]
        fee_amount: Option<f64>,
    },
    /// `feeRate * trade value`, clamped to `[minFee, maxFee]` when provided.
    #[serde(rename_all = "camelCase")]
    Variable {
        #[serde(default)]
        min_fee: Option<f64>,
        #[serde(default)]
        max_fee: Option<f64>,
        #[serde(default)]
        fee_rate: Option<f64>,
    },
}

/// Asset fee override: how an asset's fees relate to the portfolio fee policy.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum AssetFeeOverride {
    /// Use the portfolio fee policy.
    #[default]
    Inherit,
    /// Trades of this asset are free, whatever the portfolio fee policy says.
    Zero,
    /// Use this policy instead of the portfolio one.
    #[serde(rename_all = "camelCase")]
    Explicit {
        #[serde(default)]
        max_fee_impact: Option<f64>,
        #[serde(default)]
        fee_structure: FeeStructureInput,
    },
}

/// Quantity granularity of an asset. Resolving a class default (`unknown`) is
/// the caller's job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnitRule {
    /// Trades are whole units. Existing fractional holdings are preserved.
    WholeOnly,
    /// Trades may be fractional.
    Fractional,
    /// The investor explicitly asked for fractional trades although the asset
    /// class defaults to whole units. Behaves as `fractional`.
    ForceFractional,
}

impl UnitRule {
    /// Whether trades of this asset must be whole units.
    pub fn is_whole_only(self) -> bool {
        matches!(self, UnitRule::WholeOnly)
    }
}

/// A held (or desired) asset with its price, unit rule and target.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetInput {
    pub id: AssetId,
    /// Quantity currently held. Zero or positive.
    pub quantity: f64,
    /// Unit price in the input currency. Positive.
    pub price: f64,
    pub unit: UnitRule,
    #[serde(default)]
    pub fees: AssetFeeOverride,
    /// Asset Class. Required with strategic targets.
    #[serde(default)]
    pub asset_class: Option<String>,
    /// Absolute target weight in percent. Required with absolute targets.
    #[serde(default)]
    pub target_weight: Option<f64>,
    /// Weight inside the Asset Class in percent. Required with strategic targets.
    #[serde(default)]
    pub relative_target: Option<f64>,
    /// Whether the asset may be sold. Defaults to true when omitted. Only
    /// matters when selling is on (`buyOnly: false` with a `driftBand`).
    #[serde(default = "default_sell_eligible")]
    pub sell_eligible: bool,
}

/// Default of [`AssetInput::sell_eligible`].
fn default_sell_eligible() -> bool {
    true
}
