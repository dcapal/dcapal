import { HttpResponse } from "msw";
import {
  getClonePortfolioV2MockHandler,
  getGetFxRateV2MockHandler,
  getGetPricesV2MockHandler,
  getImportPortfolioV2MockHandler,
  getLookupAssetsV2MockHandler,
  getSearchAssetsV2MockHandler,
  getSyncPortfoliosV2MockHandler,
} from "@dcapal/api-client/mocks";
import type {
  AssetRefV2,
  FailureKindV2,
  FailureV2,
  FoundAssetV2,
  FxRateV2Response,
  PortfolioV2Request,
  PortfolioV2Response,
  PriceV2,
  SearchAssetsV2Response,
  SyncPortfoliosV2Request,
  SyncPortfoliosV2Response,
  V2ErrorResponse,
  V2FieldError,
} from "@dcapal/api-client/model";

import {
  CLONE_ID,
  CLONE_LAST_UPDATED_AT,
  IMPORT_ID,
  QUOTE_FETCHED_AT,
  QUOTE_OBSERVED_AT,
  fixtureAssets,
  fixtureFiat,
  fixtureFxMarkets,
  importedPortfolio,
  storedPortfolios,
} from "./fixtures";

// Error codes, messages and field paths mirror the backend's `rest/error.rs`.
const PROVIDERS = ["yf", "kraken"] as const;
const PROVIDER_NAMES = PROVIDERS.join(", ");
const MAX_LOOKUP_ASSETS = 20;
const MAX_SEARCH_QUERY_CHARS = 100;
// The backend sorts classes by its AssetClass enum, which declares Other first.
const ASSET_CLASS_ORDER = [
  "other",
  "equity",
  "bond",
  "cash",
  "crypto",
  "commodity",
];

/** Stops the resolver and answers with a structured v2 error response. */
const reject = (
  status: number,
  code: string,
  message: string,
  errors: V2FieldError[] = []
): never => {
  throw HttpResponse.json({ code, message, errors } satisfies V2ErrorResponse, {
    status,
  });
};

const rejectInvalidLookup = (field: string, message: string): never =>
  reject(400, "validation_error", "The asset lookup request is invalid.", [
    { field, message },
  ]);

const rejectInvalidMarketRequest = (field: string, message: string): never =>
  reject(400, "validation_error", "The market-data request is invalid.", [
    { field, message },
  ]);

const rejectMarketError = (): never =>
  reject(500, "internal_error", "The market data could not be read.");

const rejectProviderUnavailable = (): never =>
  reject(
    502,
    "provider_unavailable",
    "An asset provider is unavailable; retry the request later."
  );

/** The scenario named by the `x-e2e-scenario` header, ignoring any `:suffix`. */
const scenarioOf = (request: Request): string =>
  (request.headers.get("x-e2e-scenario") ?? "default").split(":")[0];

/** Rejects requests without a bearer token, as the backend does (plain body). */
const requireBearer = (request: Request): void => {
  if (!/^Bearer\s+\S+/.test(request.headers.get("authorization") ?? "")) {
    throw new HttpResponse("Unauthorized", { status: 401 });
  }
};

const refKey = (ref: AssetRefV2): string => `${ref.provider}:${ref.symbol}`;

const findAsset = (ref: AssetRefV2) =>
  fixtureAssets.find(
    (asset) => asset.provider === ref.provider && asset.symbol === ref.symbol
  );

const compareText = (a: string, b: string): number =>
  a < b ? -1 : a > b ? 1 : 0;

const compareRefs = (a: AssetRefV2, b: AssetRefV2): number =>
  compareText(a.provider, b.provider) || compareText(a.symbol, b.symbol);

const normalizeRef = (ref: AssetRefV2): AssetRefV2 => ({
  provider: ref.provider,
  symbol: ref.symbol.trim().toUpperCase(),
});

const unique = (values: string[]): string[] => [...new Set(values)];

/**
 * Parses the repeated `asset=<provider>:<symbol>` query into distinct
 * references in request order, rejecting it as the backend does.
 */
