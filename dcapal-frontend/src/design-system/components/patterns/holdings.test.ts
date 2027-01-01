import { describe, expect, it } from "vitest";
import { portfolioAssets } from "../../fixtures/portfolio";
import {
  AMBIGUOUS_COMMA_ERROR,
  HOLDING_INPUT_ERROR,
  readHoldingInput,
  withHoldingEdits,
} from "./holdings";

describe("readHoldingInput", () => {
  /**
   * GIVEN the text of a holding field
   * WHEN it is read
   * THEN numbers of zero or more are accepted with either decimal separator,
   * blank text means no value, and anything else is an error.
   */
  it("accepts non-negative numbers only", () => {
    expect(readHoldingInput("12,5")).toEqual({ value: 12.5, error: null });
    expect(readHoldingInput("0")).toEqual({ value: 0, error: null });
    expect(readHoldingInput("  ")).toEqual({ value: undefined, error: null });
    for (const raw of ["-1", "abc", "Infinity"]) {
      expect(readHoldingInput(raw)).toEqual({
        value: undefined,
        error: HOLDING_INPUT_ERROR,
      });
    }
  });
});

describe("readHoldingInput with a comma before three digits", () => {
  /**
   * GIVEN text that could be a grouped thousand or a decimal
   * WHEN it is read
   * THEN it is refused rather than guessed, while a leading zero makes it a
   * decimal.
   */
  it("refuses an ambiguous comma", () => {
    for (const raw of ["1,000", "12,500"]) {
      expect(readHoldingInput(raw)).toEqual({
        value: undefined,
        error: AMBIGUOUS_COMMA_ERROR,
      });
    }
    expect(readHoldingInput("0,125")).toEqual({ value: 0.125, error: null });
  });
});

describe("withHoldingEdits", () => {
  const [vwce, aggh] = portfolioAssets;
  const pair = [vwce!, aggh!];

  /**
   * GIVEN two assets
   * WHEN only the cost basis of one is saved
   * THEN that asset takes the new cost basis and no value or weight changes.
   */
  it("keeps values and weights when the quantity is unchanged", () => {
    const result = withHoldingEdits(pair, {
      [vwce!.id]: { quantity: vwce!.quantity, averageCostBasis: 100 },
    });
    expect(result).toEqual([{ ...vwce, averageCostBasis: 100 }, aggh]);
  });

  /**
   * GIVEN two assets
   * WHEN the quantity of one is saved as zero
   * THEN it is worth nothing and the other holds the whole current weight.
   */
  it("revalues and reweighs when a quantity changes", () => {
    const [edited, other] = withHoldingEdits(pair, {
      [vwce!.id]: { quantity: 0, averageCostBasis: undefined },
    });
    expect(edited).toMatchObject({ value: 0, currentWeight: 0 });
    expect(other!.currentWeight).toBe(100);
  });
});

describe("the sample holdings", () => {
  /**
   * GIVEN the sample assets
   * WHEN their values are added up
   * THEN they total the headline value, and each asset's current weight is its
   * share of that total.
   */
  it("agree with their stored weights", () => {
    const total = portfolioAssets.reduce((sum, asset) => sum + asset.value, 0);
    expect(total).toBeCloseTo(124680.75, 2);
    for (const asset of portfolioAssets) {
      expect((asset.value / total) * 100).toBeCloseTo(asset.currentWeight, 1);
    }
  });
});
