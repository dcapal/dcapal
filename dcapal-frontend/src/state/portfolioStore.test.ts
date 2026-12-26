import { beforeEach, describe, expect, it, vi } from "vitest";

const { syncPortfoliosAPI } = vi.hoisted(() => ({
  syncPortfoliosAPI: vi.fn(),
}));

vi.mock("@/api/portfolioSync", () => ({
  syncPortfoliosAPI,
}));

vi.mock("@app/config", () => ({
  REFRESH_PRICE_INTERVAL_SEC: 60,
}));

import {
  ACLASS,
  currentPortfolio,
  resetPortfolioStoreForTests,
  setPortfolioStoreStorageForTests,
  usePortfolioStore,
} from "./portfolioStore";

type MockStorage = {
  getItem: (name: string) => string | null;
  setItem: (name: string, value: string) => void;
  removeItem: (name: string) => void;
};

const createStorageMock = (): MockStorage => {
  const values = new Map<string, string>();
  return {
    getItem: (name) => values.get(name) ?? null,
    setItem: (name, value) => values.set(name, value),
    removeItem: (name) => values.delete(name),
  };
};

const createPortfolio = (id: string, name: string) => {
  return {
    id,
    name,
    assets: {},
    quoteCcy: "usd",
    nextIdx: 0,
    totalAmount: 0,
    budget: 0,
    fees: null,
    lastPriceRefresh: 1,
    lastUpdatedAt: 1,
  };
};