const parseAssetQuery = (request: Request): AssetRefV2[] => {
  const raw = new URL(request.url).searchParams.getAll("asset");
  if (raw.length === 0) {
    return rejectInvalidLookup("asset", "at least one asset is required");
  }
  if (raw.length > MAX_LOOKUP_ASSETS) {
    return rejectInvalidLookup(
      "asset",
      `at most ${MAX_LOOKUP_ASSETS} assets can be looked up at once`
    );
  }

  const refs = raw.map((value, index): AssetRefV2 => {
    const separator = value.indexOf(":");
    if (separator < 0) {
      return rejectInvalidLookup(
        `asset[${index}]`,
        "must have the form <provider>:<symbol>"
      );
    }
    const provider = value.slice(0, separator).trim().toLowerCase();
    if (!(PROVIDERS as readonly string[]).includes(provider)) {
      return rejectInvalidLookup(
        `asset[${index}]`,
        `provider must be one of ${PROVIDER_NAMES}`
      );
    }
    const ref = normalizeRef({
      provider: provider as AssetRefV2["provider"],
      symbol: value.slice(separator + 1),
    });
    if (!ref.symbol) {
      return rejectInvalidLookup(`asset[${index}]`, "symbol must not be empty");
    }
    return ref;
  });

  const seen = new Set<string>();
  return refs.filter((ref) => !seen.has(refKey(ref)) && seen.add(refKey(ref)));
};

/** The fixed sentence the backend sends for each failure kind. */
const FAILURE_MESSAGES: Record<FailureKindV2, string> = {
  unavailable: "The provider has no usable price.",
  providerError: "The provider could not be reached or answered with an error.",
  malformed: "The provider answered with an unreadable payload.",
  busy: "The service is busy; retry shortly.",
};

const failure = (
  kind: FailureKindV2,
  occurredAt: string | null = null
): FailureV2 => ({ kind, message: FAILURE_MESSAGES[kind], occurredAt });

/** A usable price straight from the provider. */
const providerPrice = (ref: AssetRefV2): PriceV2 => {
  const asset = findAsset(ref)!;
  return {
    asset: ref,
    provider: ref.provider,
    currency: asset.currency,
    price: asset.price,
    observedAt: QUOTE_OBSERVED_AT,
    fetchedAt: QUOTE_FETCHED_AT,
    source: "provider",
    status: "usable",
    error: null,
  };
};

/** A usable price kept from an earlier refresh, next to the failed refresh. */
const lastKnownPrice = (ref: AssetRefV2): PriceV2 => ({
  ...providerPrice(ref),
  source: "lastKnown",
  error: failure("providerError", "2026-03-02T16:45:00Z"),
});

/** A price the provider cannot supply: no price, no source, a failure. */
const unavailablePrice = (ref: AssetRefV2): PriceV2 => ({
  asset: ref,
  provider: ref.provider,
  currency: null,
  price: null,
  observedAt: null,
  fetchedAt: null,
  source: null,
  status: "unavailable",
  error: failure("unavailable"),
});

/** A rate with no value: the status says why, and no leg contributes. */
const unratedFx = (
  base: string,
  quote: string,
  status: "pending" | "unavailable"
): FxRateV2Response => ({
  base,
  quote,
  rate: null,
  provider: null,
  observedAt: null,
  fetchedAt: null,
  synthetic: "none",
  legs: [],
  source: null,
  status,
  error: status === "unavailable" ? failure("unavailable") : null,
});

/**
 * Derives a rate from the stored markets like the backend: identity, then a
 * direct market, then its inverse. A pair with no rate is pending when a
 * stored market could link it (the market exists but cannot answer) and
 * unavailable when no stored market is a candidate. Triangulation through USD
 * is not modelled because only one market is stored.
 */
