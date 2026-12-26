import { useQuery } from "@tanstack/react-query";
import type { QueryFunctionContext } from "@tanstack/react-query";
import {
  getAssetsChart,
  getGetPriceQueryKey,
  getPrice,
} from "@dcapal/api-client";

import { queryClient, PRICE_STALE_TIME } from "./queryClient";

/** Identifies the backend or market-data provider used for an asset price. */
export const Provider = Object.freeze({
  DCA_PAL: "DCAPal",
  YF: "YF",
});

/** Classifies the recoverable failures returned by price-provider adapters. */
export const FetchError = Object.freeze({
  BAD_DATA: "BAD_DATA",
  REQUEST_CANCELED: "REQUEST_CANCELED",
});

/** The provider values accepted by the frontend price adapters. */
export type Provider = (typeof Provider)[keyof typeof Provider];

/** The fetch-error values understood by the frontend price adapters. */
export type FetchError = (typeof FetchError)[keyof typeof FetchError];

type PriceRequest = {
  symbol: string;
  quote: string;
  signal?: AbortSignal;
};

type YahooPriceRequest = PriceRequest & {
  validCcys: string[];
};

type YahooPrice = {
  price: number;
  baseCcy: string;
};

type PriceQueryContext = Pick<QueryFunctionContext, "signal">;

const toUnixTimestamp = (date: Date, startOfDay: boolean) => {
  const value = new Date(date.getTime());
  if (startOfDay) value.setUTCHours(0, 0, 0, 0);
  return Math.floor(value.getTime() / 1000);
};

const getLastFourDays = () => {
  // Yahoo's chart endpoint needs a window because the latest close is not
  // guaranteed to be present at the current timestamp.
  const date = new Date();
  date.setDate(date.getDate() - 4);
  return {
    startPeriod: toUnixTimestamp(date, true),
    endPeriod: toUnixTimestamp(new Date(), false),
  };
};

/**
 * Currencies Yahoo quotes in a minor unit (pence, cents, agorot), keyed by the
 * case-sensitive code Yahoo reports and mapped to their major currency.
 * Mirrors `MINOR_UNITS` in the backend's listed-price domain.
 */
const MINOR_UNITS: ReadonlyMap<string, string> = new Map([
  ["GBp", "gbp"],
  ["GBX", "gbp"],
  ["ZAc", "zar"],
  ["ILA", "ils"],
  ["ILa", "ils"],
]);

/** Number of minor units in one major unit. */
const MINOR_PER_MAJOR = 100;

const isValidClosePrice = (value: number | null): value is number =>
  typeof value === "number" && Number.isFinite(value) && value !== 0;

/** Fetches an asset price directly from the DCA-Pal API. */
export const fetchDcaPalPrice = async ({
  symbol,
  quote,
  signal,
}: PriceRequest): Promise<number> => {
  const response = await getPrice(symbol, { quote }, { signal });
  return response.data.price;
};

/** Fetches a Yahoo close price and converts it to the requested quote currency. */
export const fetchYahooPrice = async ({
  symbol,
  quote,
  validCcys,
  signal,
}: YahooPriceRequest): Promise<YahooPrice> => {
  const response = await getAssetsChart(symbol, getLastFourDays(), { signal });
  const chart = response.data.chart;
  const result = chart?.result?.[0];
  const quotedCcy = result?.meta?.currency;
  // Minor units must be matched before lowercasing: `GBp` is pence, `GBP` pounds.
  const minorUnitCcy = quotedCcy ? MINOR_UNITS.get(quotedCcy) : undefined;
  const baseCcy = minorUnitCcy ?? quotedCcy?.toLowerCase();
  const supportedCurrencies = validCcys.map((ccy) => ccy.toLowerCase());

  if (!result || !baseCcy || !supportedCurrencies.includes(baseCcy)) {
    throw new Error(FetchError.BAD_DATA);
  }

  const closePrices = result.indicators?.quote?.[0]?.close;
  const closePrice = Array.isArray(closePrices)
    ? [...closePrices].reverse().find(isValidClosePrice)
    : undefined;

  if (closePrice === undefined) {
    throw new Error(FetchError.BAD_DATA);
  }

  const price =
    minorUnitCcy === undefined ? closePrice : closePrice / MINOR_PER_MAJOR;

  if (baseCcy === quote.toLowerCase()) {
    return { price, baseCcy };
  }

  const conversion = await getPrice(baseCcy, { quote }, { signal });
  return {
    price: price * conversion.data.price,
    baseCcy,
  };
};

/** Builds the cache key for a Yahoo price request. */
export const getYahooPriceQueryKey = (
  symbol: string,
  quote: string,
  validCcys: string[]
) => ["price-provider", Provider.YF, symbol, quote, [...validCcys].sort()];

/** Reads a Yahoo price through the shared TanStack Query cache. */
export const useYahooPrice = ({
  symbol,
  quote,
  validCcys,
  enabled = true,
}: YahooPriceRequest & { enabled?: boolean }) =>
  useQuery<YahooPrice>({
    queryKey: getYahooPriceQueryKey(symbol, quote, validCcys),
    queryFn: ({ signal }: PriceQueryContext) =>
      fetchYahooPrice({ symbol, quote, validCcys, signal }),
    enabled:
      enabled &&
      Boolean(symbol) &&
      Boolean(quote) &&
      Array.isArray(validCcys) &&
      validCcys.length > 0,
    staleTime: PRICE_STALE_TIME,
  });

/** Reads or fetches a DCA-Pal price through the shared query cache. */
export const getDcaPalPrice = (symbol: string, quote: string) =>
  queryClient.fetchQuery({
    queryKey: getGetPriceQueryKey(symbol, { quote }),
    queryFn: ({ signal }: PriceQueryContext) =>
      fetchDcaPalPrice({ symbol, quote, signal }),
    staleTime: PRICE_STALE_TIME,
  });

/** Reads or fetches a converted Yahoo price through the shared query cache. */
export const getYahooPrice = (
  symbol: string,
  quote: string,
  validCcys: string[]
) =>
  queryClient.fetchQuery({
    queryKey: getYahooPriceQueryKey(symbol, quote, validCcys),
    queryFn: ({ signal }: PriceQueryContext) =>
      fetchYahooPrice({ symbol, quote, validCcys, signal }),
    staleTime: PRICE_STALE_TIME,
  });

/**
 * Resolves a provider price and turns unusable provider data into `null`.
 *
 * Fiat cash assets are priced by the DCA-Pal price API whether they are stored
 * as `DCAPal` (older client copies) or `YF` (current backend), because Yahoo
 * has no chart for a bare currency symbol.
 */
export const getPriceForProvider = async (
  provider: Provider,
  validCcys: string[],
  symbol: string,
  quote: string
): Promise<number | null> => {
  try {
    const isSupportedFiat = validCcys.some(
      (ccy) => ccy.toLowerCase() === symbol.toLowerCase()
    );
    if (
      provider === Provider.DCA_PAL ||
      (provider === Provider.YF && isSupportedFiat)
    ) {
      return await getDcaPalPrice(symbol, quote);
    }

    const result = await getYahooPrice(symbol, quote, validCcys);
    return result.price;
  } catch (error: unknown) {
    if (error instanceof Error && error.message === FetchError.BAD_DATA) {
      return null;
    }
    console.error(error);
    return null;
  }
};
