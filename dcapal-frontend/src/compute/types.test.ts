import { describe, expect, it } from "vitest";
import { isAdvancedInput, isAdvancedResult, isAnalyzeRequest } from "./types";

const validInput = {
  version: 1,
  budget: 100,
  currency: "USD",
  buyOnly: true,
  targets: { type: "absolute" },
  assets: [],
};

const validResult = {
  version: 1,
  status: "solved",
  currency: "USD",
  errors: [],
  assets: [],
  totals: {
    projectedValue: 100,
    allocatedBudget: 100,
    unallocatedCash: 0,
    totalFees: 0,
    saleProceeds: 0,
    purchaseBudget: 100,
  },
};

describe("compute types guards", () => {
  it("accepts analyze payload only for plain object", () => {
    expect(isAnalyzeRequest({ SPY: {} })).toBe(true);
    expect(isAnalyzeRequest(null)).toBe(false);
    expect(isAnalyzeRequest([])).toBe(false);
  });

  it("validates advanced input required fields and types", () => {
    /*
     * GIVEN a well-formed advanced input and variants missing or mistyping a field
     * WHEN the input guard runs
     * THEN only the well-formed input is accepted
     */
    expect(isAdvancedInput(validInput)).toBe(true);
    expect(isAdvancedInput({ ...validInput, budget: "100" })).toBe(false);
    expect(isAdvancedInput({ ...validInput, version: 2 })).toBe(false);
    expect(isAdvancedInput({ ...validInput, assets: {} })).toBe(false);
    expect(isAdvancedInput({ ...validInput, targets: undefined })).toBe(false);
    expect(isAdvancedInput(null)).toBe(false);
  });

  it("validates advanced result shape", () => {
    /*
     * GIVEN a typed result, an unknown status, and a legacy Map-shaped payload
     * WHEN the result guard runs
     * THEN only the typed result with a known status is accepted
     */
    expect(isAdvancedResult(validResult)).toBe(true);
    expect(isAdvancedResult({ ...validResult, status: "noOp" })).toBe(true);
    expect(isAdvancedResult({ ...validResult, status: "weird" })).toBe(false);
    expect(isAdvancedResult({ budget_left: 1, amounts: new Map() })).toBe(
      false
    );
    expect(isAdvancedResult({ ...validResult, totals: null })).toBe(false);
  });
});
