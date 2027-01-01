import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import { setupServer } from "msw/node";
import {
  ApiClientError,
  clonePortfolioV2,
  configureApiClientAuth,
  configureApiClientBaseUrl,
  getFxRateV2,
  getPricesV2,
  importPortfolioV2,
  lookupAssetsV2,
  resetApiClientConfiguration,
  searchAssetsV2,
  syncPortfoliosV2,
} from "@dcapal/api-client";
import { getGetPricesV2MockHandler } from "@dcapal/api-client/mocks";
import type {
  PortfolioV2Request,
  SyncPortfoliosV2Request,
} from "@dcapal/api-client/model";

import { scenarios } from "../../../tests/support/scenarios";
import { handlers } from "../handlers";
import {
  CLONE_ID,
  CLONE_LAST_UPDATED_AT,
  IMPORT_ID,
  importedPortfolio,
  simplePortfolio,
  strategicPortfolio,
} from "./fixtures";

const server = setupServer(...handlers);

/** Runs `call` and returns the ApiClientError it is expected to reject with. */
const rejection = async (call: Promise<unknown>): Promise<ApiClientError> => {
  try {
    await call;
  } catch (error) {
    expect(error).toBeInstanceOf(ApiClientError);
    return error as ApiClientError;
  }
  throw new Error("Expected the request to be rejected");
};

const scenario = (name: string) => ({ headers: { "x-e2e-scenario": name } });

/** A Strategic Portfolio submitted with unordered, lower-case assets. */
const submittedPortfolio: PortfolioV2Request = {
  id: "11111111-2222-4333-8444-555555555555",
  name: "Submitted",
  quoteCurrency: "EUR",
  allocationMode: "strategic",
  lastUpdatedAt: "2026-03-05T08:00:00Z",
  assets: [
    {
      asset: { provider: "yf", symbol: "vwce.de" },
      quantity: "1.5",
    },
    {
      asset: { provider: "kraken", symbol: "btc" },
      quantity: "0.1",
    },
  ],
  strategicAllocation: {
    assetClassTargets: [
      { assetClass: "crypto", targetWeight: "30" },
      { assetClass: "equity", targetWeight: "70" },
    ],
    assetTargets: [
      {
        asset: { provider: "yf", symbol: "VWCE.DE" },
        relativeTargetWeight: "1",
      },
    ],
  },
};

const syncRequest = (
  portfolios: PortfolioV2Request[],
  deletedPortfolios: string[] = []
): SyncPortfoliosV2Request => ({
  schemaVersion: 2,
  portfolios,
  deletedPortfolios,
});

