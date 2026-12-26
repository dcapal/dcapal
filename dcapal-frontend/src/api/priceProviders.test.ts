import { beforeEach, describe, expect, it, vi } from "vitest";

const { getPrice, getAssetsChart } = vi.hoisted(() => ({
  getPrice: vi.fn(),
  getAssetsChart: vi.fn(),
}));

vi.mock("@app/config", () => ({
  DCAPAL_API: "http://localhost/api",
  REFRESH_PRICE_INTERVAL_SEC: 60,
  supabase: { auth: { getSession: vi.fn() } },
}));

vi.mock("@dcapal/api-client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@dcapal/api-client")>()),
  getPrice,
  getAssetsChart,
}));

import {
  fetchYahooPrice,
  getPriceForProvider,
  Provider,
} from "./priceProviders";
import { queryClient } from "./queryClient";

const VALID_CCYS = ["eur", "usd", "gbp"];

const chartResponse = (currency: string, close: number) => ({
  data: {
    chart: {
      result: [
        { meta: { currency }, indicators: { quote: [{ close: [close] }] } },
      ],
    },
  },
});

describe("getPriceForProvider", () => {
  beforeEach(() => {
    queryClient.clear();
    vi.clearAllMocks();
    getPrice.mockResolvedValue({ data: { price: 1.25 } });
    getAssetsChart.mockResolvedValue(chartResponse("usd", 100));
  });

  /**
   * GIVEN a fiat cash asset stored with provider YF (current backend)
   * WHEN its price is resolved
   * THEN the DCA-Pal price API is used and Yahoo's chart is never called.
   */
  it("prices YF fiat cash through the DCA-Pal price API", async () => {
    const price = await getPriceForProvider(
      Provider.YF,
      VALID_CCYS,
      "EUR",
      "usd"
    );

    expect(price).toBe(1.25);
    expect(getPrice).toHaveBeenCalledWith(
      "EUR",
      { quote: "usd" },
      expect.anything()
    );
    expect(getAssetsChart).not.toHaveBeenCalled();
  });

  /**
   * GIVEN a YF fiat asset whose symbol case differs from the supported list
   * WHEN its price is resolved
   * THEN the match is case-insensitive and the DCA-Pal price API is used.
   */
  it("matches YF fiat symbols case-insensitively", async () => {
    const price = await getPriceForProvider(
      Provider.YF,
      ["EUR", "USD"],
      "usd",
      "eur"
    );

    expect(price).toBe(1.25);
    expect(getPrice).toHaveBeenCalledTimes(1);
    expect(getAssetsChart).not.toHaveBeenCalled();
  });

  /**
   * GIVEN a YF asset that is not a supported fiat currency (an equity)
   * WHEN its price is resolved
   * THEN the Yahoo chart is used and converted to the quote currency.
   */
  it("keeps pricing non-fiat YF assets through the Yahoo chart", async () => {
    const price = await getPriceForProvider(
      Provider.YF,
      VALID_CCYS,
      "AAPL",
      "eur"
    );

    expect(getAssetsChart).toHaveBeenCalledTimes(1);
    expect(getAssetsChart.mock.calls[0][0]).toBe("AAPL");
    // 100 USD converted via the mocked usd->eur rate of 1.25.
    expect(price).toBe(125);
    expect(getPrice).toHaveBeenCalledWith(
      "usd",
      { quote: "eur" },
      expect.anything()
    );
  });

  /**
   * GIVEN a fiat cash asset still stored with the legacy DCAPal provider
   * WHEN its price is resolved
   * THEN the DCA-Pal price API is used and Yahoo is not called.
   */
  it("keeps pricing legacy DCAPal assets through the price API", async () => {
    const price = await getPriceForProvider(
      Provider.DCA_PAL,
      VALID_CCYS,
      "eur",
      "usd"
    );

    expect(price).toBe(1.25);
    expect(getAssetsChart).not.toHaveBeenCalled();
  });

  /**
   * GIVEN a YF fiat asset and a price API that fails
   * WHEN its price is resolved
   * THEN the failure is swallowed and null is returned.
   */
  it("returns null when the price API fails for YF fiat", async () => {
    getPrice.mockRejectedValue(new Error("boom"));
    vi.spyOn(console, "error").mockImplementation(() => {});

    const price = await getPriceForProvider(
      Provider.YF,
      VALID_CCYS,
      "eur",
      "usd"
    );

    expect(price).toBeNull();
  });
});