describe("portfolioStore", () => {
  const storage = createStorageMock();

  beforeEach(() => {
    vi.clearAllMocks();
    setPortfolioStoreStorageForTests(storage);
    resetPortfolioStoreForTests();
  });

  it("returns selected current portfolio with selector helper", () => {
    const pfolio = createPortfolio("pfolio-1", "Main");
    usePortfolioStore.getState().addPortfolio({ pfolio });
    usePortfolioStore.getState().selectPortfolio({ id: "pfolio-1" });

    const selected = currentPortfolio(usePortfolioStore.getState());
    expect(selected?.id).toBe("pfolio-1");
    expect(selected?.name).toBe("Main");
  });

  it("applies sync fulfilled-equivalent merge and deletions", async () => {
    usePortfolioStore.setState({
      selected: "local-1",
      pfolios: {
        "local-1": createPortfolio("local-1", "Local"),
        "deleted-local": createPortfolio("deleted-local", "To delete"),
      },
      deletedPortfolios: ["deleted-local"],
    });

    syncPortfoliosAPI.mockResolvedValue({
      updatedPortfolios: [
        {
          id: "remote-1",
          name: "Remote",
          quoteCcy: "usd",
          fees: {
            feeStructure: {
              type: "zeroFee",
            },
          },
          assets: [
            {
              symbol: "VWCE",
              name: "VWCE",
              aclass: "EQUITY",
              baseCcy: "usd",
              provider: "YF",
              qty: 1,
              targetWeight: 100,
              price: 100,
              fees: null,
            },
          ],
          nextIdx: 1,
          totalAmount: 100,
          budget: 0,
          lastUpdatedAt: "2026-02-14T10:00:00.000Z",
        },
      ],
      deletedPortfolios: ["deleted-local"],
    });

    await usePortfolioStore.getState().syncPortfoliosNow();

    expect(syncPortfoliosAPI).toHaveBeenCalledTimes(1);
    const state = usePortfolioStore.getState();

    expect(state.pfolios["deleted-local"]).toBeUndefined();
    expect(state.pfolios["remote-1"]).toBeDefined();
    expect(state.pfolios["remote-1"].assets.VWCE.aclass).toBe(ACLASS.EQUITY);
    expect(state.pfolios["remote-1"].assets.VWCE.weight).toBe(100);
    expect(state.pfolios["remote-1"].assets.VWCE.amount).toBe(0);
  });

  /**
   * GIVEN a portfolio with an asset
   * WHEN a price below 4 decimals and a weight with extra decimals are set
   * THEN the price keeps up to 10 decimals and the weight is capped at 4
   * decimals of a percent.
   */
  it("keeps small prices and caps target weight decimals", () => {
    const pfolio = createPortfolio("pfolio-2", "Small");
    usePortfolioStore.getState().addPortfolio({ pfolio });
    usePortfolioStore.getState().selectPortfolio({ id: "pfolio-2" });
    const store = usePortfolioStore.getState();
    store.addAsset({
      symbol: "TINY",
      name: "Tiny",
      aclass: ACLASS.CRYPTO,
      baseCcy: "usd",
      price: 0.0000813,
      provider: "YF",
    });
    expect(
      currentPortfolio(usePortfolioStore.getState())?.assets.TINY.price
    ).toBe(0.0000813);

    store.setPrice({ symbol: "TINY", price: 1e-7 });
    store.setTargetWeight({ symbol: "TINY", weight: 12.345678 });
    const asset = currentPortfolio(usePortfolioStore.getState())?.assets.TINY;
    expect(asset?.price).toBe(1e-7);
    expect(asset?.targetWeight).toBe(12.3457);
  });

  it("keeps state unchanged when sync response is null", async () => {
    const initial = {
      selected: "local-1",
      pfolios: {
        "local-1": createPortfolio("local-1", "Local"),
      },
      deletedPortfolios: [],
    };

    usePortfolioStore.setState(initial);
    syncPortfoliosAPI.mockResolvedValue(null);

    await usePortfolioStore.getState().syncPortfoliosNow();

    expect(usePortfolioStore.getState().pfolios).toStrictEqual(initial.pfolios);
    expect(usePortfolioStore.getState().selected).toBe(initial.selected);
  });

  /**
   * GIVEN assets that arrive without a usable provider (an added asset with an
   * empty one, a synced asset with none)
   * WHEN they enter the store
   * THEN they get the Yahoo Finance provider, so the optimizer receives a
   * valid asset id and the End step can match the result rows back to them
   */
  it("defaults a missing or empty provider to YF", async () => {
    usePortfolioStore
      .getState()
      .addPortfolio({ pfolio: createPortfolio("pfolio-3", "No provider") });
    usePortfolioStore.getState().selectPortfolio({ id: "pfolio-3" });
    usePortfolioStore.getState().addAsset({
      symbol: "EMPTY",
      name: "Empty provider",
      aclass: ACLASS.EQUITY,
      baseCcy: "usd",
      price: 10,
      provider: "",
    });
    expect(
      currentPortfolio(usePortfolioStore.getState())?.assets.EMPTY.provider
    ).toBe("YF");

    syncPortfoliosAPI.mockResolvedValue({
      updatedPortfolios: [
        {
          id: "remote-2",
          name: "Remote",
          quoteCcy: "usd",
          fees: { feeStructure: { type: "zeroFee" } },
          assets: [
            {
              symbol: "NOPROV",
              name: "No provider",
              aclass: "EQUITY",
              baseCcy: "usd",
              qty: 1,
              targetWeight: 100,
              price: 100,
              fees: null,
            },
          ],
          nextIdx: 1,
          totalAmount: 100,
          budget: 0,
          lastUpdatedAt: "2026-02-14T10:00:00.000Z",
        },
      ],
      deletedPortfolios: [],
    });
    await usePortfolioStore.getState().syncPortfoliosNow();

    expect(
      usePortfolioStore.getState().pfolios["remote-2"].assets.NOPROV.provider
    ).toBe("YF");
  });

  /**
   * GIVEN a portfolio already saved by the app at the previous store version,
   * whose asset has an empty provider
   * WHEN the store loads it
   * THEN the asset gets the Yahoo Finance provider
   */
  it("applies the default provider to portfolios saved at the previous version", async () => {
    storage.setItem(
      "zustand:portfolioStore",
      JSON.stringify({
        state: {
          selected: "saved-1",
          pfolios: {
            "saved-1": {
              ...createPortfolio("saved-1", "Saved"),
              assets: {
                OLD: {
                  idx: 0,
                  symbol: "OLD",
                  name: "Old",
                  aclass: ACLASS.EQUITY,
                  baseCcy: "usd",
                  provider: "",
                  qty: 1,
                  targetWeight: 100,
                  price: 10,
                  amount: 10,
                  weight: 100,
                  averageBuyPrice: null,
                  fees: null,
                },
              },
            },
          },
          deletedPortfolios: [],
        },
        version: 5,
      })
    );

    await usePortfolioStore.persist.rehydrate();

    expect(
      usePortfolioStore.getState().pfolios["saved-1"].assets.OLD.provider
    ).toBe("YF");
  });
});
