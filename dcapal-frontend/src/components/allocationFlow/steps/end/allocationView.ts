import { assetKey } from "@/compute/advancedInput";
import { ACLASS, type PortfolioAsset } from "@/state/portfolioDomain";
import type {
  AdvancedResult,
  AssetAction,
  AssetResult,
  AssetStatus,
  ReasonCode,
} from "@/compute/types";

/** Name of the synthetic card that shows cash left after the allocation. */
export const UNALLOCATED_CASH = "Unallocated cash";

/** Buy dropped for its fee impact, as shown on a card. */
export interface FeeRejectedBuy {
  quantity: number;
  amount: number;
  fee: number;
  /** Percent. */
  feeImpact: number;
}

/** View model of one allocation card. `qty` is -1 for rows without a quantity. */
export interface AllocationCard {
  symbol: string;
  name: string;
  aclass: number;
  qty: number;
  /**
   * Quantity Update writes to the portfolio, or null when the asset is left
   * untouched. For the cash position it includes the unallocated cash.
   */
  updatedQty: number | null;
  oldQty: number;
  price: number;
  amount: number;
  oldAmount: number;
  /** Percent. */
  weight: number;
  /** Percent. */
  oldWeight: number;
  /** Percent. */
  targetWeight: number;
  /** Signed: positive buys, negative sells. */
  tradeQty: number;
  /** Null for a sale, whose fee the optimizer does not estimate. */
  fee: number | null;
  /** Percent. Null for a sale. */
  feeImpact: number | null;
  action: AssetAction | null;
  status: AssetStatus;
  reasonCodes: ReasonCode[];
  feeRejected: FeeRejectedBuy | null;
}

/** Rounds a share quantity to the 8 decimals the optimizer works with. */
const roundQuantity = (quantity: number) => Math.round(quantity * 1e8) / 1e8;

/**
 * Joins the portfolio assets with the optimizer result into card view models.
 * Cash left over is added to the portfolio's cash position when it has one, and
 * is otherwise appended as a synthetic "Unallocated cash" card. Assets absent
 * from the result keep their current values and a null action.
 */
export const buildCards = (
  assets: Record<string, PortfolioAsset>,
  result: AdvancedResult,
  quoteCcy: string
): AllocationCard[] => {
  const rows = new Map<string, AssetResult>(
    result.assets.map((r) => [assetKey(r.id.provider, r.id.symbol), r])
  );
  const { unallocatedCash, projectedValue } = result.totals;
  const hasCashPosition = quoteCcy in assets;
  const weightOf = (amount: number) =>
    projectedValue > 0 ? (100 * amount) / projectedValue : 0;

  const cards: AllocationCard[] = Object.values(assets).map((a) => {
    const row = rows.get(assetKey(a.provider, a.symbol));
    const isCash = hasCashPosition && a.symbol === quoteCcy;
    const base = {
      symbol: a.symbol,
      name: a.name,
      aclass: a.aclass,
      oldQty: a.qty,
      price: a.price,
      oldAmount: a.amount,
      oldWeight: a.weight,
      targetWeight: a.targetWeight,
    };

    if (!row) {
      return {
        ...base,
        qty: -1,
        updatedQty: null,
        amount: a.amount,
        weight: a.weight,
        tradeQty: 0,
        fee: 0,
        feeImpact: 0,
        action: null,
        status: "ok",
        reasonCodes: [],
        feeRejected: null,
      };
    }

    // Rounding of share quantities can leave the cash a hair below zero
    const amount = isCash
      ? Math.max(0, row.proposedValue + unallocatedCash)
      : row.proposedValue;
    const rejected = row.feeRejectedAllocation;
    const cashQty = Math.max(
      0,
      a.price > 0
        ? roundQuantity(row.proposedQuantity + unallocatedCash / a.price)
        : row.proposedQuantity
    );

    // Sales carry no optimizer fee, so the broker's fee on a sale is unknown
    const isSell = row.tradeQuantity < 0;

    return {
      ...base,
      oldQty: row.currentQuantity,
      oldAmount: row.currentValue,
      oldWeight: row.currentWeight,
      targetWeight: row.targetWeight,
      qty: isCash ? -1 : row.proposedQuantity,
      updatedQty: isCash
        ? cashQty !== row.currentQuantity
          ? cashQty
          : null
        : row.action === "buy" || row.action === "sell"
          ? row.proposedQuantity
          : null,
      amount,
      weight: isCash ? weightOf(amount) : row.proposedWeight,
      tradeQty: row.tradeQuantity,
      fee: isSell ? null : row.fee,
      feeImpact: isSell ? null : row.feeImpact * 100,
      action: row.action,
      status: row.status,
      reasonCodes: row.reasonCodes,
      feeRejected: rejected
        ? {
            quantity: rejected.quantity,
            amount: rejected.value,
            fee: rejected.fee,
            feeImpact:
              rejected.value > 0 ? (rejected.fee / rejected.value) * 100 : 0,
          }
        : null,
    };
  });

  if (unallocatedCash > 0 && !hasCashPosition) {
    cards.push({
      symbol: quoteCcy,
      name: UNALLOCATED_CASH,
      aclass: ACLASS.CURRENCY,
      qty: -1,
      updatedQty: null,
      oldQty: 0,
      price: 0,
      amount: unallocatedCash,
      oldAmount: 0,
      weight: weightOf(unallocatedCash),
      oldWeight: 0,
      targetWeight: 0,
      tradeQty: 0,
      fee: 0,
      feeImpact: 0,
      action: null,
      status: "ok",
      reasonCodes: [],
      feeRejected: null,
    });
  }

  return cards;
};

/** Cards whose quantity changes, which Update writes back to the portfolio. */
export const tradedCards = (cards: AllocationCard[]): AllocationCard[] =>
  cards.filter((c) => c.updatedQty != null);
