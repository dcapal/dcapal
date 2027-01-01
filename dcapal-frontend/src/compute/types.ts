/**
 * Wire types of the optimizer WASM boundary.
 *
 * Conventions mirror the Rust contract (`dcapal-optimizer-wasm`,
 * `contract/{input,output}.rs`): weights are percentages in [0, 100], rates
 * (`maxFeeImpact`, `feeRate`, `feeImpact`) are fractions in [0, 1].
 */

/** Input of the Analyze problem, which keeps its legacy snake_case shape. */
export interface AnalyzeAsset {
  symbol?: string;
  target_weight?: number;
  shares?: number;
  price?: number;
  is_whole_shares?: boolean;
  current_amount?: number;
}

export type AnalyzeRequest = Record<string, AnalyzeAsset>;

/** Suggested amount to invest, or null when it cannot be computed. */
export type AnalyzeSolution = number | null;

/** Identity of an asset: the provider that lists it and its symbol. */
export interface AssetId {
  provider: string;
  symbol: string;
}

/** How whole units of an asset can be traded. */
export type UnitRule = "wholeOnly" | "fractional" | "forceFractional";

export type FeeStructure =
  | { type: "zeroFee" }
  | { type: "fixed"; feeAmount?: number }
  | { type: "variable"; minFee?: number; maxFee?: number; feeRate?: number };

/** Portfolio-wide fee policy. `maxFeeImpact` is a fraction. */
export interface FeePolicy {
  maxFeeImpact?: number;
  feeStructure?: FeeStructure;
}

/** Asset fee override: how an asset's fees relate to the portfolio fee policy. */
export type AssetFeeOverride =
  | { mode: "inherit" }
  | { mode: "zero" }
  | {
      mode: "explicit";
      maxFeeImpact?: number;
      feeStructure?: FeeStructure;
    };

export interface ClassTarget {
  assetClass: string;
  /** Percent in [0, 100]. */
  targetWeight: number;
}

/** Whether target weights are given per asset or derived from Asset Class targets. */
export type TargetMode =
  { type: "absolute" } | { type: "strategic"; classTargets: ClassTarget[] };

export interface AssetInput {
  id: AssetId;
  quantity: number;
  /** Strictly positive. */
  price: number;
  unit: UnitRule;
  fees?: AssetFeeOverride;
  assetClass?: string;
  /** Absolute target, percent. Used with `targets.type === "absolute"`. */
  targetWeight?: number;
  /** Weight within the asset class, percent. Used with strategic targets. */
  relativeTarget?: number;
  /** Whether the asset may be sold. Defaults to true when omitted. */
  sellEligible?: boolean;
}

/** Input of the advanced (buy-only / buy-and-sell) allocation problem. */
export interface AdvancedInput {
  version: 1;
  budget: number;
  currency: string;
  buyOnly: boolean;
  useAllBudget?: boolean;
  /**
   * Portfolio-wide drift band, in percentage points of the projected portfolio
   * value (`[0, 100]`). With `buyOnly: false`, only assets above their target
   * by more than the band are sold; `0` sells every eligible over-allocated
   * asset. Absent disables selling.
   */
  driftBand?: number;
  fees?: FeePolicy;
  targets: TargetMode;
  assets: AssetInput[];
}

export type ResultStatus = "solved" | "partial" | "noOp" | "invalidInput";
export type AssetAction = "buy" | "sell" | "hold" | "blocked";
export type AssetStatus = "ok" | "blocked";

/** Why a recommendation differs from what the target weight alone asks for. */
export type ReasonCode =
  | "priceTooHigh"
  | "feeImpactTooHigh"
  | "sellUnitTooLarge"
  | "remainderBelowOneUnit"
  | "aboveTarget"
  | "withinDriftBand"
  | "sellNotEligible";

/** A buy dropped because of its fee impact, relative to the current holding. */
export interface FeeRejectedAllocation {
  quantity: number;
  value: number;
  fee: number;
}

export interface AssetResult {
  id: AssetId;
  currentQuantity: number;
  proposedQuantity: number;
  currentValue: number;
  proposedValue: number;
  /** Percent of the current portfolio value. */
  currentWeight: number;
  /** Percent of the projected portfolio value. */
  proposedWeight: number;
  /** Absolute target, percent. */
  targetWeight: number;
  /** Signed: positive buys, negative sells. */
  tradeQuantity: number;
  /** Signed: positive buys, negative sells. */
  tradeValue: number;
  fee: number;
  /** Fraction of the traded value. */
  feeImpact: number;
  /** Signed percentage points left from the target: `proposedWeight - targetWeight`. */
  residualDrift: number;
  action: AssetAction;
  status: AssetStatus;
  reasonCodes: ReasonCode[];
  feeRejectedAllocation?: FeeRejectedAllocation;
}

/**
 * Codes the frontend reacts to. `targetWeightTooSmall` is reported when a
 * positive target weight rounds to zero at the optimizer's weight precision.
 */
export type ErrorCode = "targetWeightTooSmall" | (string & {});

/** Blocking input problem reported by the optimizer. */
export interface ContractError {
  code: ErrorCode;
  message: string;
  assetId?: AssetId;
  assetClass?: string;
}

/** Portfolio-level totals of a recommendation. */
export interface AllocationTotals {
  projectedValue: number;
  allocatedBudget: number;
  unallocatedCash: number;
  totalFees: number;
  saleProceeds: number;
  /** Cash available to buy: the budget plus the gross sale proceeds. */
  purchaseBudget: number;
}

/** Typed allocation recommendation. Rows are ordered by (provider, symbol). */
export interface AdvancedResult {
  version: 1;
  status: ResultStatus;
  currency: string;
  errors: ContractError[];
  /** Why nothing is traded; present only when `status` is `noOp`. */
  noOpReason?: "onTarget" | "salesHeld" | "budgetTooSmall";
  assets: AssetResult[];
  totals: AllocationTotals;
}

const RESULT_STATUSES: readonly string[] = [
  "solved",
  "partial",
  "noOp",
  "invalidInput",
];

const isPlainObject = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === "object" && !Array.isArray(value);

export const isAnalyzeRequest = (assets: unknown): assets is AnalyzeRequest =>
  isPlainObject(assets);

/** Shallow structural check of a request, before it crosses the WASM boundary. */
export const isAdvancedInput = (input: unknown): input is AdvancedInput => {
  if (!isPlainObject(input)) return false;

  return (
    input.version === 1 &&
    typeof input.budget === "number" &&
    typeof input.currency === "string" &&
    typeof input.buyOnly === "boolean" &&
    isPlainObject(input.targets) &&
    typeof input.targets.type === "string" &&
    Array.isArray(input.assets)
  );
};

/** Shallow structural check of a result coming back from the WASM boundary. */
export const isAdvancedResult = (value: unknown): value is AdvancedResult => {
  if (!isPlainObject(value)) return false;

  return (
    value.version === 1 &&
    typeof value.status === "string" &&
    RESULT_STATUSES.includes(value.status) &&
    typeof value.currency === "string" &&
    Array.isArray(value.errors) &&
    Array.isArray(value.assets) &&
    isPlainObject(value.totals) &&
    typeof value.totals.unallocatedCash === "number"
  );
};