const fxResponse = (
  base: string,
  quote: string,
  scenario: string
): FxRateV2Response => {
  if (base === quote) {
    return {
      ...unratedFx(base, quote, "pending"),
      rate: "1",
      source: "provider",
      status: "usable",
    };
  }
  if (scenario === "v2-fx-unavailable") {
    return unratedFx(base, quote, "unavailable");
  }

  const direct = fixtureFxMarkets.find(
    (market) => market.base === base && market.quote === quote
  );
  const inverse = fixtureFxMarkets.find(
    (market) => market.base === quote && market.quote === base
  );
  const market = direct ?? inverse;
  if (!market) {
    const candidates = new Set([
      `${base}/${quote}`,
      `${quote}/${base}`,
      `${base}/USD`,
      `USD/${base}`,
      `${quote}/USD`,
      `USD/${quote}`,
    ]);
    const linked = fixtureFxMarkets.some((m) =>
      candidates.has(`${m.base}/${m.quote}`)
    );
    return unratedFx(base, quote, linked ? "pending" : "unavailable");
  }
  return {
    base,
    quote,
    // The backend renders rates with f64's shortest round-trip formatting.
    rate: direct ? market.rate : String(1 / Number(market.rate)),
    provider: "yf",
    observedAt: QUOTE_OBSERVED_AT,
    fetchedAt: QUOTE_FETCHED_AT,
    synthetic: direct ? "none" : "inverse",
    legs: [
      {
        base: market.base,
        quote: market.quote,
        provider: "yf",
        observedAt: QUOTE_OBSERVED_AT,
      },
    ],
    source: "provider",
    status: "usable",
    error: null,
  };
};

const OMITTED_WHEN_NULL = new Set([
  "driftBand",
  "aclassOverride",
  "targetWeight",
  "manualPrice",
  "averageBuyPrice",
  "maxFeeImpact",
]);

/** Drops the optional fields the backend omits from its JSON when empty. */
function dropAbsent<T extends object>(value: T): T {
  return Object.fromEntries(
    Object.entries(value).filter(
      ([key, field]) => field != null || !OMITTED_WHEN_NULL.has(key)
    )
  ) as T;
}

type SubmittedFees = NonNullable<PortfolioV2Request["fees"]>;

/**
 * Builds the stored form of submitted fees, at Portfolio or asset level: absent
 * fees stay null, and a variable fee structure always carries its minimum and
 * maximum fee, null when unset, as the backend serializes it.
 */
const storedFees = (fees: SubmittedFees | null | undefined) => {
  if (!fees) return null;
  const { feeStructure } = fees;
  return dropAbsent({
    ...fees,
    feeStructure:
      feeStructure.type === "variable"
        ? {
            ...feeStructure,
            minFee: feeStructure.minFee ?? null,
            maxFee: feeStructure.maxFee ?? null,
          }
        : feeStructure,
  });
};

/**
 * Builds the stored form of a submitted Portfolio: assets ordered by provider
 * then symbol, absolute targets only in Simple mode, a present Strategic
 * Allocation empty in Simple mode, and in Strategic mode ordered with a
 * relative target for every asset ("0" when none was submitted).
 */
const toStored = (portfolio: PortfolioV2Request): PortfolioV2Response => {
  const simple = portfolio.allocationMode === "simple";
  const { assets, strategicAllocation, fees, ...settings } = portfolio;
  const sortedAssets = assets
    .map(({ targetWeight, fees: assetFees, ...asset }) =>
      dropAbsent({
        ...asset,
        asset: normalizeRef(asset.asset),
        fees: storedFees(assetFees),
        ...(simple ? { targetWeight } : {}),
      })
    )
    .sort((a, b) => compareRefs(a.asset, b.asset));

  const relativeTargets = new Map(
    (strategicAllocation?.assetTargets ?? []).map((target) => [
      refKey(normalizeRef(target.asset)),
      target.relativeTargetWeight,
    ])
  );
  const allocation = !strategicAllocation
    ? null
    : simple
      ? { assetClassTargets: [], assetTargets: [] }
      : {
          assetClassTargets: [...strategicAllocation.assetClassTargets].sort(
            (a, b) =>
              ASSET_CLASS_ORDER.indexOf(a.assetClass) -
              ASSET_CLASS_ORDER.indexOf(b.assetClass)
          ),
          assetTargets: sortedAssets.map((entry) => ({
            asset: entry.asset,
            relativeTargetWeight:
              relativeTargets.get(refKey(entry.asset)) ?? "0",
          })),
        };

  return dropAbsent({
    ...settings,
    fees: storedFees(fees),
    assets: sortedAssets,
    strategicAllocation: allocation,
  });
};

const TWO_DECIMALS = "must have at most two decimal places";

/** Number of decimal places written in a decimal string. */
const scaleOf = (value: string): number => {
  const dot = value.indexOf(".");
  return dot < 0 ? 0 : value.length - dot - 1;
};

