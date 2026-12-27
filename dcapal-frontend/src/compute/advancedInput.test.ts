import { describe, expect, it } from "vitest";
import { ACLASS, FeeType, type PortfolioAsset } from "@/state/portfolioDomain";
import { buildAdvancedInput, assetKey, toFeePolicy } from "./advancedInput";

const asset = (over: Partial<PortfolioAsset>): PortfolioAsset => ({
  idx: 0,
  symbol: "VWCE",
  name: "VWCE",
  aclass: ACLASS.EQUITY,
  baseCcy: "EUR",
  provider: "yahoo",
  qty: 2,
  averageBuyPrice: null,
  targetWeight: 60,
  price: 100,
  amount: 200,
  weight: 0,
  fees: null,
  ...over,
});

const base = {
  budget: 500,
  currency: "EUR",
  fees: null,
  buyOnly: true,
  useAllBudget: false,
  useWholeShares: true,
};

describe("buildAdvancedInput", () => {
  it("emits absolute targets with percent weights and unit rules per asset class", () => {
    /*
     * GIVEN an equity and a crypto asset with percent target weights
     * WHEN the adapter builds an input with whole shares enabled
     * THEN targets are absolute, weights stay percents, equity is wholeOnly
     * and crypto is fractional, and the tax-efficient flag maps to buyOnly
     */
    const input = buildAdvancedInput({
      ...base,
      assets: {
        VWCE: asset({}),
        BTC: asset({
          symbol: "BTC",
          aclass: ACLASS.CRYPTO,
          provider: "kraken",
          targetWeight: 40,
        }),
      },
    });

    expect(input.version).toBe(1);
    expect(input.buyOnly).toBe(true);
    expect(input.targets).toEqual({ type: "absolute" });
    expect(input.fees).toBeUndefined();
    expect(input.assets).toEqual([
      {
        id: { provider: "yahoo", symbol: "VWCE" },
        quantity: 2,
        price: 100,
        unit: "wholeOnly",
        fees: { mode: "inherit" },
        targetWeight: 60,
      },
      {
        id: { provider: "kraken", symbol: "BTC" },
        quantity: 2,
        price: 100,
        unit: "fractional",
        fees: { mode: "inherit" },
        targetWeight: 40,
      },
    ]);
  });

  it("sends every asset as fractional when whole shares are disabled", () => {
    /*
     * GIVEN an equity asset
     * WHEN whole shares are turned off
     * THEN the asset unit rule is fractional
     */
    const input = buildAdvancedInput({
      ...base,
      useWholeShares: false,
      assets: { VWCE: asset({}) },
    });
    expect(input.assets[0].unit).toBe("fractional");
  });

  it("converts percent fee settings to fractions and drops null fields", () => {
    /*
     * GIVEN a variable portfolio fee with percent rate and impact, and a null max fee
     * WHEN the adapter builds the input
     * THEN rate and impact are fractions and the null max fee is omitted
     */
    const fees = {
      maxFeeImpact: 5,
      feeStructure: {
        type: FeeType.VARIABLE,
        feeRate: 0.2,
        minFee: 1,
        maxFee: null,
      },
    };
    const input = buildAdvancedInput({
      ...base,
      fees,
      assets: { VWCE: asset({}) },
    });

    expect(input.fees).toEqual({
      maxFeeImpact: 0.05,
      feeStructure: { type: "variable", feeRate: 0.002, minFee: 1 },
    });
    expect(Object.keys(input.fees!.feeStructure!)).not.toContain("maxFee");
  });

  it("maps fixed and zero fees, and null policies", () => {
    /*
     * GIVEN fixed, zero-fee and missing fee settings
     * WHEN they are converted to a policy
     * THEN fixed keeps its amount, zero fee has no impact field, and null is undefined
     */
    expect(
      toFeePolicy({
        maxFeeImpact: null,
        feeStructure: { type: FeeType.FIXED, feeAmount: 2.5 },
      })
    ).toEqual({ feeStructure: { type: "fixed", feeAmount: 2.5 } });
    expect(toFeePolicy({ feeStructure: { type: FeeType.ZERO_FEE } })).toEqual({
      feeStructure: { type: "zeroFee" },
    });
    expect(toFeePolicy(null)).toBeUndefined();
  });

  it("maps asset fee overrides to inherit, zero or explicit", () => {
    /*
     * GIVEN assets with no fees, zero fees and an explicit fixed fee
     * WHEN the adapter builds the input
     * THEN they become inherit, zero and explicit overrides respectively
     */
    const input = buildAdvancedInput({
      ...base,
      assets: {
        A: asset({ symbol: "A", fees: null }),
        B: asset({
          symbol: "B",
          fees: { feeStructure: { type: FeeType.ZERO_FEE } },
        }),
        C: asset({
          symbol: "C",
          fees: {
            maxFeeImpact: 10,
            feeStructure: { type: FeeType.FIXED, feeAmount: 3 },
          },
        }),
      },
    });

    expect(input.assets.map((a) => a.fees)).toEqual([
      { mode: "inherit" },
      { mode: "zero" },
      {
        mode: "explicit",
        maxFeeImpact: 0.1,
        feeStructure: { type: "fixed", feeAmount: 3 },
      },
    ]);
  });

  it("emits the strategic variant with class and relative targets", () => {
    /*
     * GIVEN strategic data with two asset classes and per-asset relative weights
     * WHEN the adapter builds the input
     * THEN targets list the class targets and assets carry class and relative
     * weight instead of an absolute target weight
     */
    const input = buildAdvancedInput({
      ...base,
      buyOnly: false,
      assets: { VWCE: asset({}), AGGH: asset({ symbol: "AGGH" }) },
      strategic: {
        classTargets: [
          { assetClass: "Equity", targetWeight: 70 },
          { assetClass: "Bonds", targetWeight: 30 },
        ],
        assets: {
          [assetKey("yahoo", "VWCE")]: {
            assetClass: "Equity",
            relativeTarget: 100,
          },
          [assetKey("yahoo", "AGGH")]: {
            assetClass: "Bonds",
            relativeTarget: 100,
          },
        },
      },
    });

    expect(input.buyOnly).toBe(false);
    expect(input.targets).toEqual({
      type: "strategic",
      classTargets: [
        { assetClass: "Equity", targetWeight: 70 },
        { assetClass: "Bonds", targetWeight: 30 },
      ],
    });
    expect(input.assets[0]).toMatchObject({
      assetClass: "Equity",
      relativeTarget: 100,
    });
    expect(input.assets[0]).not.toHaveProperty("targetWeight");
  });

  it("emits the drift band only when one is given", () => {
    /*
     * GIVEN a buy-and-sell request with a drift band of 0, one with a band of
     * 2.5 and one with no band (null)
     * WHEN the adapter builds the inputs
     * THEN the bands are passed through as percentage points (0 included) and
     * a missing band leaves the field out, which disables selling
     */
    const assets = { VWCE: asset({}) };
    const zero = buildAdvancedInput({
      ...base,
      buyOnly: false,
      driftBand: 0,
      assets,
    });
    const some = buildAdvancedInput({
      ...base,
      buyOnly: false,
      driftBand: 2.5,
      assets,
    });
    const none = buildAdvancedInput({
      ...base,
      buyOnly: false,
      driftBand: null,
      assets,
    });

    expect(zero.driftBand).toBe(0);
    expect(some.driftBand).toBe(2.5);
    expect(none).not.toHaveProperty("driftBand");
  });

  it("keeps same-symbol assets of different providers apart in strategic mode", () => {
    /*
     * GIVEN two assets with the same symbol from different providers, each with
     * its own strategic entry
     * WHEN the adapter builds the input
     * THEN each asset carries the class and relative weight of its own provider
     */
    const input = buildAdvancedInput({
      ...base,
      assets: {
        a: asset({ provider: "yahoo" }),
        b: asset({ provider: "kraken" }),
      },
      strategic: {
        classTargets: [
          { assetClass: "Equity", targetWeight: 60 },
          { assetClass: "Crypto", targetWeight: 40 },
        ],
        assets: {
          [assetKey("yahoo", "VWCE")]: {
            assetClass: "Equity",
            relativeTarget: 100,
          },
          [assetKey("kraken", "VWCE")]: {
            assetClass: "Crypto",
            relativeTarget: 100,
          },
        },
      },
    });

    expect(input.assets.map((a) => a.assetClass)).toEqual(["Equity", "Crypto"]);
  });

  it("fails early when an asset has no strategic entry", () => {
    /*
     * GIVEN strategic data that does not cover one of the portfolio assets
     * WHEN the adapter builds the input
     * THEN it throws naming the asset instead of sending an incomplete input
     */
    expect(() =>
      buildAdvancedInput({
        ...base,
        assets: { VWCE: asset({}) },
        strategic: { classTargets: [], assets: {} },
      })
    ).toThrow("Missing strategic target for asset yahoo/VWCE");
  });

  it("sends the cash position with zero fees and fractional units", () => {
    /*
     * GIVEN a portfolio holding its quote currency as a currency asset, with
     * asset fees and whole shares enabled
     * WHEN the adapter builds an input
     * THEN the cash asset has zero fees and a fractional unit rule, and other
     * assets keep theirs
     */
    const input = buildAdvancedInput({
      ...base,
      assets: {
        EUR: asset({
          symbol: "EUR",
          aclass: ACLASS.CURRENCY,
          price: 1,
          fees: {
            maxFeeImpact: 1,
            feeStructure: { type: FeeType.FIXED, feeAmount: 5 },
          },
        }),
        VWCE: asset({}),
      },
    });

    const cash = input.assets.find((a) => a.id.symbol === "EUR");
    const equity = input.assets.find((a) => a.id.symbol === "VWCE");
    expect(cash?.fees).toEqual({ mode: "zero" });
    expect(cash?.unit).toBe("fractional");
    expect(equity?.unit).toBe("wholeOnly");
    expect(equity?.fees).toEqual({ mode: "inherit" });
  });
});
