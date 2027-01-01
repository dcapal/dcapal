pub mod advanced;
mod selling;
pub mod suggestions;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::AMOUNT_DECIMALS;

/// Stable identity of an asset: the market data provider and the symbol within
/// it. The derived ordering is by provider and then symbol, and is the order
/// used everywhere the optimizer iterates over assets.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AssetId {
    pub provider: String,
    pub symbol: String,
}

/// Machine-readable explanation of why a recommendation for an asset differs
/// from what its target weight alone would ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReasonCode {
    /// A whole-unit asset costs more than the budget available to it.
    PriceTooHigh,
    /// The fee impact of the candidate buy exceeds the accepted maximum.
    FeeImpactTooHigh,
    /// A whole-unit asset with a positive target is still above target by more
    /// than the drift band after the sale, because only whole units can be
    /// sold: what is left above target is less than one unit.
    SellUnitTooLarge,
    /// A whole-unit asset with a zero target is left holding less than one
    /// unit that cannot be sold, while still being beyond the drift band.
    RemainderBelowOneUnit,
    /// Selling is off (buy-only or no drift band): the asset is above its
    /// target weight and is left untouched.
    AboveTarget,
    /// Selling is on, but the asset is above target by no more than the drift
    /// band, so it is left untouched.
    WithinDriftBand,
    /// Selling is on and the asset is beyond the drift band, but the caller
    /// marked it as not sellable, so it is left untouched.
    SellNotEligible,
}

impl ReasonCode {
    /// Whether the reason blocks the asset. The other reasons are
    /// informational: they explain why an over-allocated asset stays above its
    /// target.
    pub fn is_blocking(self) -> bool {
        matches!(
            self,
            ReasonCode::PriceTooHigh | ReasonCode::FeeImpactTooHigh
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionFees {
    #[serde(
        with = "rust_decimal::serde::float",
        default = "TransactionFees::default_max_fee_impact"
    )]
    /// Maximum acceptable fee impact (as a rate, in [0..1] range)
    pub max_fee_impact: Decimal,
    #[serde(default)]
    pub fee_structure: FeeStructure,
}

impl Default for TransactionFees {
    fn default() -> Self {
        Self {
            max_fee_impact: Self::default_max_fee_impact(),
            fee_structure: Default::default(),
        }
    }
}

impl TransactionFees {
    pub fn default_max_fee_impact() -> Decimal {
        Decimal::MAX
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum FeeStructure {
    Fixed(FeeStructureFixed),
    Variable(FeeStructureVariable),
}

impl FeeStructure {
    pub fn compute_fee(&self, amount: &Decimal) -> Decimal {
        match self {
            FeeStructure::Fixed(fee) => {
                if *amount > Decimal::ZERO {
                    fee.fee_amount
                } else {
                    Decimal::ZERO
                }
            }
            FeeStructure::Variable(fee) => fee.compute_fee(amount),
        }
    }
}

impl Default for FeeStructure {
    fn default() -> Self {
        FeeStructure::Fixed(FeeStructureFixed {
            fee_amount: Decimal::ZERO,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeeStructureFixed {
    #[serde(with = "rust_decimal::serde::float")]
    pub fee_amount: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeeStructureVariable {
    #[serde(with = "rust_decimal::serde::float_option")]
    pub min_fee: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::float_option")]
    pub max_fee: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::float")]
    pub fee_rate: Decimal,
}

impl FeeStructureVariable {
    pub fn compute_fee(&self, amount: &Decimal) -> Decimal {
        (self.fee_rate * amount)
            .clamp(
                self.min_fee.unwrap_or(Decimal::ZERO),
                self.max_fee.unwrap_or(Decimal::MAX),
            )
            .round_dp(AMOUNT_DECIMALS)
    }
}
