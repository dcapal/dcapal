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

/** Buy dropped for its fee impact, as shown on a card (positive magnitudes). */
export interface FeeRejectedView {
  action: "buy" | "sell";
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
  fee: number;
  /** Percent. */
  feeImpact: number;
  action: AssetAction | null;
  status: AssetStatus;
  reasonCodes: ReasonCode[];
  feeRejected: FeeRejectedView | null;
}

const rowKey = (id: { provider: string; symbol: string }) =>
  `${id.provider}\u0000${id.symbol}`;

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
    result.assets.map((r) => [rowKey(r.id), r])
  );
  const { unallocatedCash, projectedValue } = result.totals;
  const hasCashPosition = quoteCcy in assets;
  const weightOf = (amount: number) =>
    projectedValue > 0 ? (100 * amount) / projectedValue : 0;

  const cards: AllocationCard[] = Object.values(assets).map((a) => {
    const row = rows.get(rowKey({ provider: a.provider, symbol: a.symbol }));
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

    const amount = row.proposedValue + (isCash ? unallocatedCash : 0);
    const rejected = row.feeRejectedAllocation;
    const rejectedValue = rejected ? Math.abs(rejected.value) : 0;

    return {
      ...base,
      oldQty: row.currentQuantity,
      oldAmount: row.currentValue,
      oldWeight: row.currentWeight,
      targetWeight: row.targetWeight,
      qty: isCash ? -1 : row.proposedQuantity,
      amount,
      weight: isCash ? weightOf(amount) : row.proposedWeight,
      tradeQty: row.tradeQuantity,
      fee: row.fee,
      feeImpact: row.feeImpact * 100,
      action: row.action,
      status: row.status,
      reasonCodes: row.reasonCodes,
      feeRejected: rejected
        ? {
            action: rejected.quantity < 0 ? "sell" : "buy",
            quantity: Math.abs(rejected.quantity),
            amount: rejectedValue,
            fee: rejected.fee,
            feeImpact:
              rejectedValue > 0 ? (rejected.fee / rejectedValue) * 100 : 0,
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

/** Cards whose quantity the Update action must write back to the portfolio. */
export const cardsToUpdate = (cards: AllocationCard[]): AllocationCard[] =>
  cards.filter(
    (c) => c.qty !== -1 && (c.action === "buy" || c.action === "sell")
  );
