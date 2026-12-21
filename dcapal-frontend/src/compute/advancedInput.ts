import {
  type PortfolioAsset,
  type PortfolioFees,
  feeTypeToString,
  isWholeShares,
} from "@/state/portfolioDomain";
import type {
  AdvancedInput,
  AssetFees,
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
  /** Keyed by `strategicAssetKey(provider, symbol)`. */
  assets: Record<string, { assetClass: string; relativeTarget: number }>;
}

/** Key of an asset in `StrategicTargets.assets`: the same id the optimizer uses. */
export const strategicAssetKey = (provider: string, symbol: string) =>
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
  /** Whether whole-unit asset classes must be traded in whole units. */
  useWholeShares: boolean;
  /** Absent means plain absolute targets, as stored on each asset. */
  strategic?: StrategicTargets;
}

const percentToFraction = (value: number | null | undefined) =>
  value == null ? undefined : value / 100;

const definedOnly = <T extends object>(obj: T): T =>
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
      return definedOnly({
        type: "fixed" as const,
        feeAmount: s.feeAmount ?? undefined,
      });
    case "variable":
      return definedOnly({
        type: "variable" as const,
        minFee: s.minFee ?? undefined,
        maxFee: s.maxFee ?? undefined,
        feeRate: percentToFraction(s.feeRate),
      });
    default:
      return undefined;
  }
};

/** Converts the portfolio fees to the contract policy; null when unusable. */
export const toFeePolicy = (
  fees: PortfolioFees | undefined
): FeePolicy | undefined => {
  if (!fees) return undefined;

  const feeStructure = toFeeStructure(fees);
  if (!feeStructure) return undefined;

  return definedOnly({
    maxFeeImpact: percentToFraction(fees.maxFeeImpact),
    feeStructure,
  });
};

const toAssetFees = (fees: PortfolioFees | undefined): AssetFees => {
  if (!fees) return { mode: "inherit" };

  const feeStructure = toFeeStructure(fees);
  if (!feeStructure) return { mode: "inherit" };
  if (feeStructure.type === "zeroFee") return { mode: "zero" };

  return definedOnly({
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
  useWholeShares,
  strategic,
}: BuildAdvancedInputParams): AdvancedInput => {
  const inputAssets: AssetInput[] = Object.values(assets).map((a) => {
    const base: AssetInput = {
      id: { provider: a.provider, symbol: a.symbol },
      quantity: a.qty,
      price: a.price,
      unit: toUnitRule(a.aclass, useWholeShares),
      fees: toAssetFees(a.fees),
    };

    if (!strategic) return { ...base, targetWeight: a.targetWeight };

    const s = strategic.assets[strategicAssetKey(a.provider, a.symbol)];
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

  return definedOnly({
    version: 1 as const,
    budget,
    currency,
    buyOnly,
    useAllBudget,
    fees: feePolicy,
    targets: strategic
      ? { type: "strategic" as const, classTargets: strategic.classTargets }
      : { type: "absolute" as const },
    assets: inputAssets,
  });
};
