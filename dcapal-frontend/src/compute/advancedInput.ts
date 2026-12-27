import {
  type PortfolioAsset,
  type PortfolioFees,
  feeTypeToString,
  isWholeShares,
} from "@/state/portfolioDomain";
import type {
  AdvancedInput,
  AssetFeeOverride,
  AssetInput,
  ClassTarget,
  FeePolicy,
  FeeStructure,
  UnitRule,
} from "./types";

/**
 * Strategic allocation data for a portfolio: Asset Class targets plus, for each
 * asset (keyed like the portfolio's assets), its class and its weight within
 * that class. The optimizer derives the absolute weights from them.
 */
export interface StrategicTargets {
  classTargets: ClassTarget[];
  /** Keyed by `assetKey(provider, symbol)`. */
  assets: Record<string, { assetClass: string; relativeTarget: number }>;
}

/** Identity of an asset as a map key: provider and symbol, like the optimizer's `AssetId`. */
export const assetKey = (provider: string, symbol: string) =>
  `${provider}\u0000${symbol}`;

export interface BuildAdvancedInputParams {
  budget: number;
  /** Portfolio quote currency. */
  currency: string;
  assets: Record<string, PortfolioAsset>;
  /** Portfolio-wide fees, as stored (percent values). */
  fees: PortfolioFees | undefined;
  /** Never sell: the "tax efficient" / add-money operation. */
  buyOnly: boolean;
  useAllBudget: boolean;
  /**
   * Drift band in percentage points. Only used when not buy-only; absent or
   * null disables selling.
   */
  driftBand?: number | null;
  /** Whether whole-unit asset classes must be traded in whole units. */
  useWholeShares: boolean;
  /** Absent means plain absolute targets, as stored on each asset. */
  strategic?: StrategicTargets;
}

const percentToFraction = (value: number | null | undefined) =>
  value == null ? undefined : value / 100;

/** Copy of `obj` without the properties whose value is `undefined`. */
const omitUndefined = <T extends object>(obj: T): T =>
  Object.fromEntries(
    Object.entries(obj).filter(([, v]) => v !== undefined)
  ) as T;

/** Converts stored fees (percentages, nullable) to the contract fee structure. */
const toFeeStructure = (
  fees: NonNullable<PortfolioFees>
): FeeStructure | undefined => {
  const s = fees.feeStructure;
  switch (feeTypeToString(s.type)) {
    case "zeroFee":
      return { type: "zeroFee" };
    case "fixed":
      return omitUndefined({
        type: "fixed" as const,
        feeAmount: s.feeAmount ?? undefined,
      });
    case "variable":
      return omitUndefined({
        type: "variable" as const,
        minFee: s.minFee ?? undefined,
        maxFee: s.maxFee ?? undefined,
        feeRate: percentToFraction(s.feeRate),
      });
    default:
      return undefined;
  }
};

/** Converts the portfolio fees to the contract policy; `undefined` when unusable. */
export const toFeePolicy = (
  fees: PortfolioFees | undefined
): FeePolicy | undefined => {
  if (!fees) return undefined;

  const feeStructure = toFeeStructure(fees);
  if (!feeStructure) return undefined;

  return omitUndefined({
    maxFeeImpact: percentToFraction(fees.maxFeeImpact),
    feeStructure,
  });
};

/** Converts the stored fees of an asset to its fee override of the portfolio policy. */
const toAssetFeeOverride = (
  fees: PortfolioFees | undefined
): AssetFeeOverride => {
  if (!fees) return { mode: "inherit" };

  const feeStructure = toFeeStructure(fees);
  if (!feeStructure) return { mode: "inherit" };
  if (feeStructure.type === "zeroFee") return { mode: "zero" };

  return omitUndefined({
    mode: "explicit" as const,
    maxFeeImpact: percentToFraction(fees.maxFeeImpact),
    feeStructure,
  });
};

const toUnitRule = (aclass: number, useWholeShares: boolean): UnitRule =>
  useWholeShares && isWholeShares(aclass) ? "wholeOnly" : "fractional";

/**
 * Builds the optimizer's advanced input from portfolio store data. Emits
 * absolute targets unless `strategic` is given, in which case the assets carry
 * their class and relative weight and the optimizer derives absolute weights.
 */
export const buildAdvancedInput = ({
  budget,
  currency,
  assets,
  fees,
  buyOnly,
  useAllBudget,
  driftBand,
  useWholeShares,
  strategic,
}: BuildAdvancedInputParams): AdvancedInput => {
  const inputAssets: AssetInput[] = Object.values(assets).map((a) => {
    // The cash position (the asset named like the quote currency) moves
    // without broker fees and in any amount
    const isCash = a.symbol === currency;
    const base: AssetInput = {
      id: { provider: a.provider, symbol: a.symbol },
      quantity: a.qty,
      price: a.price,
      unit: isCash ? "fractional" : toUnitRule(a.aclass, useWholeShares),
      fees: isCash ? { mode: "zero" } : toAssetFeeOverride(a.fees),
    };

    if (!strategic) return { ...base, targetWeight: a.targetWeight };

    const s = strategic.assets[assetKey(a.provider, a.symbol)];
    if (!s) {
      throw new Error(
        `Missing strategic target for asset ${a.provider}/${a.symbol}`
      );
    }
    return {
      ...base,
      assetClass: s.assetClass,
      relativeTarget: s.relativeTarget,
    };
  });

  const feePolicy = toFeePolicy(fees);

  return omitUndefined({
    version: 1 as const,
    budget,
    currency,
    buyOnly,
    useAllBudget,
    driftBand: driftBand ?? undefined,
    fees: feePolicy,
    targets: strategic
      ? { type: "strategic" as const, classTargets: strategic.classTargets }
      : { type: "absolute" as const },
    assets: inputAssets,
  });
};