describe("shared v2 MSW handlers", () => {
  beforeAll(() => server.listen({ onUnhandledFrame: "error" }));
  afterEach(() => {
    server.resetHandlers();
    configureApiClientAuth({ getAccessToken: async () => "fixture-token" });
  });
  afterAll(() => {
    resetApiClientConfiguration();
    server.close();
  });

  // Each test starts authenticated against the full shared handler list.
  beforeAll(() => {
    configureApiClientBaseUrl("http://localhost/api");
    configureApiClientAuth({ getAccessToken: async () => "fixture-token" });
  });

  it("looks up known assets, reports unknown ones and collapses duplicates", async () => {
    // GIVEN a known Yahoo ETF (repeated, mixed case), a known crypto asset and
    // an unknown symbol,
    // WHEN the assets are looked up,
    // THEN the known assets come back once each in request order with their
    // metadata and the unknown one is listed as not found.
    const { data } = await lookupAssetsV2({
      asset: ["yf:vwce.de", "yf:VWCE.DE", "kraken:btc", "yf:nope"],
    });

    expect(data.assets.map((a) => `${a.provider}:${a.symbol}`)).toEqual([
      "yf:VWCE.DE",
      "kraken:BTC",
    ]);
    expect(data.assets[0]).toMatchObject({ currency: "EUR", aclass: "equity" });
    expect(data.notFound).toEqual([{ provider: "yf", symbol: "NOPE" }]);
  });

  it("rejects lookups with no assets or an unknown provider", async () => {
    // GIVEN a lookup without any asset and another naming an unknown provider,
    // WHEN both are sent,
    // THEN each fails with a 400 whose field error points at the offending
    // query value.
    const empty = await rejection(lookupAssetsV2({ asset: [] }));
    const badProvider = await rejection(
      lookupAssetsV2({ asset: ["yf:aapl", "ibkr:aapl"] })
    );

    expect(empty.status).toBe(400);
    expect(empty.payload).toMatchObject({
      code: "validation_error",
      errors: [{ field: "asset", message: "at least one asset is required" }],
    });
    expect(badProvider.payload).toMatchObject({
      errors: [
        { field: "asset[1]", message: "provider must be one of yf, kraken" },
      ],
    });
  });

  it("searches one provider's listings and reports an empty outcome", async () => {
    // GIVEN a query that matches a Yahoo name and another that matches nothing,
    // WHEN each is searched on Yahoo,
    // THEN the first is usable with the matching listing and the second is an
    // empty outcome without an error.
    const found = await searchAssetsV2("yf", { query: "all-world" });
    const none = await searchAssetsV2("yf", { query: "zzz" });

    expect(found.data.outcome).toBe("usable");
    expect(found.data.results.map((r) => r.symbol)).toEqual(["VWCE.DE"]);
    expect(none.data).toMatchObject({ outcome: "empty", results: [] });
    expect(none.data.error).toBeNull();
    expect(found.data.results[0].currency).toBeNull();
  });

  it("prices distinct assets in request order and flags unknown symbols", async () => {
    // GIVEN a repeated known asset, a crypto asset and an unknown symbol,
    // WHEN their prices are requested,
    // THEN each distinct asset appears once in request order, known assets are
    // usable from the provider with decimal strings, and the unknown one is
    // unavailable with no price.
    const { data } = await getPricesV2({
      asset: ["kraken:BTC", "yf:AAPL", "kraken:btc", "yf:NOPE"],
    });

    expect(data.prices.map((p) => p.asset.symbol)).toEqual([
      "BTC",
      "AAPL",
      "NOPE",
    ]);
    expect(data.prices[0]).toMatchObject({
      status: "usable",
      source: "provider",
      price: "84250.1",
      currency: "USD",
    });
    expect(data.prices[2]).toMatchObject({ status: "unavailable" });
    expect(data.prices[2]).toMatchObject({
      price: null,
      source: null,
      error: {
        kind: "unavailable",
        message: "The provider has no usable price.",
        occurredAt: null,
      },
    });
  });

  it("serves a stored FX rate, its inverse and rejects unknown currencies", async () => {
    // GIVEN the stored EUR/USD market,
    // WHEN EUR/USD, USD/EUR and a non-fiat currency are requested,
    // THEN the direct rate has no synthetic marker, the opposite direction is
    // an inverse, and the unknown currency fails with a 400 naming its field.
    const direct = await getFxRateV2({ base: "EUR", quote: "USD" });
    const inverse = await getFxRateV2({ base: "usd", quote: "eur" });
    const unknown = await rejection(getFxRateV2({ base: "EUR", quote: "XXX" }));

    expect(direct.data).toMatchObject({
      rate: "1.08",
      synthetic: "none",
      error: null,
      legs: [{ base: "EUR", quote: "USD" }],
    });
    expect(inverse.data).toMatchObject({
      rate: "0.9259259259259258",
      synthetic: "inverse",
      status: "usable",
    });
    expect(unknown.payload).toMatchObject({
      errors: [
        { field: "quote", message: "must be a supported fiat currency" },
      ],
    });
  });

  it("echoes accepted Portfolios sorted and shaped by allocation mode", async () => {
    // GIVEN a new Strategic Portfolio submitted with unordered lower-case assets,
    // WHEN it is synchronized,
    // THEN it is echoed with normalized assets ordered by provider then symbol,
    // no per-asset targets, explicit null fees, and its Strategic Allocation
    // ordered by class with a relative target ("0" when absent) per asset.
    const { data } = await syncPortfoliosV2(syncRequest([submittedPortfolio]));
    const echoed = data.updatedPortfolios.find(
      (p) => p.id === submittedPortfolio.id
    );

    expect(echoed?.assets.map((a) => a.asset)).toEqual([
      { provider: "kraken", symbol: "BTC" },
      { provider: "yf", symbol: "VWCE.DE" },
    ]);
    expect(echoed?.assets.some((a) => "targetWeight" in a)).toBe(false);
    expect(echoed?.fees).toBeNull();
    expect(echoed?.assets.map((a) => a.fees)).toEqual([null, null]);
    expect(echoed?.strategicAllocation?.assetTargets).toEqual([
      {
        asset: { provider: "kraken", symbol: "BTC" },
        relativeTargetWeight: "0",
      },
      {
        asset: { provider: "yf", symbol: "VWCE.DE" },
        relativeTargetWeight: "1",
      },
    ]);
    expect(
      echoed?.strategicAllocation?.assetClassTargets.map((t) => t.assetClass)
    ).toEqual(["equity", "crypto"]);
  });

  it("returns the stored Portfolio when it is not older than the submitted one", async () => {
    // GIVEN a submission of the stored Simple Portfolio with an older and then
    // an identical timestamp, and one with a newer timestamp,
    // WHEN each is synchronized,
    // THEN the stored copy is returned for the older and identical submissions
    // and the newer submission wins.
    const submit = (lastUpdatedAt: string) =>
      syncPortfoliosV2(
        syncRequest([
          {
            ...simplePortfolio,
            name: "Edited elsewhere",
            lastUpdatedAt,
            strategicAllocation: undefined,
          },
        ])
      ).then(({ data }) =>
        data.updatedPortfolios.find((p) => p.id === simplePortfolio.id)
      );

    expect((await submit("2026-02-01T00:00:00Z"))?.name).toBe("Simple fixture");
    expect((await submit(simplePortfolio.lastUpdatedAt))?.name).toBe(
      "Simple fixture"
    );
    expect((await submit("2026-03-09T00:00:00Z"))?.name).toBe(
      "Edited elsewhere"
    );
  });

  it("returns unmentioned stored Portfolios and acknowledges deletions", async () => {
    // GIVEN a request that deletes the Simple fixture and mentions
    // nothing else,
    // WHEN it is synchronized,
    // THEN the Strategic fixture is returned, the deleted identifier is
    // acknowledged once and the Simple fixture is not returned.
    const { data } = await syncPortfoliosV2(
      syncRequest([], [simplePortfolio.id])
    );

    expect(data.updatedPortfolios.map((p) => p.id)).toEqual([
      strategicPortfolio.id,
    ]);
    expect(data.deletedPortfolios).toEqual([simplePortfolio.id]);
  });

  it("rejects a synchronized asset that is not a known asset", async () => {
    // GIVEN a Portfolio whose second asset is outside the known universe,
    // WHEN it is synchronized,
    // THEN the request fails with a 400 naming the asset's field path.
    const error = await rejection(
      syncPortfoliosV2(
        syncRequest([
          {
            ...submittedPortfolio,
            assets: [
              submittedPortfolio.assets[0],
              { asset: { provider: "yf", symbol: "NOPE" }, quantity: "1" },
            ],
          },
        ])
      )
    );

    expect(error.status).toBe(400);
    expect(error.payload).toMatchObject({
      errors: [
        {
          field: "portfolios[0].assets[1].asset",
          message: "is not a known asset",
        },
      ],
    });
  });

  it("imports the fixture Portfolio and clones stored ones", async () => {
    // GIVEN the fixture import identifier, an unknown one and a stored
    // Portfolio id,
    // WHEN each is imported or cloned,
    // THEN the import returns the fixed Portfolio, an unknown import is 404,
    // and the clone keeps the name but has a new id and a fresh timestamp. The
    // imported Portfolio can be cloned as well.
    const imported = await importPortfolioV2({ importId: IMPORT_ID });
    const missing = await rejection(importPortfolioV2({ importId: "other" }));
    const cloned = await clonePortfolioV2(strategicPortfolio.id);
    const clonedImported = await clonePortfolioV2(importedPortfolio.id);
    const clonedUnknown = await rejection(
      clonePortfolioV2("99999999-9999-4999-8999-999999999999")
    );

    expect(imported.status).toBe(201);
    expect(imported.data).toEqual(importedPortfolio);
    expect(missing.status).toBe(404);
    expect(missing.payload).toMatchObject({ code: "not_found" });
    expect(cloned.data).toMatchObject({
      name: "Strategic fixture",
      id: CLONE_ID,
      lastUpdatedAt: CLONE_LAST_UPDATED_AT,
    });
    expect(clonedImported.data).toMatchObject({
      name: "Imported fixture",
      id: CLONE_ID,
    });
    expect(clonedUnknown.status).toBe(404);
  });

  it("orders Strategic class targets as the backend's asset class enum does", async () => {
    // GIVEN a Strategic Portfolio with equity and other class targets,
    // WHEN it is synchronized,
    // THEN the class targets are echoed with other first, then equity.
    const { data } = await syncPortfoliosV2(
      syncRequest([
        {
          ...submittedPortfolio,
          strategicAllocation: {
            assetClassTargets: [
              { assetClass: "equity", targetWeight: "70" },
              { assetClass: "other", targetWeight: "30" },
            ],
            assetTargets: [],
          },
        },
      ])
    );
    const echoed = data.updatedPortfolios.find(
      (p) => p.id === submittedPortfolio.id
    );

    expect(
      echoed?.strategicAllocation?.assetClassTargets.map((t) => t.assetClass)
    ).toEqual(["other", "equity"]);
  });

  it("serializes variable fees with explicit minimum and maximum fees", async () => {
    // GIVEN a Portfolio whose Portfolio-level fee is variable with no limits
    // and whose asset-level fee is variable with only a minimum fee and a
    // maximum fee impact,
    // WHEN it is synchronized,
    // THEN both levels echo minFee and maxFee (null when unset), the supplied
    // minimum is kept, and an unset maxFeeImpact stays omitted.
    const { data } = await syncPortfoliosV2(
      syncRequest([
        {
          ...submittedPortfolio,
          fees: { feeStructure: { type: "variable", feeRate: "0.1" } },
          assets: [
            {
              ...submittedPortfolio.assets[0],
              fees: {
                feeStructure: {
                  type: "variable",
                  feeRate: "0.2",
                  minFee: "1.5",
                },
                maxFeeImpact: "2",
              },
            },
            submittedPortfolio.assets[1],
          ],
        },
      ])
    );
    const echoed = data.updatedPortfolios.find(
      (p) => p.id === submittedPortfolio.id
    );
    const vwce = echoed?.assets.find((a) => a.asset.symbol === "VWCE.DE");

    expect(echoed?.fees).toEqual({
      feeStructure: {
        type: "variable",
        feeRate: "0.1",
        minFee: null,
        maxFee: null,
      },
    });
    expect(echoed?.fees && "maxFeeImpact" in echoed.fees).toBe(false);
    expect(vwce?.fees).toEqual({
      feeStructure: {
        type: "variable",
        feeRate: "0.2",
        minFee: "1.5",
        maxFee: null,
      },
      maxFeeImpact: "2",
    });
  });

  it("measures the search query length in characters", async () => {
    // GIVEN a query of 51 emoji (102 UTF-16 units) and another of 101 letters,
    // WHEN each is searched,
    // THEN the emoji query is accepted and the 101-character query is rejected
    // with a 400 on the query field.
    const emoji = await searchAssetsV2("yf", { query: "\u{1F600}".repeat(51) });
    const tooLong = await rejection(
      searchAssetsV2("yf", { query: "a".repeat(101) })
    );

    expect(emoji.data.outcome).toBe("empty");
    expect(tooLong.status).toBe(400);
    expect(tooLong.payload).toMatchObject({
      errors: [{ field: "query", message: "must be at most 100 characters" }],
    });
  });

  it("accepts every catalog fiat currency in FX requests", async () => {
    // GIVEN the eight fiat currencies of the backend's catalog and only the
    // EUR/USD market stored,
    // WHEN CHF/EUR (linked through the stored market) and CHF/USD (no
    // candidate market) are requested,
    // THEN CHF/EUR is pending and CHF/USD is unavailable, neither is a 400.
    const pending = await getFxRateV2({ base: "CHF", quote: "EUR" });
    const unavailable = await getFxRateV2({ base: "CHF", quote: "USD" });

    expect(pending.data).toMatchObject({ status: "pending", rate: null });
    expect(unavailable.data).toMatchObject({
      status: "unavailable",
      rate: null,
    });
  });

  it("answers requests without a bearer token with a plain 401", async () => {
    // GIVEN a client that has no access token,
    // WHEN a price is requested,
    // THEN the request fails with 401 and the plain text body the backend uses.
    configureApiClientAuth(null);

    const error = await rejection(getPricesV2({ asset: ["yf:AAPL"] }));

    expect(error.status).toBe(401);
    expect(error.payload).toBe("Unauthorized");
  });

  it("lets a test override one operation without touching the others", async () => {
    // GIVEN a per-test override of the prices handler,
    // WHEN prices and a lookup are requested,
    // THEN prices come from the override and the lookup keeps the shared answer.
    server.use(getGetPricesV2MockHandler({ prices: [] }));

    const prices = await getPricesV2({ asset: ["yf:AAPL"] });
    const lookup = await lookupAssetsV2({ asset: ["yf:AAPL"] });

    expect(prices.data.prices).toEqual([]);
    expect(lookup.data.assets).toHaveLength(1);
  });

  it("selects failure behavior through the scenario header", async () => {
    // GIVEN the partial-prices, conflict and rate-limit scenarios,
    // WHEN the matching operations send the scenario header (the prices request
    // starts with an unknown symbol),
    // THEN the first known asset is last-known and the other quotes are
    // unavailable, sync fails with 409 and search fails with 429, all with
    // structured error bodies.
    const prices = await getPricesV2(
      { asset: ["yf:NOPE", "yf:AAPL", "yf:VWCE.DE"] },
      scenario(scenarios.v2PricesPartial)
    );
    const conflict = await rejection(
      syncPortfoliosV2(syncRequest([]), scenario(scenarios.v2SyncConflict))
    );
    const limited = await rejection(
      searchAssetsV2(
        "yf",
        { query: "apple" },
        scenario(scenarios.v2SearchRateLimited)
      )
    );

    expect(prices.data.prices.map((p) => [p.status, p.source])).toEqual([
      ["unavailable", null],
      ["usable", "lastKnown"],
      ["unavailable", null],
    ]);
    expect(prices.data.prices[1].error?.kind).toBe("providerError");
    expect(conflict.status).toBe(409);
    expect(conflict.payload).toMatchObject({ code: "serialization_conflict" });
    expect(limited.status).toBe(429);
    expect(limited.payload).toMatchObject({ code: "rate_limited" });
  });

  it("reports pending or unavailable rates for pairs with no stored rate", async () => {
    // GIVEN only the EUR/USD market is stored,
    // WHEN EUR/GBP (linked through a stored market that cannot answer it) and
    // USD/GBP (no candidate market at all) are requested,
    // THEN EUR/GBP is pending with no error and USD/GBP is unavailable with
    // the generic unavailable failure.
    const linked = await getFxRateV2({ base: "EUR", quote: "GBP" });
    const unlinked = await getFxRateV2({ base: "USD", quote: "GBP" });

    expect(linked.data).toMatchObject({
      status: "pending",
      rate: null,
      error: null,
    });
    expect(unlinked.data).toMatchObject({
      status: "unavailable",
      rate: null,
      error: { kind: "unavailable" },
    });
  });

  it("rejects the structural sync rules with the backend's messages and paths", async () => {
    // GIVEN submissions that each break one structural rule: a target on a
    // strategic asset, a simple asset without target, strategic targets in
    // simple mode, a strategic Portfolio without allocation, a target for an
    // asset outside the Portfolio, a three-decimal target, a duplicate
    // deletion and a Portfolio both synchronized and deleted,
    // WHEN each is synchronized,
    // THEN each fails with a 400 naming the exact field path and message.
    const vwce = submittedPortfolio.assets[0];
    const simple = (extra: Partial<PortfolioV2Request> = {}) => ({
      ...submittedPortfolio,
      allocationMode: "simple" as const,
      strategicAllocation: undefined,
      assets: [{ ...vwce, targetWeight: "100" }],
      ...extra,
    });
    const strategic = (extra: Partial<PortfolioV2Request> = {}) => ({
      ...submittedPortfolio,
      ...extra,
    });
    const cases: [SyncPortfoliosV2Request, string, string][] = [
      [
        syncRequest([strategic({ assets: [{ ...vwce, targetWeight: "50" }] })]),
        "portfolios[0].assets[0].targetWeight",
        "must be null in strategic allocation mode",
      ],
      [
        syncRequest([simple({ assets: [vwce] })]),
        "portfolios[0].assets[0].targetWeight",
        "is required in simple allocation mode",
      ],
      [
        syncRequest([
          simple({
            strategicAllocation: {
              assetClassTargets: [
                { assetClass: "equity", targetWeight: "100" },
              ],
              assetTargets: [],
            },
          }),
        ]),
        "portfolios[0].strategicAllocation.assetClassTargets",
        "must be empty in simple allocation mode",
      ],
      [
        syncRequest([strategic({ strategicAllocation: undefined })]),
        "portfolios[0].strategicAllocation",
        "is required in strategic allocation mode",
      ],
      [
        syncRequest([
          strategic({
            strategicAllocation: {
              assetClassTargets: [],
              assetTargets: [
                {
                  asset: { provider: "yf", symbol: "AAPL" },
                  relativeTargetWeight: "1",
                },
              ],
            },
          }),
        ]),
        "portfolios[0].strategicAllocation.assetTargets[0].asset",
        "must reference an Asset in the same Portfolio",
      ],
      [
        syncRequest([
          simple({ assets: [{ ...vwce, targetWeight: "33.333" }] }),
        ]),
        "portfolios[0].assets[0].targetWeight",
        "must have at most two decimal places",
      ],
      [
        syncRequest([], [simplePortfolio.id, simplePortfolio.id]),
        "deletedPortfolios[1]",
        "duplicate Portfolio id",
      ],
      [
        syncRequest([simple()], [submittedPortfolio.id]),
        "portfolios[0].id",
        "cannot be both synchronized and deleted",
      ],
    ];

    for (const [request, field, message] of cases) {
      const error = await rejection(syncPortfoliosV2(request));
      expect(error.status).toBe(400);
      expect(error.payload).toMatchObject({
        code: "validation_error",
        message: "The Portfolio aggregate is invalid.",
        errors: [{ field, message }],
      });
    }
  });

  it("answers HTTP error scenarios with the backend's structured bodies", async () => {
    // GIVEN each HTTP error scenario,
    // WHEN the operation that honors it is called with the scenario header (the
    // invalid and forbidden sync scenarios with one submitted Portfolio),
    // THEN the call fails with the scenario's status and the backend's fixed
    // code, message and field errors.
    const providerUnavailable = {
      code: "provider_unavailable",
      message: "An asset provider is unavailable; retry the request later.",
      errors: [],
    };
    const marketError = {
      code: "internal_error",
      message: "The market data could not be read.",
      errors: [],
    };
    // These two scenarios name fixed field paths of the first submitted
    // Portfolio, so the request submits one.
    const sync = (name: string) =>
      syncPortfoliosV2(syncRequest([submittedPortfolio]), scenario(name));
    const cases: [() => Promise<unknown>, number, object][] = [
      [
        () => sync(scenarios.v2SyncInvalid),
        400,
        {
          code: "validation_error",
          message: "The Portfolio aggregate is invalid.",
          errors: [
            { field: "portfolios[0].name", message: "must not be empty" },
          ],
        },
      ],
      [
        () => sync(scenarios.v2SyncForbidden),
        403,
        {
          code: "ownership_error",
          message: "The Portfolio does not belong to the authenticated user.",
          errors: [
            {
              field: "portfolios[0].id",
              message: "the resource does not belong to the authenticated user",
            },
          ],
        },
      ],
      [() => sync(scenarios.v2ProviderUnavailable), 502, providerUnavailable],
      [
        () =>
          importPortfolioV2(
            { importId: IMPORT_ID },
            scenario(scenarios.v2ProviderUnavailable)
          ),
        502,
        providerUnavailable,
      ],
      [
        () =>
          clonePortfolioV2(
            simplePortfolio.id,
            scenario(scenarios.v2ProviderUnavailable)
          ),
        502,
        providerUnavailable,
      ],
      [
        () =>
          searchAssetsV2(
            "yf",
            { query: "a" },
            scenario(scenarios.v2MarketError)
          ),
        500,
        marketError,
      ],
      [
        () =>
          getFxRateV2(
            { base: "EUR", quote: "USD" },
            scenario(scenarios.v2MarketError)
          ),
        500,
        marketError,
      ],
      [
        () =>
          getPricesV2(
            { asset: ["yf:AAPL"] },
            scenario(scenarios.v2MarketError)
          ),
        500,
        marketError,
      ],
    ];

    for (const [call, status, body] of cases) {
      const error = await rejection(call());
      expect(error.status).toBe(status);
      expect(error.payload).toEqual(body);
    }
  });

  it("reports provider failures in 200 search and FX responses", async () => {
    // GIVEN the search provider-error, search malformed and FX unavailable
    // scenarios,
    // WHEN each operation is called with its scenario header,
    // THEN the responses succeed and carry the failure outcome with the
    // backend's fixed sentence and no results, rate or source.
    const providerError = await searchAssetsV2(
      "yf",
      { query: "apple" },
      scenario(scenarios.v2SearchProviderError)
    );
    const malformed = await searchAssetsV2(
      "yf",
      { query: "apple" },
      scenario(scenarios.v2SearchMalformed)
    );
    const fx = await getFxRateV2(
      { base: "EUR", quote: "USD" },
      scenario(scenarios.v2FxUnavailable)
    );

    expect(providerError.data).toMatchObject({
      outcome: "providerError",
      results: [],
      error: {
        kind: "providerError",
        message: "The provider could not be reached or answered with an error.",
        occurredAt: null,
      },
    });
    expect(malformed.data).toMatchObject({
      outcome: "malformed",
      results: [],
      error: {
        kind: "malformed",
        message: "The provider answered with an unreadable payload.",
      },
    });
    expect(fx.data).toMatchObject({
      status: "unavailable",
      rate: null,
      source: null,
      legs: [],
      error: { kind: "unavailable" },
    });
  });

  it("tombstones every Portfolio in the deleted-sync scenario", async () => {
    // GIVEN the deleted-sync scenario and a request that submits one
    // Portfolio and deletes none,
    // WHEN it is synchronized with the scenario header,
    // THEN nothing is updated and the submitted and both stored Portfolios
    // are returned as deleted.
    const { data } = await syncPortfoliosV2(
      syncRequest([submittedPortfolio]),
      scenario(scenarios.v2SyncDeleted)
    );

    expect(data.updatedPortfolios).toEqual([]);
    expect(data.deletedPortfolios).toEqual([
      submittedPortfolio.id,
      simplePortfolio.id,
      strategicPortfolio.id,
    ]);
  });
});
