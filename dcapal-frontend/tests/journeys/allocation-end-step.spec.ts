import { expect, test } from "../support/fixtures";
import type { Page } from "@playwright/test";
import {
  makeAsset,
  makePortfolio,
  seedPersistedState,
  type PortfolioFixture,
} from "../support/state";

const INVEST_STEP = 40;

/*
 * These journeys run the real wasm optimizer in a Web Worker. Under the e2e
 * MSW service worker, Firefox never completes the worker's synchronous
 * importScripts() chunk loading (a blob worker calling importScripts hangs while
 * the service worker controls the page, and works with serviceWorkers
 * blocked), so the worker never sends its init message. The app itself is not
 * affected: production has no service worker and the production-mock journey
 * covers the solver on a production build.
 */
test.skip(
  ({ browserName }) => browserName === "firefox",
  "MSW service worker blocks worker importScripts in Firefox"
);

/** Opens the Invest step of a seeded portfolio. */
const openInvestStep = async (page: Page, portfolio: PortfolioFixture) => {
  await seedPersistedState(page, {
    portfolios: { [portfolio.id]: portfolio },
    selected: portfolio.id,
    step: INVEST_STEP,
  });
  await page.goto("/allocate");
  await expect(
    page.getByText("How much you would like to allocate?")
  ).toBeVisible();
};

/** Reads the persisted quantity of each asset, keyed by symbol. */
const persistedQuantities = (page: Page, portfolioId: string) =>
  page.evaluate((id) => {
    const stored = JSON.parse(
      window.localStorage.getItem("zustand:portfolioStore") || "{}"
    );
    const { pfolios } = stored.state;
    return Object.fromEntries(
      Object.values<{ symbol: string; qty: number }>(pfolios[id].assets).map(
        (asset) => [asset.symbol, asset.qty]
      )
    );
  }, portfolioId);

test("an investor sells an over-allocated asset when tax-efficient mode is off", async ({
  page,
}) => {
  /*
   * GIVEN a whole-unit portfolio where AAA is over its 50% target and BBB is under it
   * AND the investor turns the "Tax Efficient" (buy-only) option off with no new budget
   * WHEN they run the allocation and press Update Portfolio
   * THEN the End step proposes selling AAA and buying BBB with no partial notice
   * AND the portfolio stores the proposed quantities, including the sell
   */
  const portfolio = makePortfolio({
    id: "buy-and-sell",
    name: "Buy and sell",
    assets: {
      AAA: makeAsset({
        idx: 0,
        symbol: "AAA",
        name: "Over allocated fund",
        price: 100,
        qty: 6,
        amount: 600,
        weight: 75,
        targetWeight: 50,
        averageBuyPrice: 100,
      }),
      BBB: makeAsset({
        idx: 1,
        symbol: "BBB",
        name: "Under allocated fund",
        price: 100,
        qty: 2,
        amount: 200,
        weight: 25,
        targetWeight: 50,
        averageBuyPrice: 100,
      }),
    },
  });
  await openInvestStep(page, portfolio);

  await page.getByText("Tax Efficient").first().click();
  await expect(page.getByRole("checkbox").first()).not.toBeChecked();
  await page.getByRole("button", { name: "Run Allocation" }).click();

  await expect(page.getByText(/Your allocation is ready/)).toBeVisible();
  await expect(page.getByText("Sell 2 AAA")).toBeVisible();
  await expect(page.getByText("Buy 2 BBB")).toBeVisible();
  await expect(
    page.getByText("Some assets could not be allocated", { exact: false })
  ).toHaveCount(0);

  await page.getByRole("button", { name: "Update Portfolio" }).click();

  await expect(
    page.getByText("Portfolio updated: 2 assets updated")
  ).toBeVisible();
  await expect
    .poll(() => persistedQuantities(page, portfolio.id))
    .toEqual({ AAA: 4, BBB: 4 });
});

