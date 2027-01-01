import type { AssetRefV2, PortfolioV2Response } from "@dcapal/api-client/model";

/** A tradable asset known to the fixture backend, with its current price. */
export interface FixtureAsset {
  provider: AssetRefV2["provider"];
  symbol: string;
  name: string;
  currency: string;
  aclass: "equity" | "bond" | "cash" | "crypto" | "commodity" | "other";
  venue: string | null;
  /** Decimal string of the current provider price, in `currency`. */
  price: string;
}

/** Fixed time at which every fixture quote was observed at its provider. */
export const QUOTE_OBSERVED_AT = "2026-03-02T16:30:00Z";

/** Fixed time at which every fixture quote was fetched and stored. */
export const QUOTE_FETCHED_AT = "2026-03-02T16:30:05Z";

/** The small asset universe that lookup, search and prices resolve against. */
export const fixtureAssets = [
  {
    provider: "yf",
    symbol: "VWCE.DE",
    name: "Vanguard FTSE All-World UCITS ETF",
    currency: "EUR",
    aclass: "equity",
    venue: "XETRA",
    price: "118.42",
  },
  {
    provider: "yf",
    symbol: "AGGH.MI",
    name: "iShares Core Global Aggregate Bond UCITS ETF",
    currency: "EUR",
    aclass: "bond",
    venue: "Borsa Italiana",
    price: "4.915",
  },
  {
    provider: "yf",
    symbol: "AAPL",
    name: "Apple Inc.",
    currency: "USD",
    aclass: "equity",
    venue: "NASDAQ",
    price: "212.75",
  },
  {
    provider: "kraken",
    symbol: "BTC",
    name: "Bitcoin",
    currency: "USD",
    aclass: "crypto",
    venue: null,
    price: "84250.1",
  },
] as const satisfies readonly FixtureAsset[];

/** Fiat currencies the FX endpoint accepts, as in the backend's fiat catalog. */
export const fixtureFiat = [
  "AED",
  "AUD",
  "CAD",
  "CHF",
  "EUR",
  "GBP",
  "JPY",
  "USD",
] as const;

/** Directly stored FX markets; the opposite direction is served as an inverse. */
export const fixtureFxMarkets = [
  { base: "EUR", quote: "USD", rate: "1.08" },
] as const;

/** A Simple-mode Portfolio held by the fixture backend. */
export const simplePortfolio = {
  id: "7c9e6679-7425-40de-944b-e07fc1f90ae7",
  name: "Simple fixture",
  quoteCurrency: "EUR",
  allocationMode: "simple",
  driftBand: "5",
  fees: { feeStructure: { type: "zeroFee" } },
  assets: [
    {
      asset: { provider: "yf", symbol: "AGGH.MI" },
      quantity: "20",
      fees: null,
      averageBuyPrice: "4.80",
      targetWeight: "40",
    },
    {
      asset: { provider: "yf", symbol: "VWCE.DE" },
      quantity: "10.5",
      fees: null,
      averageBuyPrice: "110.00",
      targetWeight: "60",
    },
  ],
  strategicAllocation: { assetClassTargets: [], assetTargets: [] },
  lastUpdatedAt: "2026-03-01T10:00:00Z",
} satisfies PortfolioV2Response;

/** A Strategic-mode Portfolio held by the fixture backend. */
export const strategicPortfolio = {
  id: "0b8f7a3e-5c2d-4e61-9f0a-3d7b1c4e8a52",
  name: "Strategic fixture",
  quoteCurrency: "EUR",
  allocationMode: "strategic",
  driftBand: "5",
  fees: null,
  assets: [
    {
      asset: { provider: "kraken", symbol: "BTC" },
      quantity: "0.015",
      fees: null,
      manualPrice: "80000.00",
    },
    {
      asset: { provider: "yf", symbol: "AGGH.MI" },
      quantity: "30",
      fees: null,
    },
    {
      asset: { provider: "yf", symbol: "VWCE.DE" },
      quantity: "12",
      fees: null,
    },
  ],
  strategicAllocation: {
    assetClassTargets: [
      { assetClass: "equity", targetWeight: "60" },
      { assetClass: "bond", targetWeight: "30" },
      { assetClass: "crypto", targetWeight: "10" },
    ],
    assetTargets: [
      {
        asset: { provider: "kraken", symbol: "BTC" },
        relativeTargetWeight: "100",
      },
      {
        asset: { provider: "yf", symbol: "AGGH.MI" },
        relativeTargetWeight: "100",
      },
      {
        asset: { provider: "yf", symbol: "VWCE.DE" },
        relativeTargetWeight: "100",
      },
    ],
  },
  lastUpdatedAt: "2026-03-01T11:30:00Z",
} satisfies PortfolioV2Response;

/** The Portfolios the fixture backend holds before any request. */
export const storedPortfolios: readonly PortfolioV2Response[] = [
  simplePortfolio,
  strategicPortfolio,
];

/** The import identifier that resolves to {@link importedPortfolio}. */
export const IMPORT_ID = "fixture-import-portfolio";

/** The Portfolio created by importing {@link IMPORT_ID}. */
export const importedPortfolio = {
  id: "5f1c2d9a-3b47-4a86-8e15-9c0d2f6b7a31",
  name: "Imported fixture",
  quoteCurrency: "EUR",
  allocationMode: "simple",
  fees: null,
  assets: [
    {
      asset: { provider: "yf", symbol: "VWCE.DE" },
      quantity: "5",
      fees: null,
      targetWeight: "100",
    },
  ],
  strategicAllocation: null,
  lastUpdatedAt: "2026-03-03T09:00:00Z",
} satisfies PortfolioV2Response;

/** Identifier every cloned Portfolio receives. */
export const CLONE_ID = "a3bb189e-8bf9-4888-9912-ace4e6543002";

/** Last-updated time every cloned Portfolio receives. */
export const CLONE_LAST_UPDATED_AT = "2026-03-04T12:00:00Z";
