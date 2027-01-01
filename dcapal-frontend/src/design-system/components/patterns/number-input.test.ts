import { describe, expect, it } from "vitest";
import { parseDecimal } from "./number-input";
import {
  checkTransactionFees,
  FEE_RANGE_ERROR,
} from "./transaction-fee-validation";

describe("parseDecimal", () => {
  /**
   * GIVEN typed text
   * WHEN it is read as a number
   * THEN digits with one decimal point or comma are accepted, and signs,
   * exponents, grouped digits and blank text are not numbers.
   */
  it("accepts plain decimals only", () => {
    expect(["12", "12.5", "12,5", ".5"].map(parseDecimal)).toEqual([
      12, 12.5, 12.5, 0.5,
    ]);
    for (const raw of ["", "-1", "1e3", "0x10", "1,000.50", "abc"]) {
      expect(parseDecimal(raw), raw).toBeNull();
    }
  });
});

describe("checkTransactionFees", () => {
  const values = {
    maximumImpact: "900",
    amount: "abc",
    feeRate: "0.25",
    minFee: "30",
    maxFee: "25",
  };

  /**
   * GIVEN fee text with an unusable amount and impact and a minimum above the
   * maximum
   * WHEN each policy is checked
   * THEN only the fields that policy shows are reported.
   */
  it("checks the fields of the selected policy", () => {
    expect(Object.keys(checkTransactionFees("fixed", values))).toEqual([
      "maximumImpact",
      "amount",
    ]);
    expect(checkTransactionFees("variable", values).minFee).toBe(
      FEE_RANGE_ERROR
    );
    expect(checkTransactionFees("zero", values)).toEqual({});
  });
});
