import { QueryClient } from "@tanstack/react-query";
import { setupServer } from "msw/node";
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";

import { HttpResponse } from "msw";

import { getGetPriceQueryOptions, syncPortfoliosV2 } from "./gen";
import type {
  PortfolioV2Request,
  SyncPortfoliosV2Request,
  V2ErrorResponse,
} from "./gen/model";
import {
  getGetPriceMockHandler,
  getSyncPortfoliosV2MockHandler,
} from "./gen-mocks/index.msw";
import {
  ApiClientError,
  configureApiClientBaseUrl,
  resetApiClientConfiguration,
} from ".";

const server = setupServer(
  getGetPriceMockHandler({ price: 123.45, ts: 1_700_000_000 }),
);

describe("generated API client", () => {
  beforeAll(() => server.listen());
  afterEach(() => {
    server.resetHandlers();
    resetApiClientConfiguration();
  });
  afterAll(() => server.close());

  it("fetches a generated query through TanStack Query and MSW", async () => {
    configureApiClientBaseUrl("http://localhost/api");
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const result = await queryClient.fetchQuery(
      getGetPriceQueryOptions("btc", { quote: "usd" }),
    );

    expect(result.data).toEqual({ price: 123.45, ts: 1_700_000_000 });
    expect(result.status).toBe(200);
  });

  it("keeps decimal strings byte-identical through a v2 sync round trip", async () => {
    // GIVEN a Portfolio whose decimals a JavaScript number would damage, and a
    // server that answers with exactly the Portfolios it received,
    // WHEN it is synchronized through the generated v2 client,
    // THEN the server receives and the client returns the same decimal strings.
    configureApiClientBaseUrl("http://localhost/api");
    const portfolio: PortfolioV2Request = {
      id: "7c9e6679-7425-40de-944b-e07fc1f90ae7",
      name: "Decimals",
      quoteCurrency: "EUR",
      allocationMode: "simple",
      lastUpdatedAt: "2026-03-01T10:00:00Z",
      assets: [
        {
          asset: { provider: "yf", symbol: "VWCE.DE" },
          quantity: "0.123456789012345678",
          averageBuyPrice: "10.00",
          targetWeight: "100.00",
        },
      ],
    };
    let received: SyncPortfoliosV2Request | undefined;
    server.use(
      getSyncPortfoliosV2MockHandler(async ({ request }) => {
        received = (await request.json()) as SyncPortfoliosV2Request;
        return {
          updatedPortfolios: received.portfolios,
          deletedPortfolios: [],
        };
      }),
    );

    const { data } = await syncPortfoliosV2({
      schemaVersion: 2,
      portfolios: [portfolio],
      deletedPortfolios: [],
    });

    const [sent] = received?.portfolios ?? [];
    expect(sent.assets[0]).toMatchObject({
      quantity: "0.123456789012345678",
      averageBuyPrice: "10.00",
      targetWeight: "100.00",
    });
    expect(data.updatedPortfolios[0].assets[0]).toMatchObject({
      quantity: "0.123456789012345678",
      averageBuyPrice: "10.00",
      targetWeight: "100.00",
    });
  });

  it("surfaces a v2 error response whole on ApiClientError", async () => {
    // GIVEN a server that rejects a synchronization with a 400 V2ErrorResponse,
    // WHEN the generated v2 client sends it,
    // THEN the call rejects with an ApiClientError carrying the 400 status and
    // the complete error body as its payload.
    configureApiClientBaseUrl("http://localhost/api");
    const body: V2ErrorResponse = {
      code: "validation_error",
      message: "The Portfolio aggregate is invalid.",
      errors: [{ field: "portfolios[0].name", message: "must not be empty" }],
    };
    server.use(
      getSyncPortfoliosV2MockHandler(() => {
        throw HttpResponse.json(body, { status: 400 });
      }),
    );

    const error = await syncPortfoliosV2({
      schemaVersion: 2,
      portfolios: [],
      deletedPortfolios: [],
    }).catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(ApiClientError);
    expect((error as ApiClientError).status).toBe(400);
    expect((error as ApiClientError).payload).toEqual(body);
  });
});