/**
 * Applies the structural rules of the backend's synchronization validation,
 * with its messages and field paths: deletion identifiers, targets per
 * allocation mode, Strategic targets that reference Portfolio assets, and
 * target weights with at most two decimals. No other rule is checked
 * (names, ranges, fees, quantities and duplicates are accepted as-is).
 */
const structuralErrors = (body: SyncPortfoliosV2Request): V2FieldError[] => {
  const errors: V2FieldError[] = [];
  const add = (field: string, message: string): void => {
    errors.push({ field, message });
  };

  const deleted = new Set<string>();
  body.deletedPortfolios.forEach((id, index) => {
    if (deleted.has(id))
      add(`deletedPortfolios[${index}]`, "duplicate Portfolio id");
    deleted.add(id);
  });

  body.portfolios.forEach((portfolio, i) => {
    const at = `portfolios[${i}]`;
    const simple = portfolio.allocationMode === "simple";
    const allocation = portfolio.strategicAllocation;
    if (deleted.has(portfolio.id)) {
      add(`${at}.id`, "cannot be both synchronized and deleted");
    }
    portfolio.assets.forEach((entry, j) => {
      if (entry.targetWeight != null && scaleOf(entry.targetWeight) > 2) {
        add(`${at}.assets[${j}].targetWeight`, TWO_DECIMALS);
      }
    });

    if (simple) {
      portfolio.assets.forEach((entry, j) => {
        if (entry.targetWeight == null) {
          add(
            `${at}.assets[${j}].targetWeight`,
            "is required in simple allocation mode"
          );
        }
      });
      if (allocation?.assetClassTargets.length) {
        add(
          `${at}.strategicAllocation.assetClassTargets`,
          "must be empty in simple allocation mode"
        );
      }
      if (allocation?.assetTargets.length) {
        add(
          `${at}.strategicAllocation.assetTargets`,
          "must be empty in simple allocation mode"
        );
      }
    } else {
      if (!allocation) {
        add(
          `${at}.strategicAllocation`,
          "is required in strategic allocation mode"
        );
      }
      portfolio.assets.forEach((entry, j) => {
        if (entry.targetWeight != null) {
          add(
            `${at}.assets[${j}].targetWeight`,
            "must be null in strategic allocation mode"
          );
        }
      });
    }

    if (allocation) {
      const held = new Set(
        portfolio.assets.map((entry) => refKey(normalizeRef(entry.asset)))
      );
      allocation.assetClassTargets.forEach((target, k) => {
        if (scaleOf(target.targetWeight) > 2) {
          add(
            `${at}.strategicAllocation.assetClassTargets[${k}].targetWeight`,
            TWO_DECIMALS
          );
        }
      });
      allocation.assetTargets.forEach((target, k) => {
        const path = `${at}.strategicAllocation.assetTargets[${k}]`;
        if (!held.has(refKey(normalizeRef(target.asset)))) {
          add(`${path}.asset`, "must reference an Asset in the same Portfolio");
        }
        if (scaleOf(target.relativeTargetWeight) > 2) {
          add(`${path}.relativeTargetWeight`, TWO_DECIMALS);
        }
      });
    }
  });
  return errors;
};

/** Reports every submitted asset that is not part of the fixture universe. */
const unresolvedAssetErrors = (
  portfolios: PortfolioV2Request[]
): V2FieldError[] =>
  portfolios.flatMap((portfolio, i) =>
    portfolio.assets.flatMap((entry, j) =>
      findAsset(normalizeRef(entry.asset))
        ? []
        : [
            {
              field: `portfolios[${i}].assets[${j}].asset`,
              message: "is not a known asset",
            },
          ]
    )
  );

/**
 * Plans a synchronization like the backend: a stored Portfolio that is not
 * older than the submitted one wins, other submissions are accepted, stored
 * Portfolios the request does not mention are returned, and requested
 * deletions are acknowledged once.
 */
