import { describe, expect, it } from "vitest";
import { ACLASS, type PortfolioAsset } from "@/state/portfolioDomain";
import type { AdvancedResult, AssetResult } from "@/compute/types";
import { UNALLOCATED_CASH, buildCards, tradedCards } from "./allocationView";

const asset = (symbol: string, over: Partial<PortfolioAsset> = {}) =>
  ({
    idx: 0,
    symbol,
    name: symbol,
    aclass: ACLASS.EQUITY,
    baseCcy: "EUR",
    provider: "yahoo",
    qty: 10,
    averageBuyPrice: null,
    targetWeight: 50,
    price: 10,
    amount: 100,
    weight: 50,
    fees: null,
    ...over,
  }) as PortfolioAsset;

const row = (symbol: string, over: Partial<AssetResult> = {}): AssetResult => ({
  id: { provider: "yahoo", symbol },
  currentQuantity: 10,
  proposedQuantity: 10,
  currentValue: 100,
  proposedValue: 100,
  currentWeight: 50,
  proposedWeight: 50,
  targetWeight: 50,
  tradeQuantity: 0,
  tradeValue: 0,
  fee: 0,
  feeImpact: 0,
  residualDrift: 0,
  action: "hold",
  status: "ok",
  reasonCodes: [],
  ...over,
});

const result = (
  assets: AssetResult[],
  unallocatedCash = 0,
  status: AdvancedResult["status"] = "solved"
): AdvancedResult => ({
  version: 1,
  status,
  currency: "EUR",
  errors: [],
  assets,
  totals: {
    projectedValue: 200 + unallocatedCash,
    allocatedBudget: 0,
    unallocatedCash,
    totalFees: 0,
    saleProceeds: 0,
    purchaseBudget: 0,
  },
});