describe("fetchYahooPrice minor units", () => {
  beforeEach(() => {
    queryClient.clear();
    vi.clearAllMocks();
    getPrice.mockResolvedValue({ data: { price: 1.25 } });
  });

  /**
   * GIVEN a London listing Yahoo quotes in pence (`GBp`) at 1000
   * WHEN its price is fetched in the quote currency gbp
   * THEN the price is 10 pounds and the base currency is gbp, with no conversion.
   */
  it("divides pence by 100 on the same-currency path", async () => {
    getAssetsChart.mockResolvedValue(chartResponse("GBp", 1000));

    const result = await fetchYahooPrice({
      symbol: "VWRL.L",
      quote: "gbp",
      validCcys: VALID_CCYS,
    });

    expect(result).toEqual({ price: 10, baseCcy: "gbp" });
    expect(getPrice).not.toHaveBeenCalled();
  });

  /**
   * GIVEN a London listing Yahoo quotes in pence (`GBX`) at 1000
   * WHEN its price is fetched in eur
   * THEN 10 pounds is converted with the gbp->eur rate, not 1000 pounds.
   */
  it("divides pence by 100 before converting", async () => {
    getAssetsChart.mockResolvedValue(chartResponse("GBX", 1000));

    const result = await fetchYahooPrice({
      symbol: "VWRL.L",
      quote: "eur",
      validCcys: VALID_CCYS,
    });

    expect(result).toEqual({ price: 12.5, baseCcy: "gbp" });
    expect(getPrice).toHaveBeenCalledWith(
      "gbp",
      { quote: "eur" },
      expect.anything()
    );
  });

  /**
   * GIVEN South African cents (`ZAc`) and Israeli agorot (`ILA`, `ILa`)
   * WHEN prices are fetched in their major currencies
   * THEN each is divided by 100 and reported as zar or ils.
   */
  it.each([
    ["ZAc", "zar"],
    ["ILA", "ils"],
    ["ILa", "ils"],
  ])("maps %s to %s and divides by 100", async (code, major) => {
    getAssetsChart.mockResolvedValue(chartResponse(code, 500));

    const result = await fetchYahooPrice({
      symbol: "X",
      quote: major,
      validCcys: [major],
    });

    expect(result).toEqual({ price: 5, baseCcy: major });
  });

  /**
   * GIVEN a listing quoted in pounds (`GBP`, capital P)
   * WHEN its price is fetched in gbp
   * THEN the price is left unchanged.
   */
  it("leaves GBP (pounds) untouched", async () => {
    getAssetsChart.mockResolvedValue(chartResponse("GBP", 1000));

    const result = await fetchYahooPrice({
      symbol: "X",
      quote: "gbp",
      validCcys: VALID_CCYS,
    });

    expect(result).toEqual({ price: 1000, baseCcy: "gbp" });
  });

  /**
   * GIVEN a listing quoted in a currency that is not supported
   * WHEN its price is fetched
   * THEN the fetch is rejected with BAD_DATA.
   */
  it("still rejects an unsupported currency", async () => {
    getAssetsChart.mockResolvedValue(chartResponse("JPY", 1000));

    await expect(
      fetchYahooPrice({ symbol: "X", quote: "eur", validCcys: VALID_CCYS })
    ).rejects.toThrow("BAD_DATA");
  });
});