test("an investor sees a partial result with the blocked asset's reason", async ({
  page,
}) => {
  /*
   * GIVEN a whole-unit portfolio where BBB is under target but one unit costs more than the budget
   * WHEN the investor runs a buy-only allocation with a small budget
   * THEN the End step shows the partial notice and keeps BBB visible as "Cannot be allocated"
   * AND BBB lists why: one unit costs more than the budget available
   * AND Update Portfolio leaves the blocked asset's quantity untouched
   */
  const portfolio = makePortfolio({
    id: "partial",
    name: "Partial",
    assets: {
      AAA: makeAsset({
        idx: 0,
        symbol: "AAA",
        name: "Cheap fund",
        price: 10,
        qty: 10,
        amount: 100,
        weight: 100,
        targetWeight: 50,
        averageBuyPrice: 10,
      }),
      BBB: makeAsset({
        idx: 1,
        symbol: "BBB",
        name: "Expensive fund",
        price: 500,
        qty: 0,
        amount: 0,
        weight: 0,
        targetWeight: 50,
        averageBuyPrice: 500,
      }),
    },
  });
  await openInvestStep(page, portfolio);

  await page.getByRole("spinbutton").fill("100");
  await page.getByRole("spinbutton").blur();
  await page.getByRole("button", { name: "Run Allocation" }).click();

  await expect(page.getByText(/Your allocation is ready/)).toBeVisible();
  await expect(
    page.getByText(
      "Some assets could not be allocated. Review the highlighted reasons below."
    )
  ).toBeVisible();
  await expect(page.getByText("Expensive fund")).toBeVisible();
  await expect(page.getByText("Cannot be allocated")).toBeVisible();
  await expect(
    page
      .getByRole("list", { name: "Reasons" })
      .getByText(
        "One unit costs more than the budget available for this asset."
      )
  ).toBeVisible();

  await page.getByRole("button", { name: "Update Portfolio" }).click();
  await expect(page.getByText("No assets to update")).toBeVisible();
  expect((await persistedQuantities(page, portfolio.id)).BBB).toBe(0);
});

test("an investor allocates a portfolio holding a sub-cent priced asset", async ({
  page,
}) => {
  /*
   * GIVEN a portfolio holding a normal asset and an asset priced 0.0000813
   * WHEN the investor runs an allocation with a budget
   * THEN the End step shows a valid result with no error state
   * AND the small-priced asset is part of the result
   * AND its stored price is still 0.0000813, not rounded to 4 decimals
   */
  const portfolio = makePortfolio({
    id: "small-price",
    name: "Small price",
    assets: {
      AAA: makeAsset({
        idx: 0,
        symbol: "AAA",
        name: "Normal fund",
        price: 100,
        qty: 5,
        amount: 500,
        weight: 100,
        targetWeight: 50,
        averageBuyPrice: 100,
      }),
      TINY: makeAsset({
        idx: 1,
        symbol: "TINY",
        name: "Tiny priced token",
        price: 0.0000813,
        qty: 0,
        amount: 0,
        weight: 0,
        targetWeight: 50,
        averageBuyPrice: 0.0000813,
      }),
    },
  });
  await openInvestStep(page, portfolio);

  await page.getByRole("spinbutton").fill("100");
  await page.getByRole("spinbutton").blur();
  await page.getByRole("button", { name: "Run Allocation" }).click();

  await expect(page.getByText(/Your allocation is ready/)).toBeVisible();
  await expect(page.getByText("Tiny priced token")).toBeVisible();
  await expect(
    page.getByText("Some assets could not be allocated", { exact: false })
  ).toHaveCount(0);
  await expect(page.getByText(/TINY/).first()).toBeVisible();

  const storedPrice = await page.evaluate((id) => {
    const stored = JSON.parse(
      window.localStorage.getItem("zustand:portfolioStore") || "{}"
    );
    return stored.state.pfolios[id].assets.TINY.price;
  }, portfolio.id);
  expect(storedPrice).toBe(0.0000813);
});
