import { describe, expect, it } from "vitest";
import {
  formatPriceForInput,
  formatPrice,
  roundDecimals,
  roundWeight,
} from "./precision";
import { roundPrice } from "./index.js";

describe("roundDecimals", () => {
  /**
   * GIVEN values that stringify with an exponent (below 1e-6)
   * WHEN they are rounded to 10 decimals
   * THEN the value is kept instead of becoming NaN or 0.
   */
  it("rounds values below 1e-6", () => {
    expect(roundDecimals(1e-7, 10)).toBe(1e-7);
    expect(roundDecimals(8.13e-8, 10)).toBe(8.13e-8);
    expect(roundDecimals(1.23456789012e-7, 10)).toBe(1.235e-7);
  });

  /**
   * GIVEN a value finer than the requested precision
   * WHEN it is rounded
   * THEN it goes to the nearest step, and to 0 when below half a step.
   */
  it("rounds to the requested decimals", () => {
    expect(roundDecimals(0.00008134, 6)).toBe(0.000081);
    expect(roundDecimals(1.005, 2)).toBe(1.01);
    expect(roundDecimals(123.456789, 4)).toBe(123.4568);
    expect(roundDecimals(1e-11, 10)).toBe(0);
    expect(roundDecimals(0, 4)).toBe(0);
  });

  /**
   * GIVEN negative values, including exponent-form ones
   * WHEN they are rounded
   * THEN the sign is kept and magnitude rounds like a positive value.
   */
  it("handles negatives", () => {
    expect(roundDecimals(-1e-7, 10)).toBe(-1e-7);
    expect(roundDecimals(-2.34567, 2)).toBe(-2.35);
    expect(roundDecimals(-1e-11, 10)).toBe(0);
  });

  /**
   * GIVEN NaN input
   * WHEN it is rounded
   * THEN NaN is returned so callers can fall back with `|| 0`.
   */
  it("keeps NaN", () => {
    expect(roundDecimals(Number.NaN, 4)).toBeNaN();
  });
});

describe("roundPrice", () => {
  /**
   * GIVEN prices below 4 decimals
   * WHEN they are rounded as prices
   * THEN they keep up to 10 decimals instead of collapsing to 0.0001 or 0.
   */
  it("keeps up to 10 decimals", () => {
    expect(roundPrice(0.0000813)).toBe(0.0000813);
    expect(roundPrice(0.00003)).toBe(0.00003);
    expect(roundPrice(1e-10)).toBe(1e-10);
    expect(roundPrice(123.456)).toBe(123.456);
  });
});

describe("roundWeight", () => {
  /**
   * GIVEN percent weights with more than 4 decimals
   * WHEN they are rounded as weights
   * THEN they keep 4 decimals of a percent.
   */
  it("caps weights at 4 decimals of a percent", () => {
    expect(roundWeight(12.345678)).toBe(12.3457);
    expect(roundWeight(0.00005)).toBe(0.0001);
    expect(roundWeight(0.00004)).toBe(0);
    expect(roundWeight(33.3)).toBe(33.3);
    expect(roundWeight(100)).toBe(100);
  });
});

describe("formatPrice", () => {
  /**
   * GIVEN prices below 0.01
   * WHEN they are formatted
   * THEN their significant digits show, up to 10 fraction digits.
   */
  it("shows small prices", () => {
    expect(formatPrice(0.0000813, "en")).toBe("0.0000813");
    expect(formatPrice(0.00003, "en")).toBe("0.00003");
    expect(formatPrice(1e-7, "en")).toBe("0.0000001");
    expect(formatPrice(1e-10, "en")).toBe("0.0000000001");
  });

  /**
   * GIVEN normal prices and zero
   * WHEN they are formatted
   * THEN they keep 2 to 4 fraction digits as before.
   */
  it("keeps 2 to 4 digits for normal prices", () => {
    expect(formatPrice(123.456, "en")).toBe("123.456");
    expect(formatPrice(100, "en")).toBe("100.00");
    expect(formatPrice(0.5, "en")).toBe("0.50");
    expect(formatPrice(0, "en")).toBe("0.00");
  });
});

describe("formatPriceForInput", () => {
  /**
   * GIVEN a small and a normal price
   * WHEN formatted for an editable field
   * THEN the small one keeps its digits and the normal one keeps 2 decimals.
   */
  it("keeps small prices editable", () => {
    expect(formatPriceForInput(0.0000813)).toBe("0.0000813");
    expect(formatPriceForInput(123.456)).toBe("123.46");
    expect(formatPriceForInput(0)).toBe("0.00");
  });
});