const planSync = (
  request: SyncPortfoliosV2Request
): SyncPortfoliosV2Response => {
  const stored = new Map(storedPortfolios.map((p) => [p.id, p]));
  const updatedPortfolios = request.portfolios.map((submitted) => {
    const current = stored.get(submitted.id);
    const storedWins =
      current &&
      Date.parse(current.lastUpdatedAt) >= Date.parse(submitted.lastUpdatedAt);
    return storedWins ? current : toStored(submitted);
  });

  const mentioned = new Set([
    ...request.portfolios.map((p) => p.id),
    ...request.deletedPortfolios,
  ]);
  updatedPortfolios.push(
    ...storedPortfolios.filter((p) => !mentioned.has(p.id))
  );

  return {
    updatedPortfolios,
    deletedPortfolios: unique(request.deletedPortfolios),
  };
};

/**
 * Shared MSW handlers for the v2 API, with fixed data and request-aware
 * answers. Header scenarios (`x-e2e-scenario`) select HTTP errors
 * (`v2-sync-invalid`, `v2-sync-forbidden`, `v2-sync-conflict`,
 * `v2-search-rate-limited`, `v2-market-error`, `v2-provider-unavailable`),
 * 200 responses that carry failures (`v2-prices-partial`, `v2-fx-unavailable`,
 * `v2-search-provider-error`, `v2-search-malformed`) and tombstones
 * (`v2-sync-deleted`). Every handler requires a bearer token and is stateless.
 * The `v2-sync-invalid` and `v2-sync-forbidden` scenarios report fixed field
 * paths (`portfolios[0].name`, `portfolios[0].id`), so they need at least one
 * submitted Portfolio to be meaningful. Every clone receives the same fixed
 * `CLONE_ID`; a Portfolio that exists only because a sync echoed it (or any
 * unknown id) answers 404, since the mock keeps no state.
 */
