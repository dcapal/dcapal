import { expect, test } from "../support/fixtures";
import type { Page } from "@playwright/test";
import {
  makeAsset,
  makePortfolio,
  seedPersistedState,
  seedStoredPortfolioStore,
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

/** Viewports the sell journey runs at: the card layout differs across them. */
const SELL_VIEWPORTS = {
  mobile: { width: 390, height: 844 },
  desktop: { width: 1280, height: 800 },
};

/** The card of the asset with the given name on the End step. */
const assetCard = (page: Page, name: string) =>
  page.locator("div.ring-1", { has: page.getByTitle(name, { exact: true }) });

for (const [label, viewport] of Object.entries(SELL_VIEWPORTS)) {
  test(`an investor sells an over-allocated asset when tax-efficient mode is off (${label})`, async ({
    page,
  }) => {
    /*
     * GIVEN a whole-unit portfolio with a fixed fee of 2 per trade where AAA is over its 50% target and BBB is under it
     * AND the investor turns the "Tax Efficient" (buy-only) option off with no new budget
     * WHEN they run the allocation and press Update Portfolio
     * THEN the End step proposes selling AAA and buying BBB with no partial notice
     * AND the sell card shows its fees and fee impact as "Not estimated" instead of a zero
     * AND the buy card shows the 2 fee and its 1% impact
     * AND the portfolio stores the proposed quantities, including the sell
     */
    await page.setViewportSize(viewport);
    const portfolio = makePortfolio({
      id: "buy-and-sell",
      name: "Buy and sell",
      fees: {
        maxFeeImpact: null,
        feeStructure: { type: 20, feeAmount: 2 },
      },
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

    // Fees and fee impact of the sale are unknown, not zero
    const sellCard = assetCard(page, "Over allocated fund");
    await expect(sellCard.getByText("Not estimated")).toHaveCount(2);
    await expect(sellCard.getByText(/^0\.00 usd$/i)).toHaveCount(0);
    await expect(sellCard.getByText(/^0\.0 %$/)).toHaveCount(0);
    // The purchase pays the fixed fee
    const buyCard = assetCard(page, "Under allocated fund");
    await expect(buyCard.getByText("Not estimated")).toHaveCount(0);
    await expect(buyCard).toContainText("2.00");
    await expect(buyCard).toContainText("1.0 %");

    await page.getByRole("button", { name: "Update Portfolio" }).click();

    await expect(
      page.getByText("Portfolio updated: 2 assets updated")
    ).toBeVisible();
    await expect
      .poll(() => persistedQuantities(page, portfolio.id))
      .toEqual({ AAA: 4, BBB: 4 });
  });
}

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

test("an investor's Update saves the cash position the card shows", async ({
  page,
}) => {
  /*
   * GIVEN a portfolio holding 100 USD of cash and no AAA, with 50/50 targets and 30 USD per AAA unit
   * AND the investor turns "Tax Efficient" off, with no new budget
   * WHEN they run the allocation and press Update Portfolio
   * THEN the End step proposes buying 1 AAA and shows the cash card at 70 USD (50 held plus 20 left over)
   * AND the portfolio stores 1 AAA and 70 USD of cash, the same amount the card shows
   */
  const portfolio = makePortfolio({
    id: "cash-write-back",
    name: "Cash write back",
    assets: {
      usd: makeAsset({
        idx: 0,
        symbol: "usd",
        name: "US Dollar",
        aclass: 30,
        price: 1,
        qty: 100,
        amount: 100,
        weight: 100,
        targetWeight: 50,
        averageBuyPrice: 1,
      }),
      AAA: makeAsset({
        idx: 1,
        symbol: "AAA",
        name: "Under allocated fund",
        price: 30,
        qty: 0,
        amount: 0,
        weight: 0,
        targetWeight: 50,
        averageBuyPrice: 30,
      }),
    },
  });
  await openInvestStep(page, portfolio);

  await page.getByText("Tax Efficient").first().click();
  await expect(page.getByRole("checkbox").first()).not.toBeChecked();
  await page.getByRole("button", { name: "Run Allocation" }).click();

  await expect(page.getByText(/Your allocation is ready/)).toBeVisible();
  await expect(page.getByText("Buy 1 AAA")).toBeVisible();
  await expect(page.getByText("US Dollar")).toBeVisible();
  await expect(page.getByText("70", { exact: false }).first()).toBeVisible();

  await page.getByRole("button", { name: "Update Portfolio" }).click();

  await expect
    .poll(() => persistedQuantities(page, portfolio.id))
    .toEqual({ usd: 70, AAA: 1 });
});

test("an investor with a drifted portfolio and no budget is told no trade is possible", async ({
  page,
}) => {
  /*
   * GIVEN a buy-only portfolio of two fractional assets held 75/25 against 50/50 targets
   * WHEN the investor runs the allocation with a budget of 0
   * THEN the End step says no trade is possible with this budget and these settings
   * AND it does not claim the portfolio is already aligned with its targets
   */
  const portfolio = makePortfolio({
    id: "drifted-no-budget",
    name: "Drifted no budget",
    assets: {
      AAA: makeAsset({
        idx: 0,
        symbol: "AAA",
        name: "Over allocated coin",
        aclass: 20,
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
        name: "Under allocated coin",
        aclass: 20,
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

  await page.getByRole("button", { name: "Run Allocation" }).click();

  await expect(page.getByText(/Your allocation is ready/)).toBeVisible();
  await expect(
    page.getByText("No trade is possible with this budget and these settings.")
  ).toBeVisible();
  await expect(page.getByText(/already aligned/)).toHaveCount(0);
});

test("an investor with a portfolio on target is told it is already aligned", async ({
  page,
}) => {
  /*
   * GIVEN a portfolio held exactly on its 50/50 targets
   * WHEN the investor runs the allocation with a budget of 0
   * THEN the End step says the portfolio is already aligned with its targets
   */
  const portfolio = makePortfolio({
    id: "on-target",
    name: "On target",
    assets: {
      AAA: makeAsset({
        idx: 0,
        symbol: "AAA",
        name: "First coin",
        aclass: 20,
        price: 100,
        qty: 4,
        amount: 400,
        weight: 50,
        targetWeight: 50,
        averageBuyPrice: 100,
      }),
      BBB: makeAsset({
        idx: 1,
        symbol: "BBB",
        name: "Second coin",
        aclass: 20,
        price: 100,
        qty: 4,
        amount: 400,
        weight: 50,
        targetWeight: 50,
        averageBuyPrice: 100,
      }),
    },
  });
  await openInvestStep(page, portfolio);

  await page.getByRole("button", { name: "Run Allocation" }).click();

  await expect(page.getByText(/Your allocation is ready/)).toBeVisible();
  await expect(page.getByText(/already aligned/)).toBeVisible();
});

test("an investor whose input is rejected sees which asset and why", async ({
  page,
}) => {
  /*
   * GIVEN a portfolio where AAA has a target weight too small to be applied
   * WHEN the investor runs the allocation
   * THEN the error screen lists AAA with the reason its target weight is too small
   */
  const portfolio = makePortfolio({
    id: "rejected-input",
    name: "Rejected input",
    assets: {
      AAA: makeAsset({
        idx: 0,
        symbol: "AAA",
        name: "Tiny target coin",
        aclass: 20,
        price: 100,
        qty: 1,
        amount: 100,
        weight: 50,
        targetWeight: 0.00001,
        averageBuyPrice: 100,
      }),
      BBB: makeAsset({
        idx: 1,
        symbol: "BBB",
        name: "Other coin",
        aclass: 20,
        price: 100,
        qty: 1,
        amount: 100,
        weight: 50,
        targetWeight: 99.99999,
        averageBuyPrice: 100,
      }),
    },
  });
  await openInvestStep(page, portfolio);

  await page.getByRole("button", { name: "Run Allocation" }).click();

  await expect(page.getByText(/Something bad happened/)).toBeVisible();
  await expect(
    page.getByRole("listitem").filter({ hasText: "AAA" })
  ).toContainText("target weight of this asset is too small");
});

test("an investor allocates assets saved without a provider and with thirds as targets", async ({
  page,
}) => {
  /*
   * GIVEN a portfolio already saved by the app (previous store version) with assets that have no provider and targets of 33.3333 three times (summing to 99.9999)
   * WHEN the investor runs an allocation with a budget
   * THEN the End step shows an allocation instead of the error screen
   */
  const asset = (idx: number, symbol: string, targetWeight: number) => ({
    ...makeAsset({
      idx,
      symbol,
      name: `${symbol} coin`,
      aclass: 20,
      price: 10,
      qty: 1,
      amount: 10,
      weight: 33.33,
      targetWeight,
      averageBuyPrice: 10,
    }),
    provider: "",
  });
  const portfolio = makePortfolio({
    id: "no-provider",
    name: "No provider",
    assets: {
      AAA: asset(0, "AAA", 33.3333),
      BBB: asset(1, "BBB", 33.3333),
      CCC: asset(2, "CCC", 33.3333),
    },
  });
  await seedStoredPortfolioStore(page, portfolio, 5);
  await openInvestStep(page, portfolio);

  await page.getByRole("spinbutton").fill("100");
  await page.getByRole("spinbutton").blur();
  await page.getByRole("button", { name: "Run Allocation" }).click();

  await expect(page.getByText(/Your allocation is ready/)).toBeVisible();
  await expect(page.getByText(/Something bad happened/)).toHaveCount(0);
});

test("an investor with a portfolio on target is told so before investing", async ({
  page,
}) => {
  /*
   * GIVEN a portfolio held exactly on its 50/50 targets
   * WHEN the investor reaches the Invest step
   * THEN it says they have already reached their target allocation
   */
  await openInvestStep(
    page,
    makePortfolio({
      id: "on-target-invest",
      name: "On target",
      assets: {
        AAA: makeAsset({
          idx: 0,
          symbol: "AAA",
          name: "First coin",
          aclass: 20,
          price: 100,
          qty: 4,
          amount: 400,
          weight: 50,
          targetWeight: 50,
        }),
        BBB: makeAsset({
          idx: 1,
          symbol: "BBB",
          name: "Second coin",
          aclass: 20,
          price: 100,
          qty: 4,
          amount: 400,
          weight: 50,
          targetWeight: 50,
        }),
      },
    })
  );

  await expect(
    page.getByText("You have already reached your target allocation.")
  ).toBeVisible();
});

test("an investor holding an asset with a 0% target is told money alone cannot reach the targets", async ({
  page,
}) => {
  /*
   * GIVEN a portfolio holding OLD, whose target is 0%, next to NEW
   * WHEN the investor reaches the Invest step with "Tax Efficient" on
   * THEN it says adding money alone cannot reach the targets and to turn off "tax efficient"
   * AND not that the targets are already reached
   * AND after turning "Tax Efficient" off it says the allocation will sell OLD
   */
  await openInvestStep(
    page,
    makePortfolio({
      id: "zero-target",
      name: "Zero target",
      assets: {
        OLD: makeAsset({
          idx: 0,
          symbol: "OLD",
          name: "Old coin",
          aclass: 20,
          price: 100,
          qty: 4,
          amount: 400,
          weight: 100,
          targetWeight: 0,
        }),
        NEW: makeAsset({
          idx: 1,
          symbol: "NEW",
          name: "New coin",
          aclass: 20,
          price: 100,
          qty: 0,
          amount: 0,
          weight: 0,
          targetWeight: 100,
        }),
      },
    })
  );

  await expect(
    page.getByText("Adding money alone cannot reach your targets", {
      exact: false,
    })
  ).toBeVisible();
  await expect(page.getByText(/already reached your target/)).toHaveCount(0);

  await page.getByRole("checkbox").first().click();
  await expect(
    page.getByText("the allocation will sell it", { exact: false })
  ).toBeVisible();
});

test("an investor whose only 0% target is the cash position gets the usual suggestion", async ({
  page,
}) => {
  /*
   * GIVEN a portfolio holding leftover cash with a 0% target next to an asset targeting 100%
   * WHEN the investor reaches the Invest step
   * THEN the 0% target message is not shown
   */
  await openInvestStep(
    page,
    makePortfolio({
      id: "zero-target-cash",
      name: "Zero target cash",
      assets: {
        usd: makeAsset({
          idx: 0,
          symbol: "usd",
          name: "US Dollar",
          aclass: 30,
          price: 1,
          qty: 20,
          amount: 20,
          weight: 20,
          targetWeight: 0,
        }),
        AAA: makeAsset({
          idx: 1,
          symbol: "AAA",
          name: "Coin",
          aclass: 20,
          price: 100,
          qty: 1,
          amount: 100,
          weight: 80,
          targetWeight: 100,
        }),
      },
    })
  );

  await expect(page.getByText("Computing the amount")).toHaveCount(0);
  await expect(
    page.getByText("Adding money alone cannot reach your targets", {
      exact: false,
    })
  ).toHaveCount(0);
});