describe("allocation view", () => {
  it("shows signed trades, fee impact as percent and leftover cash", () => {
    /*
     * GIVEN a result that sells one asset, buys another and leaves cash over
     * WHEN cards are built
     * THEN trades keep their sign, the buy's fee impact is a percent, the
     * sale's fee and fee impact are unknown, and an Unallocated cash card
     * carries the leftover
     */
    const cards = buildCards(
      { A: asset("A"), B: asset("B") },
      result(
        [
          row("A", {
            action: "sell",
            tradeQuantity: -2,
            proposedQuantity: 8,
            proposedValue: 80,
          }),
          row("B", {
            action: "buy",
            tradeQuantity: 3,
            proposedQuantity: 13,
            proposedValue: 130,
            fee: 1,
            feeImpact: 0.0333,
          }),
        ],
        5
      ),
      "EUR"
    );

    expect(cards.map((c) => [c.symbol, c.tradeQty, c.qty])).toEqual([
      ["A", -2, 8],
      ["B", 3, 13],
      ["EUR", 0, -1],
    ]);
    expect([cards[0].fee, cards[0].feeImpact]).toEqual([null, null]);
    expect(cards[1].fee).toBe(1);
    expect(cards[1].feeImpact).toBeCloseTo(3.33);
    expect(cards[2].name).toBe(UNALLOCATED_CASH);
    expect(cards[2].amount).toBe(5);
    expect(tradedCards(cards).map((c) => c.symbol)).toEqual(["A", "B"]);
  });

  it("keeps blocked rows visible with their reason codes and does not update them", () => {
    /*
     * GIVEN a partial result with a blocked asset
     * WHEN cards are built
     * THEN the blocked card exposes its reasons, and Update skips it
     */
    const cards = buildCards(
      { A: asset("A") },
      result(
        [
          row("A", {
            action: "blocked",
            status: "blocked",
            reasonCodes: ["priceTooHigh"],
          }),
        ],
        0,
        "partial"
      ),
      "EUR"
    );

    expect(cards[0].status).toBe("blocked");
    expect(cards[0].reasonCodes).toEqual(["priceTooHigh"]);
    expect(tradedCards(cards)).toEqual([]);
  });

  it("adds leftover cash to an existing cash position instead of a new card", () => {
    /*
     * GIVEN a portfolio holding its quote currency as an asset and cash left over
     * WHEN cards are built
     * THEN no extra card appears and the cash asset amount includes the leftover
     */
    const cards = buildCards(
      { EUR: asset("EUR", { aclass: ACLASS.CURRENCY }) },
      result([row("EUR")], 7),
      "EUR"
    );

    expect(cards).toHaveLength(1);
    expect(cards[0].amount).toBe(107);
    expect(cards[0].qty).toBe(-1);
  });

  it("exposes a fee-rejected buy with its fee impact", () => {
    /*
     * GIVEN a hold row whose buy was dropped for fee impact
     * WHEN cards are built
     * THEN the card carries the rejected quantity, amount, fee and percent impact
     */
    const cards = buildCards(
      { A: asset("A") },
      result([
        row("A", {
          reasonCodes: ["feeImpactTooHigh"],
          feeRejectedAllocation: { quantity: 2, value: 20, fee: 2 },
        }),
      ]),
      "EUR"
    );

    expect(cards[0].feeRejected).toEqual({
      quantity: 2,
      amount: 20,
      fee: 2,
      feeImpact: 10,
    });
  });

  describe("cash write-back", () => {
    const cash = (over: Partial<PortfolioAsset> = {}) =>
      asset("EUR", {
        aclass: ACLASS.CURRENCY,
        price: 1,
        qty: 100,
        amount: 100,
        ...over,
      });
    const cashRow = (over: Partial<AssetResult> = {}) =>
      row("EUR", { currentQuantity: 100, proposedQuantity: 100, ...over });

    it("writes the cash left after buying, as the cash card shows it", () => {
      /*
       * GIVEN a cash position of 100 and a result that buys with 40 of it and
       * leaves 7 unallocated (cash row: 60 proposed)
       * WHEN cards are built and Update picks the cards to write
       * THEN the cash card shows 67 and Update writes 67 for it
       */
      const cards = buildCards(
        { EUR: cash() },
        result(
          [
            cashRow({
              action: "sell",
              tradeQuantity: -40,
              proposedQuantity: 60,
              proposedValue: 60,
            }),
          ],
          7
        ),
        "EUR"
      );

      expect(cards[0].amount).toBe(67);
      expect(tradedCards(cards).map((c) => [c.symbol, c.updatedQty])).toEqual([
        ["EUR", 67],
      ]);
    });

    it("writes the proceeds of a sale added to the cash position", () => {
      /*
       * GIVEN a result that sells other assets so the cash row grows to 160
       * WHEN cards are built
       * THEN Update writes 160 for the cash
       */
      const cards = buildCards(
        { EUR: cash() },
        result(
          [
            cashRow({
              action: "buy",
              tradeQuantity: 60,
              proposedQuantity: 160,
              proposedValue: 160,
            }),
          ],
          0
        ),
        "EUR"
      );

      expect(tradedCards(cards).map((c) => c.updatedQty)).toEqual([160]);
    });

    it("writes the leftover cash even when the cash row holds", () => {
      /*
       * GIVEN a hold cash row and 25 unallocated cash
       * WHEN cards are built
       * THEN the cash card shows 125 and Update writes 125
       */
      const cards = buildCards({ EUR: cash() }, result([cashRow()], 25), "EUR");

      expect(cards[0].amount).toBe(125);
      expect(tradedCards(cards).map((c) => c.updatedQty)).toEqual([125]);
    });

    it("never shows or writes a negative cash position", () => {
      /*
       * GIVEN a result that sells all the cash and whose rounding leaves the
       * unallocated cash at -0.0002
       * WHEN cards are built
       * THEN the cash card shows 0 and Update writes 0, not a negative quantity
       */
      const cards = buildCards(
        { EUR: cash() },
        result(
          [
            cashRow({
              action: "sell",
              tradeQuantity: -100,
              proposedQuantity: 0,
              proposedValue: 0,
            }),
          ],
          -0.0002
        ),
        "EUR"
      );

      expect(cards[0].amount).toBe(0);
      expect(cards[0].weight).toBe(0);
      expect(tradedCards(cards).map((c) => c.updatedQty)).toEqual([0]);
    });

    it("leaves an unchanged cash position and the synthetic card alone", () => {
      /*
       * GIVEN a hold cash row with nothing left over, and a portfolio without
       * cash that leaves cash over
       * WHEN cards are built
       * THEN Update writes neither the unchanged cash nor the synthetic card
       */
      const unchanged = buildCards(
        { EUR: cash() },
        result([cashRow()], 0),
        "EUR"
      );
      expect(tradedCards(unchanged)).toEqual([]);

      const synthetic = buildCards(
        { A: asset("A") },
        result([row("A")], 9),
        "EUR"
      );
      expect(synthetic.map((c) => c.symbol)).toEqual(["A", "EUR"]);
      expect(tradedCards(synthetic)).toEqual([]);
    });
  });
});