export const v2Handlers = [
  getLookupAssetsV2MockHandler(({ request }) => {
    requireBearer(request);
    const refs = parseAssetQuery(request);
    const known = refs.map((ref) => ({ ref, asset: findAsset(ref) }));
    return {
      assets: known.flatMap(({ asset }) =>
        asset
          ? [
              {
                provider: asset.provider,
                symbol: asset.symbol,
                name: asset.name,
                currency: asset.currency,
                aclass: asset.aclass,
              },
            ]
          : []
      ),
      notFound: known.filter(({ asset }) => !asset).map(({ ref }) => ref),
    };
  }),

  getSearchAssetsV2MockHandler(({ request, params }) => {
    requireBearer(request);
    const scenario = scenarioOf(request);
    if (scenario === "v2-search-rate-limited") {
      reject(
        429,
        "rate_limited",
        "The provider rate limit is exhausted; retry later."
      );
    }
    if (scenario === "v2-market-error") rejectMarketError();

    const provider = String(params.provider).trim().toLowerCase();
    if (!(PROVIDERS as readonly string[]).includes(provider)) {
      rejectInvalidMarketRequest(
        "provider",
        `provider must be one of ${PROVIDER_NAMES}`
      );
    }
    const query = (new URL(request.url).searchParams.get("query") ?? "").trim();
    if (!query) rejectInvalidMarketRequest("query", "must not be empty");
    // The backend counts characters, not UTF-16 code units.
    if ([...query].length > MAX_SEARCH_QUERY_CHARS) {
      rejectInvalidMarketRequest(
        "query",
        `must be at most ${MAX_SEARCH_QUERY_CHARS} characters`
      );
    }

    const base = {
      provider: provider as SearchAssetsV2Response["provider"],
      query,
    };
    if (scenario === "v2-search-provider-error") {
      return {
        ...base,
        outcome: "providerError",
        results: [],
        error: failure("providerError"),
      };
    }
    if (scenario === "v2-search-malformed") {
      return {
        ...base,
        outcome: "malformed",
        results: [],
        error: failure("malformed"),
      };
    }

    const needle = query.toLowerCase();
    const results: FoundAssetV2[] = fixtureAssets
      .filter(
        (asset) =>
          asset.provider === provider &&
          (asset.symbol.toLowerCase().includes(needle) ||
            asset.name.toLowerCase().includes(needle))
      )
      .map((asset) => ({
        provider: asset.provider,
        symbol: asset.symbol,
        name: asset.name,
        // Yahoo hits carry no currency; Kraken hits are USD with no venue.
        currency: provider === "kraken" ? asset.currency : null,
        aclass: asset.aclass,
        venue: asset.venue,
        priceAvailability: provider === "kraken" ? "available" : "unknown",
      }));
    return {
      ...base,
      outcome: results.length > 0 ? "usable" : "empty",
      results,
      error: null,
    };
  }),

  getGetFxRateV2MockHandler(({ request }) => {
    requireBearer(request);
    const scenario = scenarioOf(request);
    if (scenario === "v2-market-error") rejectMarketError();

    const currency = (field: "base" | "quote"): string => {
      const value = (new URL(request.url).searchParams.get(field) ?? "").trim();
      if (!value) rejectInvalidMarketRequest(field, "must not be empty");
      const code = value.toUpperCase();
      if (!(fixtureFiat as readonly string[]).includes(code)) {
        rejectInvalidMarketRequest(field, "must be a supported fiat currency");
      }
      return code;
    };
    return fxResponse(currency("base"), currency("quote"), scenario);
  }),

  getGetPricesV2MockHandler(({ request }) => {
    requireBearer(request);
    const scenario = scenarioOf(request);
    if (scenario === "v2-market-error") rejectMarketError();

    // Duplicate references collapse onto their first occurrence, as in lookup.
    const refs = parseAssetQuery(request);
    const firstKnown = refs.find((ref) => findAsset(ref));
    return {
      prices: refs.map((ref) => {
        if (!findAsset(ref)) return unavailablePrice(ref);
        if (scenario !== "v2-prices-partial") return providerPrice(ref);
        // Partial outage: the first known asset is last-known, the rest
        // unavailable.
        return ref === firstKnown ? lastKnownPrice(ref) : unavailablePrice(ref);
      }),
    };
  }),

  getSyncPortfoliosV2MockHandler(async ({ request }) => {
    requireBearer(request);
    const scenario = scenarioOf(request);
    if (scenario === "v2-sync-invalid") {
      reject(400, "validation_error", "The Portfolio aggregate is invalid.", [
        { field: "portfolios[0].name", message: "must not be empty" },
      ]);
    }
    if (scenario === "v2-sync-forbidden") {
      reject(
        403,
        "ownership_error",
        "The Portfolio does not belong to the authenticated user.",
        [
          {
            field: "portfolios[0].id",
            message: "the resource does not belong to the authenticated user",
          },
        ]
      );
    }
    if (scenario === "v2-sync-conflict") {
      reject(
        409,
        "serialization_conflict",
        "The Portfolio changed while it was being synchronized; retry the request."
      );
    }
    if (scenario === "v2-provider-unavailable") rejectProviderUnavailable();

    const body = (await request.json()) as SyncPortfoliosV2Request;
    const invalid = structuralErrors(body);
    const issues =
      invalid.length > 0 ? invalid : unresolvedAssetErrors(body.portfolios);
    if (issues.length > 0) {
      reject(
        400,
        "validation_error",
        "The Portfolio aggregate is invalid.",
        issues
      );
    }
    if (scenario === "v2-sync-deleted") {
      return {
        updatedPortfolios: [],
        deletedPortfolios: unique([
          ...body.portfolios.map((p) => p.id),
          ...body.deletedPortfolios,
          ...storedPortfolios.map((p) => p.id),
        ]),
      };
    }
    return planSync(body);
  }),

  getImportPortfolioV2MockHandler(async ({ request }) => {
    requireBearer(request);
    if (scenarioOf(request) === "v2-provider-unavailable") {
      rejectProviderUnavailable();
    }
    const { importId } = (await request.json()) as { importId: string };
    if (importId !== IMPORT_ID) {
      reject(
        404,
        "not_found",
        "The imported Portfolio does not exist or has expired."
      );
    }
    return importedPortfolio;
  }),

  getClonePortfolioV2MockHandler(({ request, params }) => {
    requireBearer(request);
    if (scenarioOf(request) === "v2-provider-unavailable") {
      rejectProviderUnavailable();
    }
    const source = [...storedPortfolios, importedPortfolio].find(
      (p) => p.id === params.id
    );
    if (!source) {
      reject(404, "not_found", "The Portfolio to clone does not exist.");
    }
    return {
      ...source!,
      id: CLONE_ID,
      lastUpdatedAt: CLONE_LAST_UPDATED_AT,
    };
  }),
];
