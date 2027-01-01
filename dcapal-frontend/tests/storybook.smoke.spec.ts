import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import type { Locator, Page } from "@playwright/test";
import { formatCurrency } from "../src/design-system/components/patterns/portfolio-format";
import {
  addMoneyProposal,
  addMoneyResult,
  priceTooHighPlan,
  rebalanceProposal,
  suggestedAmountStates,
} from "../src/design-system/fixtures/invest";
import { formatPoints } from "../src/design-system/components/patterns/invest-format";

/**
 * GIVEN a representative journey story at a mobile or desktop viewport,
 * WHEN Storybook renders it and the journey's key interaction is exercised,
 * THEN the story has no browser errors, accessibility violations, or broken
 * responsive asset presentation.
 */
const journeys = [
  "portfolio overview",
  "add asset",
  "edit and remove asset",
  "portfolio settings",
  "invest",
];

type StoryIndexEntry = {
  id: string;
  name: string;
  title: string;
  type: string;
};

function normalize(value: string) {
  return value.toLowerCase().replace(/[^a-z0-9]/g, "");
}

async function findJourneyStory(page: Page, journey: string) {
  const index = await loadStoryIndex(page);
  const expectedTitle = normalize(`compositions ${journey}`);
  const expectedName = normalize(journey);
  const entries = Object.values(index.entries ?? {}) as StoryIndexEntry[];
  const story =
    entries.find(
      (entry) =>
        entry.type === "story" && normalize(entry.title).includes(expectedTitle)
    ) ??
    entries.find(
      (entry) =>
        entry.type === "story" &&
        normalize(entry.title).includes("compositionsportfoliojourneys") &&
        normalize(entry.name).includes(expectedName)
    );

  expect(story, `Storybook journey story is missing: ${journey}`).toBeTruthy();
  if (!story) throw new Error(`Storybook journey story is missing: ${journey}`);
  return story.id;
}

async function loadStoryIndex(page: Page) {
  const response = await page.request.get("/index.json");
  expect(response.ok()).toBeTruthy();
  return response.json();
}

async function findStory(
  page: Page,
  title: string,
  name: string
): Promise<string> {
  const index = await loadStoryIndex(page);
  const story = (Object.values(index.entries ?? {}) as StoryIndexEntry[]).find(
    (entry) =>
      entry.type === "story" &&
      normalize(entry.title) === normalize(title) &&
      normalize(entry.name) === normalize(name)
  );

  expect(story, `Storybook story is missing: ${title} / ${name}`).toBeTruthy();
  if (!story) throw new Error(`Storybook story is missing: ${title} / ${name}`);
  return story.id;
}

async function findDocs(page: Page, title: string): Promise<string> {
  const index = await loadStoryIndex(page);
  const docs = (Object.values(index.entries ?? {}) as StoryIndexEntry[]).find(
    (entry) =>
      entry.type === "docs" && normalize(entry.title) === normalize(title)
  );

  expect(docs, `Storybook docs entry is missing: ${title}`).toBeTruthy();
  if (!docs) throw new Error(`Storybook docs entry is missing: ${title}`);
  return docs.id;
}

/**
 * Phones open the portfolio navigation from the top bar's menu button; on
 * desktop the navigation row is always shown.
 */
async function checkNavigationMenu(page: Page, isMobile: boolean) {
  const menuButton = page.getByRole("button", { name: "Open navigation menu" });
  if (isMobile) {
    await expect(menuButton).toBeVisible();
    await menuButton.click();
    await expect(
      page.getByRole("heading", { name: "Portfolio navigation" })
    ).toBeVisible();
    // Navigation holds destinations only, never the page's actions.
    await expect(
      page.locator(".ds-workspace-nav--mobile").getByRole("link", {
        name: "Add asset",
      })
    ).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(
      page.getByRole("heading", { name: "Portfolio navigation" })
    ).toBeHidden();
  } else {
    await expect(menuButton).toBeHidden();
    const navigation = page.getByRole("navigation", {
      name: "Portfolio navigation",
    });
    for (const label of [
      "Overview",
      "Invest",
      "Portfolio settings",
      "Strategic guidance",
    ]) {
      await expect(navigation.getByRole("link", { name: label })).toBeVisible();
    }
  }
}

/** The floating button that opens the phone's page-actions menu. */
function pageActionsButton(page: Page): Locator {
  return page.getByRole("button", { name: "Open page actions" });
}

/** The open page-actions menu. */
function pageActionsMenu(page: Page): Locator {
  return page.getByRole("dialog", { name: "Page actions" });
}

/** Opens the page-actions menu and chooses one of its actions. */
async function chooseFloatingAction(page: Page, name: string) {
  await pageActionsButton(page).click();
  await pageActionsMenu(page)
    .getByRole("button", { name, exact: true })
    .click();
}

async function expectDocsWithoutOpenDialogs(page: Page, storyId: string) {
  await page.goto(
    `/iframe.html?viewMode=docs&id=${encodeURIComponent(storyId)}`
  );
  await page.waitForLoadState("networkidle");
  const docsRoot = page.locator("#storybook-docs");
  await expect(docsRoot).toBeVisible();
  await expect(docsRoot).not.toBeEmpty();
  await expect(docsRoot.locator('[role="dialog"]:visible')).toHaveCount(0);
  await expect(docsRoot.getByRole("button", { name: "Cancel" })).toHaveCount(0);

  const storyFrames = docsRoot.locator("iframe");
  await expect.poll(() => storyFrames.count()).toBeGreaterThan(0);
  const frameHeights = await storyFrames.evaluateAll((frames) =>
    frames.map((frame) => {
      const attributeHeight = Number(frame.getAttribute("height"));
      const computedHeight = Number.parseFloat(
        window.getComputedStyle(frame).height
      );
      return Number.isFinite(attributeHeight) && attributeHeight > 0
        ? attributeHeight
        : computedHeight;
    })
  );
  expect(Math.max(...frameHeights)).toBeGreaterThanOrEqual(900);
}

test.describe("Storybook journey smoke", () => {
  for (const journey of journeys) {
    test(`renders ${journey} without console errors or accessibility violations`, async ({
      page,
    }, testInfo) => {
      const consoleErrors: string[] = [];
      page.on("console", (message) => {
        if (message.type() === "error") consoleErrors.push(message.text());
      });
      page.on("pageerror", (error) => consoleErrors.push(error.message));

      const storyId = await findJourneyStory(page, journey);
      await page.goto(
        `/iframe.html?id=${encodeURIComponent(storyId)}&viewMode=story`
      );
      await page.waitForLoadState("networkidle");

      const storyRoot = page.locator("#storybook-root");
      await expect(storyRoot).toBeVisible();
      await expect(storyRoot).not.toBeEmpty();
      expect(consoleErrors).toEqual([]);

      if (journey === "add asset") {
        const isMobile = testInfo.project.name === "storybook-mobile";
        await checkNavigationMenu(page, isMobile);

        // Phones reach Add asset through the floating page-actions menu.
        if (isMobile) {
          await chooseFloatingAction(page, "Add asset");
        } else {
          await page.getByRole("button", { name: "Add asset" }).click();
        }
        await expect(
          page.getByRole("heading", { name: "Add an asset" })
        ).toBeVisible();
        await expect(
          page.getByRole("textbox", {
            name: /Search by name or ticker/i,
          })
        ).toBeVisible();
        if (isMobile) {
          await expect(page.getByRole("dialog")).toBeVisible();
          await expect(page.locator(".ds-add-asset-drawer")).toBeVisible();
        } else {
          await expect(page.getByRole("dialog")).toBeVisible();
          await expect(
            page.locator(".ds-dialog-popup.ds-add-asset-dialog")
          ).toBeVisible();
        }

        await page
          .getByRole("textbox", {
            name: /Search by name or ticker/i,
          })
          .fill("VW");
        await expect(
          page.getByRole("region", {
            name: "Asset search results",
          })
        ).toBeVisible();
        await page.getByRole("button", { name: /VWCE/ }).click();
        await expect(
          page.getByRole("region", {
            name: "Asset details",
          })
        ).toBeVisible();
        await expect(
          page
            .getByRole("region", { name: "Asset details" })
            .getByRole("heading")
        ).toBeFocused();
        await expect(
          page.getByRole("textbox", { name: "Target weight" })
        ).toBeVisible();
        await page
          .getByRole("button", { name: "Choose another asset" })
          .click();
        await expect(
          page.getByRole("region", { name: "Asset search results" })
        ).toBeVisible();
        await page.getByRole("button", { name: /VWCE/ }).click();
        // Exact match: the mobile drawer's "Close add asset" button must not count.
        await page
          .getByRole("button", { name: "Add asset", exact: true })
          .click();
        await expect(page.getByRole("dialog")).toHaveCount(0);
        await expect(
          page.getByRole("heading", { name: "Core portfolio" })
        ).toBeVisible();

        const pageResults = await new AxeBuilder({ page }).analyze();
        expect(pageResults.violations).toEqual([]);
      }

      if (journey === "portfolio overview") {
        await expect(
          page.locator('button[aria-label="Edit VWCE"]:visible')
        ).toBeVisible();
        await expect(
          page.locator('button[aria-label="More actions for VWCE"]:visible')
        ).toBeVisible();

        await checkNavigationMenu(
          page,
          testInfo.project.name === "storybook-mobile"
        );

        const cards = page.locator(".ds-asset-collection__cards");
        const table = page.locator(".ds-asset-collection__table");
        if (testInfo.project.name === "storybook-mobile") {
          await expect(cards).toBeVisible();
          await expect(table).toHaveCount(0);
          // The overview presentation mirrors the overview table: mobile cards
          // omit quantity, price and cost basis, as the desktop columns do.
          await expect(cards.locator(".ds-asset-ticker-chip")).toHaveCount(5);
          await expect(
            cards.getByText("Average cost basis", { exact: true })
          ).toHaveCount(0);
          const visibleCards = cards.locator(".ds-asset-card:visible");
          await expect(visibleCards).toHaveCount(5);
          const firstCard = await visibleCards.nth(0).boundingBox();
          const secondCard = await visibleCards.nth(1).boundingBox();
          expect(firstCard).not.toBeNull();
          expect(secondCard).not.toBeNull();
          if (firstCard && secondCard) {
            expect(
              secondCard.y - (firstCard.y + firstCard.height)
            ).toBeGreaterThan(0);
          }
        } else {
          await expect(cards).toHaveCount(0);
          await expect(table).toBeVisible();
          // The overview table is a compact summary: it leads with value,
          // weight and drift and leaves quantity and cost basis to the
          // detailed asset views.
          for (const header of [
            "Current value",
            "Target weight",
            "Current weight",
            "Drift",
          ]) {
            await expect(
              table.getByRole("columnheader", { name: header })
            ).toBeVisible();
          }
          await expect(
            table.getByRole("columnheader", { name: /^Quantity/i })
          ).toHaveCount(0);
          await expect(
            table.getByRole("columnheader", { name: "Average cost basis" })
          ).toHaveCount(0);
          // The ticker chip sits inline beside the name.
          await expect(table.locator(".ds-asset-ticker-chip")).toHaveCount(5);
        }
      }

      if (journey === "edit and remove asset") {
        await page.getByRole("button", { name: "Edit VWCE" }).click();
        if (testInfo.project.name === "storybook-mobile") {
          await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(1);
          await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(0);
        } else {
          await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(1);
          await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(0);
        }
        await expect(
          page.getByRole("heading", { name: "Edit VWCE" })
        ).toBeVisible();
        await page.keyboard.press("Escape");
        await expect(
          page.getByRole("heading", { name: "Edit VWCE" })
        ).toBeHidden();
      }

      if (journey === "portfolio settings") {
        await expect(
          page.getByRole("heading", { name: "Portfolio settings" })
        ).toBeVisible();
        await expect(page.getByRole("dialog")).toHaveCount(0);
        await page.getByRole("radio", { name: "Strategic" }).click();
        await page.getByRole("button", { name: "Save changes" }).click();
        await expect(
          page.getByRole("heading", { name: "Set your asset class weights" })
        ).toBeVisible();
        await page.keyboard.press("Escape");
        await expect(page.getByRole("dialog")).toHaveCount(0);
        // Leaving the dialog keeps the saved Simple method.
        await expect(page.getByRole("radio", { name: "Simple" })).toBeChecked();
        await expect(page.getByRole("dialog")).toHaveCount(0);
      }

      if (journey === "invest") {
        await page.getByRole("button", { name: "Add money" }).click();
        await page.getByRole("button", { name: "Continue" }).click();
        await expect(
          page.getByRole("button", { name: "Update portfolio" })
        ).toBeVisible();
        await page.getByRole("button", { name: "Back to rules" }).click();
        await expect(
          page.getByRole("button", { name: "Continue" })
        ).toBeVisible();
      }

      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations).toEqual([]);
    });
  }
});

/**
 * GIVEN a segmented control story of each layout,
 * WHEN a keyboard user tabs into it,
 * THEN the focused option shows a solid focus ring.
 */
test("segmented controls show a keyboard focus ring", async ({ page }) => {
  for (const name of ["Segmented Controls", "Segmented Control Block"]) {
    const storyId = await findStory(page, "UI / Primitives", name);
    await page.goto(`/iframe.html?id=${storyId}&viewMode=story`);
    await expect(page.getByRole("radiogroup")).toBeVisible();
    await page.keyboard.press("Tab");

    const option = page.locator(
      ".ds-segmented-control__option:has(:focus-visible)"
    );
    await expect(option).toHaveCSS("outline-style", "solid");
    await expect(option).toHaveCSS("outline-width", "2px");
  }
});

/**
 * GIVEN the portfolio index with a falling, a losing and a flat Portfolio,
 * WHEN it renders,
 * THEN losses use the destructive colour, gains the success colour and flat
 * figures neither, and the page has no accessibility violations.
 */
test("portfolio index colours each figure by its sign", async ({ page }) => {
  const storyId = await findStory(
    page,
    "Patterns / Portfolio",
    "My Portfolios With Loss"
  );
  await page.goto(`/iframe.html?id=${storyId}&viewMode=story`);
  await page.waitForLoadState("networkidle");

  const loss = page.locator(".ds-portfolio-summary-card__negative");
  await expect(loss).toHaveText([
    "−€418.30 (−0.33%)",
    "−€2,104.60",
    "(−3.87%)",
  ]);
  await expect(page.getByText("€0.00 (0.00%)")).not.toHaveClass(
    /positive|negative/
  );

  const results = await new AxeBuilder({ page })
    .include("#storybook-root")
    .analyze();
  expect(results.violations).toEqual([]);
});

/**
 * GIVEN the populated portfolio index,
 * WHEN a user points at a card's figures, tabs to its link or opens its icon
 * picker,
 * THEN the link is named after the Portfolio alone, covers the figures, rings
 * the card on focus and leaves the icon picker clickable.
 */
test("portfolio card is one link that leaves its figures readable", async ({
  page,
}) => {
  const storyId = await findStory(
    page,
    "Patterns / Portfolio",
    "My Portfolios Populated"
  );
  await page.goto(`/iframe.html?id=${storyId}&viewMode=story`);

  const link = page.getByRole("link", { name: "Core portfolio", exact: true });
  await expect(link).toHaveText("Core portfolio");

  const currentValue = page.getByText("€124,680.75");
  await currentValue.scrollIntoViewIfNeeded();
  const currentValueBox = await currentValue.boundingBox();
  if (!currentValueBox) throw new Error("The current value is not rendered");
  const clickTargetText = await page.evaluate(
    ([x, y]) => document.elementFromPoint(x, y)?.textContent?.trim(),
    [
      currentValueBox.x + currentValueBox.width / 2,
      currentValueBox.y + currentValueBox.height / 2,
    ]
  );
  expect(clickTargetText).toBe("Core portfolio");

  // Reach the link from the keyboard so that the focus ring is drawn.
  await expect(async () => {
    await page.keyboard.press("Tab");
    await expect(link).toBeFocused({ timeout: 100 });
  }).toPass();
  expect(
    await link.evaluate(
      (element) => getComputedStyle(element, "::after").outlineStyle
    )
  ).toBe("solid");

  await page
    .getByRole("button", { name: "Customize icon for Core portfolio" })
    .click();
  await expect(
    page.getByRole("group", { name: "Portfolio icon choices" })
  ).toBeVisible();
});

/**
 * GIVEN the Portfolio settings with their Drift band select
 * WHEN the investor opens it and picks another band
 * THEN the popup lines up with the trigger, sits above the page and the trigger
 * shows the chosen band.
 */
test("drift band select keeps labels and popup geometry aligned", async ({
  page,
}) => {
  const storyId = await findStory(
    page,
    "Compositions / Portfolio settings",
    "Settings strategic"
  );
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
  await page.waitForLoadState("networkidle");

  const select = page.locator(".ds-select-trigger:visible").first();
  await expect(select).toContainText("±5 pp");
  await select.click();
  const popup = page.locator(".ds-select-popup:visible").last();
  await expect(popup).toBeVisible();
  const triggerBox = await select.boundingBox();
  const popupBox = await popup.boundingBox();
  expect(triggerBox).not.toBeNull();
  expect(popupBox).not.toBeNull();
  if (triggerBox && popupBox) {
    expect(Math.abs(popupBox.x - triggerBox.x)).toBeLessThanOrEqual(2);
    expect(Math.abs(popupBox.width - triggerBox.width)).toBeLessThanOrEqual(2);
  }
  const popupZIndex = await popup.evaluate((element) =>
    Number.parseInt(window.getComputedStyle(element).zIndex, 10)
  );
  expect(popupZIndex).toBeGreaterThan(0);
  const tightOption = page
    .locator(".ds-select-item:visible")
    .filter({ hasText: "±2 pp" });
  await expect(tightOption).toBeVisible();
  await tightOption.click();
  await expect(select).toContainText("±2 pp");
  await page.keyboard.press("Escape");
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations).toEqual([]);
});

/**
 * GIVEN the populated Strategic overview has sample history
 * WHEN the investor selects each history range
 * THEN the starting observation changes and the latest value stays the same.
 */
test("portfolio value history changes the displayed period", async ({
  page,
}, testInfo) => {
  const storyId = await findStory(
    page,
    "Compositions / Portfolio overview",
    testInfo.project.name === "storybook-mobile"
      ? "Portfolio overview strategic mobile"
      : "Portfolio overview strategic"
  );
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`, {
    waitUntil: "domcontentloaded",
  });

  const history = page.getByRole("region", {
    name: "Portfolio value over time",
  });
  const ranges = history.getByRole("radiogroup", {
    name: "Portfolio value history range",
  });
  await expect(ranges.getByRole("radio", { name: "6M" })).toBeChecked();
  await expect(
    history.getByText("Sample history for this demo portfolio.")
  ).toBeVisible();

  for (const [label, firstObservation] of [
    ["1M", "Jul 5, 2026"],
    ["3M", "May 3, 2026"],
    ["6M", "Feb 8, 2026"],
    ["12M", "Aug 2, 2025"],
  ]) {
    await ranges
      .locator("label")
      .filter({ hasText: new RegExp(`^${label}$`) })
      .click();
    await expect(ranges.getByRole("radio", { name: label })).toBeChecked();
    await expect(history.getByRole("status")).toHaveText(
      `${firstObservation} to Aug 2, 2026 · Latest value €124,680.75`
    );
  }
});

/**
 * GIVEN a history with a corrected observation and fewer than two dates in
 * the default range, WHEN the investor selects a longer range, THEN the
 * chart uses the corrected latest value and distinguishes ticks for large,
 * closely spaced values.
 */
test("sparse value history recovers with a longer range", async ({ page }) => {
  await openStory(page, "Patterns / Portfolio value history", "Sparse history");
  const history = page.getByRole("region", {
    name: "Portfolio value over time",
  });
  const status = history.getByRole("status");
  await expect(status).toHaveText(
    "Latest value €11,000,001,000.00 on Aug 2, 2026. Choose a longer range to see earlier values."
  );
  await expect(history.getByRole("application")).toHaveCount(0);
  const ranges = history.getByRole("radiogroup", {
    name: "Portfolio value history range",
  });
  await ranges.locator("label").filter({ hasText: /^12M$/ }).click();
  const chart = history.getByRole("application", {
    name: "Portfolio value over 12 months",
  });
  await expect(chart).toBeVisible();
  const verticalTicks = chart
    .locator(".recharts-cartesian-axis-tick-value")
    .filter({ hasText: /^€/ });
  await expect.poll(() => verticalTicks.count()).toBeGreaterThan(1);
  const tickLabels = await verticalTicks.allTextContents();
  expect(new Set(tickLabels).size).toBe(tickLabels.length);
  await expect(status).toHaveText(
    "Jan 2, 2026 to Aug 2, 2026 · Latest value €11,000,001,000.00"
  );
  await expectNoHorizontalOverflow(page);
});

/**
 * GIVEN there are no recorded portfolio values, WHEN history opens, THEN it
 * explains the empty state without presenting unused range controls.
 */
test("empty value history omits range controls", async ({ page }) => {
  await openStory(
    page,
    "Patterns / Portfolio value history",
    "No recorded values"
  );
  const history = page.getByRole("region", {
    name: "Portfolio value over time",
  });
  await expect(history.getByRole("status")).toHaveText(
    "No portfolio values are available yet."
  );
  await expect(history.getByRole("radiogroup")).toHaveCount(0);
});

/**
 * GIVEN a portfolio in first use, then with its first asset chosen, then with
 * the setup finished
 * WHEN the overview renders each stage
 * THEN the empty stage shows a placeholder summary (no cash balance yet) and
 * the wizard on its first step, the asset stage shows no placeholders and the
 * wizard on its last step with two steps completed, and the finished stage
 * shows the portfolio without any setup card.
 */
test("first-use overview stages expose placeholders and setup progress", async ({
  page,
}) => {
  await openStory(page, "Compositions / Portfolio overview", "First use");
  await expect(
    page.getByRole("region", { name: "Portfolio value over time" })
  ).toHaveCount(0);
  await expect(
    page.getByRole("region", { name: "Portfolio value" })
  ).toHaveAttribute("data-placeholder", "true");
  // Cash is unavailable until the portfolio is populated.
  await expect(
    page
      .getByRole("region", { name: "Portfolio value" })
      .getByText("Cash balance")
  ).toHaveCount(0);
  const wizard = page.getByRole("region", { name: "Set up your portfolio" });
  await expect(wizard).toBeVisible();
  await expect(wizard.getByText("Step 1 of 3", { exact: false })).toBeVisible();
  await expect(
    wizard.locator('.ds-setup-wizard__segment[data-state="complete"]')
  ).toHaveCount(0);

  await openStory(
    page,
    "Compositions / Portfolio overview",
    "First use asset added"
  );
  await expect(
    page.getByRole("region", { name: "Portfolio value" })
  ).not.toHaveAttribute("data-placeholder", "true");
  await expect(
    page.locator('.ds-setup-wizard__segment[data-state="complete"]')
  ).toHaveCount(2);
  await expect(
    page.getByRole("heading", { name: "Set target weights" })
  ).toBeVisible();
  await expect(page.getByText("1 asset", { exact: true })).toBeVisible();

  await openStory(
    page,
    "Compositions / Portfolio overview",
    "First use weights complete"
  );
  await expect(
    page.getByRole("region", { name: "Set up your portfolio" })
  ).toHaveCount(0);
  await expect(page.getByText("1 asset", { exact: true })).toBeVisible();
});

test("portfolio selector keeps overview content and navigation synchronized", async ({
  page,
}, testInfo) => {
  const storyId = await findStory(
    page,
    "Compositions / Portfolio overview",
    "Populated"
  );
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
  await page.waitForLoadState("networkidle");

  await page
    .getByRole("button", {
      name: /Select portfolio, current portfolio Core portfolio/i,
    })
    .click();
  await page.getByRole("menuitem", { name: "Emergency fund" }).click();

  await expect(
    page.getByRole("heading", { name: "Emergency fund" })
  ).toBeVisible();
  await expect(
    page
      .getByRole("region", { name: "Portfolio value over time" })
      .getByRole("status")
  ).toContainText("Latest value €14,825.16");
  await expect(
    page.getByRole("button", {
      name: /Select portfolio, current portfolio Emergency fund/i,
    })
  ).toBeVisible();
  const assetNames = page.locator(
    testInfo.project.name === "storybook-mobile"
      ? ".ds-asset-card__name"
      : ".ds-asset-identity__name"
  );
  await expect(assetNames).toHaveText(["Cash"]);
});

test("asset collection landmarks follow their visible heading", async ({
  page,
}) => {
  const storyId = await findStory(
    page,
    "Patterns / Portfolio",
    "Portfolio workspace shell"
  );
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
  await page.waitForLoadState("networkidle");

  const collection = page.locator("section.ds-asset-collection").first();
  const headingId = await collection.getAttribute("aria-labelledby");
  expect(headingId).toBeTruthy();
  if (headingId) {
    await expect(page.locator(`[id="${headingId}"]`)).toHaveText("Holdings");
  }
});

/**
 * GIVEN the asset collection in its default Simple mode
 * WHEN the investor switches to Strategic and collapses the Equities group
 * THEN class group rows appear with their assets, and collapsing hides only
 * that class's asset rows while keeping the toggle's expanded state exact.
 */
test("asset collection groups assets by class in strategic mode", async ({
  page,
}) => {
  const storyId = await findStory(page, "Patterns / Portfolio", "Assets");
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
  await page.waitForLoadState("networkidle");

  const visibleNames = page.locator(
    ".ds-asset-identity__name:visible, .ds-asset-card__name:visible"
  );
  await expect(
    page.getByRole("button", { name: "Collapse Equities" })
  ).toHaveCount(0);
  await expect(visibleNames).toHaveCount(5);

  // Phones switch the mode inside the Table options drawer.
  const optionsButton = page.getByRole("button", { name: "Table options" });
  if (await optionsButton.isVisible()) {
    await optionsButton.click();
    await page.getByRole("radio", { name: "Strategic" }).check();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toBeHidden();
  } else {
    await page.getByRole("radio", { name: "Strategic" }).click();
  }
  const collapse = page.getByRole("button", { name: "Collapse Equities" });
  await expect(collapse).toBeVisible();
  await expect(collapse).toHaveAttribute("aria-expanded", "true");
  await expect(
    page.getByRole("button", { name: "Collapse Bonds" })
  ).toBeVisible();
  await expect(visibleNames).toHaveCount(5);

  await collapse.click();
  const expand = page.getByRole("button", { name: "Expand Equities" });
  await expect(expand).toHaveAttribute("aria-expanded", "false");
  await expect(visibleNames).toHaveCount(2);
  await expect(
    page.getByText("Vanguard FTSE All-World UCITS ETF").locator("visible=true")
  ).toHaveCount(0);

  await expand.click();
  await expect(visibleNames).toHaveCount(5);
});

/**
 * GIVEN the desktop asset table in Simple mode, sorted by target weight
 * WHEN the investor activates the Current value and Asset headers
 * THEN aria-sort moves to the activated header and the order follows it.
 */
test("asset table headers sort the assets", async ({ page }, testInfo) => {
  test.skip(
    testInfo.project.name === "storybook-mobile",
    "Sortable headers belong to the desktop table."
  );
  const storyId = await findStory(page, "Patterns / Portfolio", "Assets");
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
  await page.waitForLoadState("networkidle");

  const targetHeader = page.getByRole("columnheader", {
    name: "Target weight",
  });
  const valueHeader = page.getByRole("columnheader", { name: "Current value" });
  const names = page.locator(".ds-asset-identity__name");
  await expect(targetHeader).toHaveAttribute("aria-sort", "descending");
  await expect(names.first()).toHaveText("Vanguard FTSE All-World UCITS ETF");

  await valueHeader.getByRole("button").click();
  await expect(valueHeader).toHaveAttribute("aria-sort", "descending");
  await expect(targetHeader).toHaveAttribute("aria-sort", "none");
  await expect(names.first()).toHaveText("Vanguard FTSE All-World UCITS ETF");

  await valueHeader.getByRole("button").click();
  await expect(valueHeader).toHaveAttribute("aria-sort", "ascending");
  await expect(names.first()).toHaveText("Cash");
});

/** The setup wizard card of the first-use overview. */
function setupWizard(page: Page): Locator {
  return page.getByRole("region", { name: "Set up your portfolio" });
}

/**
 * GIVEN a portfolio in first use on a phone or desktop
 * WHEN the investor names it, picks an asset, keeps the 100% weight and
 * finishes
 * THEN each step unlocks only after the previous one is valid, completed steps
 * can be reopened from the progress bar, and finishing removes the card and
 * leaves the portfolio with its first asset on the page.
 */
test("setup wizard walks name, asset and weight, then disappears", async ({
  page,
}) => {
  await openStory(page, "Compositions / Portfolio overview", "First use");
  const wizard = setupWizard(page);
  const steps = wizard.getByRole("list", { name: "Setup steps" });
  const continueButton = wizard.getByRole("button", { name: "Continue" });

  // Step 1 needs a name; later steps cannot be opened yet.
  await expect(
    wizard.getByRole("heading", { name: "Name your portfolio" })
  ).toBeVisible();
  await expect(continueButton).toBeDisabled();
  await expect(
    steps.getByRole("button", { name: /First asset/ })
  ).toBeDisabled();
  await expect(steps.getByRole("button", { name: /Name/ })).toHaveAttribute(
    "aria-current",
    "step"
  );
  await wizard.getByRole("textbox", { name: "Portfolio name" }).fill("Starter");
  await wizard.getByRole("combobox", { name: "Base currency" }).click();
  await page.getByRole("option", { name: /USD · US dollar/ }).click();
  await continueButton.click();

  // Step 2 needs a chosen asset.
  const assetHeading = wizard.getByRole("heading", {
    name: "Add your first asset",
  });
  await expect(assetHeading).toBeVisible();
  await expect(assetHeading).toBeFocused();
  await expect(continueButton).toBeDisabled();
  await wizard.getByRole("searchbox", { name: "Search an asset" }).fill("agg");
  const results = wizard.getByRole("region", { name: "Asset search results" });
  await expect(results.getByRole("button")).toHaveCount(1);
  await results.getByRole("button", { name: /AGGH/ }).click();
  await expect(results.getByRole("button", { name: /AGGH/ })).toHaveAttribute(
    "aria-pressed",
    "true"
  );
  await continueButton.click();

  // Step 3 validates the weight live and blocks anything but 100%.
  await expect(
    wizard.getByRole("heading", { name: "Set target weights" })
  ).toBeVisible();
  const weight = wizard.getByRole("textbox", { name: "Target weight" });
  await weight.fill("60");
  await expect(
    wizard.getByText("Weights must total 100%. Right now: 60.0%.")
  ).toBeVisible();
  const finish = wizard.getByRole("button", { name: "Finish setup" });
  await expect(finish).toBeDisabled();
  await weight.fill("100");
  await expect(wizard.getByText("Weights total 100%.")).toBeVisible();
  await expect(finish).toBeEnabled();

  // A completed step reopens from the progress bar and keeps its value.
  await steps.getByRole("button", { name: /Name/ }).click();
  await expect(
    wizard.getByRole("textbox", { name: "Portfolio name" })
  ).toHaveValue("Starter");
  await steps.getByRole("button", { name: /Target weight/ }).click();
  await expect(weight).toHaveValue("100");

  await finish.click();
  await expect(setupWizard(page)).toHaveCount(0);
  await expect(page.getByText("1 asset", { exact: true })).toBeVisible();
  await expect(
    page.locator('.ds-metric-card[data-placeholder="true"]')
  ).toHaveCount(0);
});

/**
 * GIVEN a Strategic portfolio in first use
 * WHEN the wizard reaches its last step
 * THEN it asks for the asset class weight instead of the target weight.
 */
test("setup wizard asks for the class weight in a Strategic portfolio", async ({
  page,
}) => {
  await openStory(page, "Compositions / Portfolio overview", "First use");
  // Story controls change the allocation method through the URL args.
  const storyId = await findStory(
    page,
    "Compositions / Portfolio overview",
    "First use asset added"
  );
  await page.goto(
    `/iframe.html?id=${encodeURIComponent(storyId)}&args=allocationMethod:strategic`
  );
  await page.waitForLoadState("networkidle");
  const wizard = setupWizard(page);
  await expect(
    wizard.getByRole("heading", { name: "Set the class weight" })
  ).toBeVisible();
  await expect(
    wizard.getByRole("textbox", { name: "Asset class weight" })
  ).toBeVisible();
  await expect(
    wizard.getByRole("button", { name: /Class weight/ })
  ).toHaveAttribute("aria-current", "step");
});

/**
 * GIVEN each step of the setup wizard
 * WHEN it is shown on a phone
 * THEN there is no sideways scroll, every control and progress step is at
 * least 44px tall, and the wizard has no accessibility violations; on desktop
 * only the accessibility check applies.
 */
test("setup wizard steps are accessible and touch friendly", async ({
  page,
}, testInfo) => {
  const mobile = testInfo.project.name === "storybook-mobile";
  for (const story of [
    "First use",
    "First use name complete",
    "First use asset added",
  ]) {
    await openStory(page, "Compositions / Portfolio overview", story);
    const wizard = setupWizard(page);
    await expect(wizard).toBeVisible();
    if (mobile) {
      await expectNoHorizontalOverflow(page);
      const controls = wizard
        .getByRole("textbox")
        .or(wizard.getByRole("searchbox"))
        .or(wizard.getByRole("combobox"))
        .or(wizard.getByRole("button"));
      const count = await controls.count();
      expect(count).toBeGreaterThan(0);
      for (let index = 0; index < count; index += 1) {
        const box = await controls.nth(index).boundingBox();
        expect(box?.height ?? 0).toBeGreaterThanOrEqual(43.5);
      }
    }
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  }
});

/**
 * GIVEN the setup wizard on its first step
 * WHEN the investor tabs through it
 * THEN focus visits the name, the currency and Continue in reading order,
 * and Enter in the name field continues once the step is valid.
 */
test("setup wizard keeps a natural keyboard order", async ({ page }) => {
  await openStory(page, "Compositions / Portfolio overview", "First use");
  const wizard = setupWizard(page);
  const name = wizard.getByRole("textbox", { name: "Portfolio name" });
  await name.focus();
  await page.keyboard.type("Starter");
  await page.keyboard.press("Tab");
  await expect(
    wizard.getByRole("combobox", { name: "Base currency" })
  ).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(wizard.getByRole("button", { name: "Continue" })).toBeFocused();
  await name.focus();
  await page.keyboard.press("Enter");
  await expect(
    wizard.getByRole("heading", { name: "Add your first asset" })
  ).toBeFocused();
});

const INVEST_TITLE = "Compositions / Invest";

/** Opens an Invest composition story, using the mobile sibling on the phone project. */
async function openInvest(
  page: Page,
  name: string,
  options: { mobileVariant?: boolean } = {}
) {
  const mobile = options.mobileVariant ?? false;
  const storyId = await findStory(
    page,
    INVEST_TITLE,
    mobile ? `${name} Mobile` : name
  );
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
  await page.waitForLoadState("networkidle");
}

/** The first rendered match of an exact text, ignoring responsive duplicates that are hidden. */
function visibleText(page: Page, text: string): Locator {
  return page.getByText(text, { exact: true }).locator("visible=true").first();
}

async function expectNoHorizontalOverflow(page: Page) {
  const documentWidth = await page
    .locator("body")
    .evaluate((node) => node.scrollWidth);
  const viewportWidth = await page.evaluate(() => window.innerWidth);
  expect(documentWidth).toBeLessThanOrEqual(viewportWidth);
}

async function overlaps(first: Locator, second: Locator) {
  const a = await first.boundingBox();
  const b = await second.boundingBox();
  expect(a).not.toBeNull();
  expect(b).not.toBeNull();
  return (
    a!.x < b!.x + b!.width &&
    a!.x + a!.width > b!.x &&
    a!.y < b!.y + b!.height &&
    a!.y + a!.height > b!.y
  );
}

test.describe("Invest journey", () => {
  // GIVEN the Invest journey on its drift view, WHEN the investor adds money,
  // keeps their amount while switching path, continues to the proposal, goes
  // back to the rules and updates the portfolio, THEN each step shows the
  // fixture figures, the amount survives going back, and an updated summary
  // lists the changed quantities.
  test("drift leads through plan and proposal to an updated portfolio", async ({
    page,
  }, testInfo) => {
    await openInvest(page, "Drift overview", {
      mobileVariant: testInfo.project.name === "storybook-mobile",
    });

    await expect(
      page.getByRole("heading", { level: 1, name: "Invest" })
    ).toBeVisible();
    await expect(
      visibleText(page, formatPoints(addMoneyProposal.driftBefore))
    ).toBeVisible();

    // The path actions sit in the page header, outside the comparison card.
    const paths = page
      .getByRole("group", { name: "Investment paths" })
      .locator("visible=true");
    await expect(
      paths.getByRole("button", { name: "Rebalance" })
    ).toBeVisible();
    await expect(page.locator(".ds-path-card")).toHaveCount(0);
    await paths.getByRole("button", { name: "Add money" }).click();
    const amount = page.getByLabel("Amount to invest");
    await expect(amount).toBeVisible();

    // The path switch lives inside the Budget and rules card.
    await expect(
      page
        .locator(".ds-plan-form__rules")
        .getByRole("radiogroup", { name: "Investment path" })
    ).toBeVisible();

    // Switching path keeps what was typed.
    await amount.fill("750");
    await page.getByRole("radio", { name: "Rebalance" }).click();
    await expect(page.getByLabel("New money to add (optional)")).toHaveValue(
      "750"
    );
    await page.getByRole("radio", { name: "Add money" }).click();
    await expect(amount).toHaveValue("750");

    const suggested = suggestedAmountStates.amount;
    if (suggested.status !== "amount") throw new Error("fixture changed");
    await page.getByRole("button", { name: "Use suggested" }).click();
    await expect(amount).toHaveValue(String(suggested.amount));

    await page.getByRole("button", { name: "Continue" }).click();
    await expect(
      page.getByRole("button", { name: "Update portfolio" })
    ).toBeVisible();
    for (const transaction of addMoneyProposal.transactions) {
      await expect(
        visibleText(page, formatCurrency(transaction.amount))
      ).toBeVisible();
    }
    const funding = page.getByLabel("Funding and costs");
    await expect(funding).toContainText("New money");
    await expect(funding).toContainText(
      formatCurrency(addMoneyProposal.fundedBy?.newMoney ?? 0)
    );

    // Going back to the rules keeps the amount.
    await page.getByRole("button", { name: "Back to rules" }).click();
    await expect(amount).toHaveValue(String(suggested.amount));

    await page.getByRole("button", { name: "Continue" }).click();
    await page.getByRole("button", { name: "Update portfolio" }).click();
    await expect(
      page.getByRole("heading", { name: "Portfolio updated" })
    ).toBeVisible();
    for (const change of addMoneyResult.changes) {
      await expect(visibleText(page, change.ticker)).toBeVisible();
    }

    await page.getByRole("button", { name: "Back to portfolio" }).click();
    await expect(
      page.getByRole("heading", { name: "Current vs target" })
    ).toBeVisible();
  });

  // GIVEN the Rebalance proposal, WHEN it is reviewed, THEN overweight assets
  // are sold, the funding note names the sale proceeds and cash used, sale
  // commissions are said not to be estimated, and no Buy only option exists on
  // the Rebalance plan.
  test("rebalance sells overweight assets and offers no buy-only toggle", async ({
    page,
  }) => {
    await openInvest(page, "Plan rebalance");
    await expect(page.getByRole("checkbox", { name: /Buy only/i })).toHaveCount(
      0
    );
    await expect(page.getByLabel("New money to add (optional)")).toBeVisible();

    await openInvest(page, "Proposal rebalance");
    const sells = rebalanceProposal.transactions.filter(
      (transaction) => transaction.action === "sell"
    );
    expect(sells.length).toBeGreaterThan(0);
    await expect(visibleText(page, "Sell")).toBeVisible();
    for (const sell of sells) {
      await expect(visibleText(page, sell.ticker)).toBeVisible();
    }
    const fundedBy = rebalanceProposal.fundedBy;
    expect(fundedBy).not.toBeNull();
    const funding = page.getByLabel("Funding and costs");
    await expect(funding).toContainText("Sale proceeds");
    await expect(funding).toContainText(
      formatCurrency(fundedBy?.saleProceeds ?? 0)
    );
    await expect(funding).toContainText("Cash used");
    await expect(funding).toContainText(
      formatCurrency(fundedBy?.cashUsed ?? 0)
    );
    await expect(
      page.getByRole("region", { name: "Proposal review" })
    ).toContainText("Sale commissions are not estimated.");
  });

  // GIVEN the Add money plan, WHEN the investor enters a negative, invalid,
  // or zero amount, THEN Continue is blocked and the field explains how to
  // recover. Accepting the suggested amount makes the plan valid again.
  test("add money requires a valid positive budget", async ({ page }) => {
    await openInvest(page, "Plan add money");
    const amount = page.getByLabel("Amount to invest");
    const suggested = suggestedAmountStates.amount;
    if (suggested.status !== "amount") throw new Error("fixture changed");

    const continueButton = page.getByRole("button", { name: "Continue" });
    for (const invalidAmount of ["-500", "5abc00", "1,2,3", "0", ""]) {
      await amount.fill(invalidAmount);
      await expect(amount).toHaveValue(invalidAmount);
      await expect(amount).toHaveAttribute("aria-invalid", "true");
      await expect(amount).toHaveAccessibleDescription(
        /Enter an amount greater than zero/
      );
      await expect(continueButton).toBeDisabled();
    }

    await page.getByRole("button", { name: "Use suggested" }).click();
    await expect(amount).toHaveValue(String(suggested.amount));
    await expect(continueButton).toBeEnabled();
  });

  // GIVEN the plan step, WHEN the investor opens the transaction fee editor and
  // presses Escape, THEN it closes and focus returns to the Edit button.
  test("transaction fee editor closes with Escape and restores focus", async ({
    page,
  }) => {
    await openInvest(page, "Plan add money");
    const edit = page.getByRole("button", { name: "Edit transaction fees" });
    await edit.click();
    await expect(page.locator(".ds-fee-configuration:visible")).toHaveCount(1);
    await page.keyboard.press("Escape");
    await expect(page.locator(".ds-fee-configuration:visible")).toHaveCount(0);
    await expect(edit).toBeFocused();

    // The Canvas story opens the same editor immediately.
    await openInvest(page, "Commissions dialog");
    await expect(page.locator(".ds-fee-configuration:visible")).toHaveCount(1);
    await page.keyboard.press("Escape");
    await expect(page.locator(".ds-fee-configuration:visible")).toHaveCount(0);
    await expect(
      page.getByRole("button", { name: "Edit transaction fees" })
    ).toBeFocused();
  });

  // GIVEN the drift view on a phone, WHEN it first loads, THEN the Add money and
  // Rebalance buttons are inside the first viewport without scrolling and the
  // Portfolio value is not broken across lines.
  test("mobile drift shows its path actions without scrolling", async ({
    page,
  }, testInfo) => {
    test.skip(
      testInfo.project.name !== "storybook-mobile",
      "The first-viewport contract is mobile-only."
    );
    await openInvest(page, "Drift overview", { mobileVariant: true });
    const viewport = page.viewportSize();
    for (const name of ["Add money", "Rebalance"]) {
      const box = await page.getByRole("button", { name }).boundingBox();
      expect(box).not.toBeNull();
      expect(box!.y).toBeGreaterThanOrEqual(0);
      expect(box!.y + box!.height).toBeLessThanOrEqual(viewport!.height);
    }
    await expectNoHorizontalOverflow(page);
  });

  // GIVEN the drift metric strip, WHEN it renders at any width, THEN each
  // figure stays on one line.
  test("drift metric values never wrap mid-number", async ({
    page,
  }, testInfo) => {
    await openInvest(page, "Drift overview", {
      mobileVariant: testInfo.project.name === "storybook-mobile",
    });
    const values = page.locator(
      ".ds-metric-strip .ds-metric-card__value:visible"
    );
    expect(await values.count()).toBeGreaterThan(0);
    for (const value of await values.all()) {
      const lines = await value.evaluate((node) => {
        const lineHeight = parseFloat(getComputedStyle(node).lineHeight);
        return Math.round(node.getBoundingClientRect().height / lineHeight);
      });
      expect(lines).toBe(1);
    }
  });

  // GIVEN the drift, plan and proposal screens in the portfolio workspace,
  // WHEN the viewport is 1024 or 1180 pixels wide, THEN the page does not
  // scroll sideways, no metric value is clipped by its card, the plan's path
  // switch spans the budget and rules section, and the drift screen shows Add money
  // (primary) and Rebalance (secondary) outside any card, in the first viewport.
  for (const width of [1024, 1180]) {
    test(`invest screens fit the main column at ${width}px`, async ({
      page,
    }, testInfo) => {
      test.skip(
        testInfo.project.name === "storybook-mobile",
        "Mid-width desktop layouts are not exercised on the phone project."
      );
      await page.setViewportSize({ width, height: 800 });

      const screens = [
        "Drift overview",
        "Plan add money",
        "Proposal add money",
        "Proposal rebalance",
      ];
      for (const story of screens) {
        await openInvest(page, story);
        await expectNoHorizontalOverflow(page);
        const clipped = await page
          .locator(".ds-metric-card__value:visible")
          .evaluateAll((nodes) =>
            nodes
              .filter((node) => node.scrollWidth > node.clientWidth)
              .map((node) => node.textContent)
          );
        expect(clipped, `${story} at ${width}px clips metric values`).toEqual(
          []
        );
      }

      await openInvest(page, "Plan add money");
      const strategy = page.getByRole("radiogroup", {
        name: "Investment path",
      });
      const rules = page.getByRole("region", { name: "Budget and rules" });
      const switchBox = await strategy.boundingBox();
      const rulesBox = await rules.boundingBox();
      expect(switchBox).not.toBeNull();
      expect(rulesBox).not.toBeNull();
      expect(switchBox!.width).toBeCloseTo(rulesBox!.width, 0);

      await openInvest(page, "Drift overview");
      const addMoney = page.getByRole("button", { name: "Add money" });
      const rebalance = page.getByRole("button", { name: "Rebalance" });
      await expect(addMoney).toHaveClass(/ds-button--primary/);
      await expect(rebalance).toHaveClass(/ds-button--secondary/);
      for (const button of [addMoney, rebalance]) {
        expect(await button.evaluate((node) => node.closest(".ds-card"))).toBe(
          null
        );
        const box = await button.boundingBox();
        expect(box).not.toBeNull();
        expect(box!.y + box!.height).toBeLessThanOrEqual(800);
      }
    });
  }

  // GIVEN each Invest step on a phone, WHEN it is shown, THEN nothing scrolls
  // sideways, steps with a pinned action bar offer no floating page-actions
  // button, and the primary action is reachable and not covered.
  test("mobile steps keep actions reachable without overlap", async ({
    page,
  }, testInfo) => {
    test.skip(
      testInfo.project.name !== "storybook-mobile",
      "The pinned action bar is a mobile-only contract."
    );
    const steps = [
      { story: "Drift overview", primary: "Add money" },
      { story: "Plan add money", primary: "Continue" },
      { story: "Proposal add money", primary: "Update portfolio" },
      { story: "Proposal rebalance", primary: "Update portfolio" },
      { story: "Updated", primary: "Back to portfolio" },
    ];
    for (const step of steps) {
      await openInvest(page, step.story, { mobileVariant: true });
      await expectNoHorizontalOverflow(page);

      const primary = page.getByRole("button", { name: step.primary });
      await primary.scrollIntoViewIfNeeded();
      await expect(primary).toBeVisible();
      const box = await primary.boundingBox();
      const viewport = page.viewportSize();
      expect(box).not.toBeNull();
      expect(box!.y + box!.height).toBeLessThanOrEqual(viewport!.height);

      const bar = page.locator(".ds-sticky-action-bar:visible");
      if ((await bar.count()) > 0) {
        const position = await bar.evaluate(
          (node) => window.getComputedStyle(node).position
        );
        expect(position).toBe("fixed");
        // A step with a pinned bar offers no floating page-actions button, so
        // the two never compete for the bottom corner.
        await expect(pageActionsButton(page)).toHaveCount(0);
        // Nothing sits on top of the primary action.
        const covered = await primary.evaluate((node) => {
          const rect = node.getBoundingClientRect();
          const top = document.elementFromPoint(
            rect.x + rect.width / 2,
            rect.y + rect.height / 2
          );
          return !node.contains(top);
        });
        expect(covered).toBe(false);
      }
    }
  });

  // GIVEN the plan step on a desktop screen, WHEN it is shown, THEN the
  // actions sit in the page flow instead of being pinned to the screen edge.
  test("desktop keeps step actions in the page flow", async ({
    page,
  }, testInfo) => {
    test.skip(
      testInfo.project.name === "storybook-mobile",
      "Pinning to the screen edge is the mobile behaviour."
    );
    await openInvest(page, "Plan add money");
    const bar = page.locator(".ds-sticky-action-bar:visible");
    await expect(bar).toHaveCount(1);
    const position = await bar.evaluate(
      (node) => window.getComputedStyle(node).position
    );
    expect(position).not.toBe("fixed");
  });

  // GIVEN each edge state of the proposal, WHEN it is shown, THEN it explains
  // why there is nothing to approve and offers a way forward.
  for (const edge of [
    { story: "Proposal blocked", title: "Target weights must total 100%" },
    { story: "Proposal needs amount", title: "Nothing to invest yet" },
    {
      story: "Proposal on target",
      title: "You already reached your target allocation",
    },
    { story: "Proposal fees too high", title: "Transaction fees are too high" },
    {
      story: "Proposal price too high",
      title: "Your amount is too small for whole units",
    },
    {
      story: "Proposal error",
      title: "We could not calculate your transactions",
    },
  ]) {
    test(`${edge.story.toLowerCase()} explains the state`, async ({ page }) => {
      await openInvest(page, edge.story);
      await expect(
        page.getByRole("heading", { name: edge.title })
      ).toBeVisible();
      await expect(
        page.getByRole("button", { name: "Update portfolio" })
      ).toHaveCount(0);
      await expect(
        page.locator(".ds-sticky-action-bar:visible").getByRole("button")
      ).not.toHaveCount(0);
    });
  }
});
test.describe("latest design-system polish", () => {
  /**
   * GIVEN the Add asset overlay open on an asset being edited
   * WHEN the investor opens the transaction fee editor, saves or dismisses it
   * THEN one nested fee overlay (dialog on desktop, drawer on mobile) sits above
   * the parent overlay, dismissal discards unsaved choices and focus returns to
   * the fee trigger.
   */
  test("fixed fee configuration uses one nested responsive overlay and restores focus", async ({
    page,
  }, testInfo) => {
    const storyId = await findStory(
      page,
      "Compositions / Add asset",
      "New asset edit"
    );
    await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
    await page.waitForLoadState("networkidle");

    const feeTrigger = page.getByRole("button", {
      name: "Edit transaction fees",
    });

    // Dismissal should discard a policy choice that has not been saved.
    await feeTrigger.click();
    await page.getByRole("radio", { name: "Fixed" }).click();
    await page.keyboard.press("Escape");
    await expect(page.locator(".ds-fee-summary:visible")).toContainText(
      "Default"
    );

    await feeTrigger.click();
    await page.getByRole("radio", { name: "Fixed" }).click();
    await page.getByLabel("Maximum impact").fill("9");
    await page.getByLabel("Amount").fill("99");
    await page.getByRole("radio", { name: "Default" }).click();
    await expect(page.locator(".ds-fee-configuration:visible")).toContainText(
      "maximum impact 0.5% · amount €2.50"
    );
    await page.keyboard.press("Escape");
    await expect(page.locator(".ds-fee-summary:visible")).toContainText(
      "Default"
    );

    await feeTrigger.click();
    await page.getByRole("radio", { name: "Fixed" }).click();

    // The story's Add asset overlay stays open as the parent, so exactly one
    // nested fee overlay is stacked above exactly one parent overlay.
    if (testInfo.project.name === "storybook-mobile") {
      await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(0);
      await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(2);
      await expect(
        page.locator(".ds-drawer-popup--nested:visible")
      ).toHaveCount(1);
    } else {
      await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(2);
      await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(0);
      await expect(
        page.locator(".ds-dialog-popup--nested:visible")
      ).toHaveCount(1);
    }
    await expect(page.locator(".ds-fee-configuration:visible")).toContainText(
      "Maximum impact"
    );
    await expect(
      page.locator(".ds-fee-configuration:visible .ds-input-with-suffix__chip")
    ).toHaveText(["%", "EUR"]);
    await expect(
      page.locator(".ds-fee-configuration:visible").getByRole("button", {
        name: "Save",
      })
    ).toBeVisible();

    await page
      .locator(".ds-fee-configuration:visible")
      .getByRole("button", { name: "Save" })
      .click();
    await expect(page.locator(".ds-fee-configuration:visible")).toHaveCount(0);
    await expect(feeTrigger).toBeFocused();

    await feeTrigger.click();
    await page.getByRole("radio", { name: "Variable" }).click();
    await expect(page.locator(".ds-fee-configuration:visible")).toContainText(
      "Variable fees are estimated"
    );
    await page.getByLabel("Min fee").fill("50");
    await page.getByLabel("Max fee").fill("25");
    await expect(page.getByLabel("Min fee")).toHaveValue("50");
    await expect(page.getByLabel("Max fee")).toHaveValue("25");
    await expect(page.getByLabel("Min fee")).toHaveAccessibleDescription(
      /Minimum fee must not exceed maximum fee/
    );
    await expect(
      page
        .locator(".ds-fee-configuration:visible")
        .getByRole("button", { name: "Save" })
    ).toBeDisabled();
    await page.keyboard.press("Escape");
    await expect(page.locator(".ds-fee-configuration:visible")).toHaveCount(0);
    await expect(feeTrigger).toBeFocused();
    await expect(page.locator(".ds-fee-summary:visible")).toContainText(
      "Fixed"
    );
  });

  test("allocation method uses a selected radio card and fee controls stay segmented", async ({
    page,
  }) => {
    const storyId = await findStory(
      page,
      "Compositions / Portfolio settings",
      "Allocation method open"
    );
    await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
    await page.waitForLoadState("networkidle");
    const selected = page.locator(
      ".ds-radio-card-group__option:has(.ds-radio-card-group__radio[data-checked])"
    );
    await expect(selected).toHaveCount(1);
    await expect(selected).toContainText("Simple");
    await expect(page.locator(".ds-segmented-control:visible")).toContainText(
      "Zero"
    );
    await expect(page.locator(".ds-segmented-control:visible")).toContainText(
      "Variable"
    );
  });

  test("portfolio fee policies reveal the legacy forms inline", async ({
    page,
  }) => {
    const storyId = await findStory(
      page,
      "Compositions / Portfolio settings",
      "Allocation method open"
    );
    await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
    await page.waitForLoadState("networkidle");

    await page.getByRole("radio", { name: "Fixed" }).click();
    await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(0);
    await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(0);
    await expect(page.getByLabel("Maximum impact")).toBeVisible();
    await expect(page.getByLabel("Amount")).toBeVisible();

    await page.getByRole("radio", { name: "Variable" }).click();
    for (const label of [
      "Maximum impact",
      "Fee percentage",
      "Min fee",
      "Max fee",
    ]) {
      await expect(page.getByLabel(label)).toBeVisible();
    }
    await expect(
      page.getByText("Variable fees are estimated", { exact: false })
    ).toBeVisible();
    await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(0);
    await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(0);
  });

  test("disabled switches keep a colored track and thumb", async ({ page }) => {
    const storyId = await findStory(page, "UI / Primitives", "Disabled switch");
    await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
    await page.waitForLoadState("networkidle");
    const disabledSwitch = page.getByRole("switch", { name: "Enable alerts" });
    const colors = await disabledSwitch.evaluate((element) => {
      const style = window.getComputedStyle(element);
      const thumb = window.getComputedStyle(element, "::after");
      return {
        track: style.backgroundColor,
        thumb: thumb.backgroundColor,
        border: style.borderColor,
      };
    });
    expect(colors.track).not.toBe("rgba(0, 0, 0, 0)");
    expect(colors.thumb).not.toBe("rgb(255, 255, 255)");
    expect(colors.border).not.toBe("rgba(0, 0, 0, 0)");
  });

  test("untoggled switches use the violet thumb treatment", async ({
    page,
  }) => {
    const storyId = await findStory(page, "UI / Primitives", "Form states");
    await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
    await page.waitForLoadState("networkidle");
    const toggle = page.getByRole("switch", { name: "Enable alerts" });
    const thumb = await toggle.evaluate(
      (element) => window.getComputedStyle(element, "::after").backgroundColor
    );
    expect(thumb).not.toBe("rgb(255, 255, 255)");
  });

  test("every button variant exposes a persistent pressed state", async ({
    page,
  }) => {
    const storyId = await findStory(
      page,
      "UI / Primitives",
      "Button pressed states"
    );
    await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
    await page.waitForLoadState("networkidle");
    const pressedButtons = page.locator('button[data-pressed="true"]');
    await expect(pressedButtons).toHaveCount(6);
    expect(
      await pressedButtons.evaluateAll((buttons) =>
        buttons.every(
          (button) => button.getAttribute("aria-pressed") === "true"
        )
      )
    ).toBe(true);
  });
});

test.describe("Storybook docs and overlay smoke", () => {
  test("journey docs show closed overview states without stacked dialogs", async ({
    page,
  }) => {
    const docsStories = [
      "Compositions / Portfolio overview",
      "Compositions / Add asset",
      "Compositions / Edit and remove asset",
      "Compositions / Portfolio settings",
      "Compositions / Invest",
    ] as const;

    for (const title of docsStories) {
      const docsId = await findDocs(page, title);
      await expectDocsWithoutOpenDialogs(page, docsId);
    }
  });

  for (const storyName of ["Transaction fees", "Remove confirmation"]) {
    /**
     * GIVEN the Edit and remove asset story for this stage
     * WHEN it renders
     * THEN only the stage's overlay is open (a drawer on mobile fees, which is
     * exposed as the one dialog) and Escape closes it without a Cancel button.
     */
    test(`${storyName} opens only its active overlay`, async ({
      page,
    }, testInfo) => {
      const storyId = await findStory(
        page,
        "Compositions / Edit and remove asset",
        storyName
      );
      await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
      await page.waitForLoadState("networkidle");

      if (storyName === "Remove confirmation") {
        await expect(page.getByRole("dialog")).toHaveCount(1);
      } else if (testInfo.project.name === "storybook-mobile") {
        // A drawer is a modal dialog for assistive technology, so the single
        // exposed dialog must be that drawer rather than a dialog popup.
        await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(1);
        await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(0);
        await expect(page.getByRole("dialog")).toHaveCount(1);
      } else {
        await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(1);
      }
      await expect(page.getByRole("button", { name: "Cancel" })).toHaveCount(0);
      await page.keyboard.press("Escape");
      await expect(page.getByRole("dialog")).toBeHidden();
      await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(0);
    });
  }
});

/**
 * GIVEN the detailed Assets story at the mobile viewport
 * WHEN the cards render
 * THEN every card carries quantity, price and average cost basis (an em dash
 * when missing), matching the detailed desktop columns.
 */
test("detailed mobile asset cards keep the table's detail fields", async ({
  page,
}, testInfo) => {
  test.skip(
    testInfo.project.name !== "storybook-mobile",
    "Cards are the mobile presentation."
  );
  const storyId = await findStory(page, "Patterns / Portfolio", "Assets");
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
  await page.waitForLoadState("networkidle");

  const details = page.locator(".ds-asset-card__details");
  await expect(details).toHaveCount(5);
  await expect(details.first()).toContainText("Quantity");
  await expect(details.first()).toContainText("Current price");
  await expect(details.first()).toContainText("Average cost basis");
});

async function openStory(page: Page, title: string, name: string) {
  const storyId = await findStory(page, title, name);
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
  await page.waitForLoadState("networkidle");
}

/**
 * GIVEN the Assets story at the mobile viewport, ordered by target weight
 * WHEN the investor opens "Table options", picks "Asset name" in Sort by and
 * then reverses the order
 * THEN the cards behind the drawer reorder alphabetically and then in reverse,
 * live, and Done closes the drawer and returns focus to the options button.
 */
test("mobile table options drawer sorts the asset cards", async ({
  page,
}, testInfo) => {
  test.skip(
    testInfo.project.name !== "storybook-mobile",
    "The sort control replaces sortable headers on mobile only."
  );
  await openStory(page, "Patterns / Portfolio", "Assets");

  // The inline controls no longer take a row of their own.
  await expect(page.getByLabel("Sort by")).toBeHidden();
  await expect(
    page.getByRole("radiogroup", { name: "Table mode" })
  ).toBeHidden();

  const trigger = page.getByRole("button", { name: "Table options" });
  await trigger.click();
  const drawer = page.getByRole("dialog", { name: "Table options" });
  await expect(drawer).toBeVisible();

  const names = page.locator(".ds-asset-card__name");
  await drawer.getByLabel("Sort by").selectOption({ label: "Asset name" });
  const ascending = await names.allTextContents();
  expect(ascending).toEqual([...ascending].sort((a, b) => a.localeCompare(b)));
  await drawer.getByRole("button", { name: /reverse sort order/ }).click();
  const descending = await names.allTextContents();
  expect(descending).toEqual([...ascending].reverse());

  await drawer.getByRole("button", { name: "Done" }).click();
  await expect(drawer).toBeHidden();
  await expect(trigger).toBeFocused();
});

/**
 * GIVEN the Assets story on a phone
 * WHEN the investor switches Table mode to Strategic inside the Table options
 * drawer and dismisses it with Escape
 * THEN the cards group by asset class immediately and the drawer is closed.
 */
test("mobile table options drawer switches the table mode", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name !== "storybook-mobile", "Mobile only.");
  await openStory(page, "Patterns / Portfolio", "Assets");

  await page.getByRole("button", { name: "Table options" }).click();
  const drawer = page.getByRole("dialog", { name: "Table options" });
  await drawer.getByRole("radio", { name: "Strategic" }).check();
  await expect(page.locator(".ds-asset-group-card").first()).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(drawer).toBeHidden();
});

/**
 * GIVEN the Assets story at a desktop viewport
 * WHEN it renders
 * THEN the Table mode switch is inline in the header, the options button and
 * mobile sort control are hidden, because headers sort the table.
 */
test("desktop keeps the mode switch inline and hides table options", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name === "storybook-mobile", "Desktop only.");
  await openStory(page, "Patterns / Portfolio", "Assets");
  await expect(
    page.getByRole("radiogroup", { name: "Table mode" })
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Table options" })
  ).toBeHidden();
  await expect(page.getByLabel("Sort by")).toBeHidden();
});

/**
 * GIVEN the Table options story, whose drawer is open on a phone
 * WHEN it renders
 * THEN the drawer exposes Table mode, Sort by, the reverse button and Done.
 */
test("table options story shows every control in the drawer", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name !== "storybook-mobile", "Mobile only.");
  await openStory(page, "Patterns / Portfolio", "Assets Table Options Mobile");
  const drawer = page.getByRole("dialog", { name: "Table options" });
  await expect(
    drawer.getByRole("radiogroup", { name: "Table mode" })
  ).toBeVisible();
  await expect(drawer.getByLabel("Sort by")).toBeVisible();
  await expect(drawer.getByRole("button", { name: "Done" })).toBeVisible();
});

/**
 * GIVEN the Portfolio overview on desktop
 * WHEN it renders
 * THEN Add asset and Invest stay in the page header, nothing is duplicated
 * above the table, and no floating page-actions button or top-bar navigation
 * button exists.
 */
test("desktop overview keeps Add asset and Invest in the page header", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name === "storybook-mobile", "Desktop only.");
  await openStory(page, "Compositions / Portfolio overview", "Populated");
  const header = page.locator(".ds-page-header");
  await expect(header.getByRole("button", { name: "Add asset" })).toBeVisible();
  await expect(header.getByRole("button", { name: "Invest" })).toBeVisible();
  await expect(
    page
      .locator(".ds-asset-collection")
      .getByRole("button", { name: "Add asset" })
  ).toHaveCount(0);
  await expect(pageActionsButton(page)).toBeHidden();
  await expect(
    page.getByRole("button", { name: "Open navigation menu" })
  ).toBeHidden();
});

/**
 * GIVEN the Portfolio overview on a phone
 * WHEN it renders
 * THEN the page header and the Investments cards carry no Add asset or Invest
 * buttons; both live in the floating page-actions menu, while the Table
 * options button stays.
 */
test("mobile overview moves Add asset and Invest into the page-actions menu", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name !== "storybook-mobile", "Mobile only.");
  await openStory(page, "Compositions / Portfolio overview", "Populated");
  await expect(
    page
      .locator(".ds-asset-collection")
      .getByRole("button", { name: "Add asset" })
  ).toHaveCount(0);
  await expect(
    page
      .locator(".ds-asset-collection")
      .getByRole("button", { name: "Table options" })
  ).toBeVisible();
  await pageActionsButton(page).click();
  const menu = pageActionsMenu(page);
  await expect(menu.getByRole("button")).toHaveText([
    "Add asset",
    "Invest",
    "",
  ]);
});

const PAGE_ACTION_JOURNEYS = [
  {
    page: "overview",
    title: "Compositions / Portfolio overview",
    story: "Populated Mobile",
    actions: ["Add asset", "Invest"],
  },
  {
    page: "invest drift",
    title: INVEST_TITLE,
    story: "Drift overview Mobile",
    actions: ["Add money", "Rebalance"],
  },
  {
    page: "settings (Simple)",
    title: "Compositions / Portfolio settings",
    story: "Settings simple Mobile",
    actions: ["Save changes"],
  },
  {
    page: "settings (Strategic)",
    title: "Compositions / Portfolio settings",
    story: "Settings strategic Mobile",
    actions: ["Save changes", "Review strategic allocation"],
  },
] as const;

test.describe("mobile page-actions menu", () => {
  test.beforeEach(({}, testInfo) => {
    test.skip(
      testInfo.project.name !== "storybook-mobile",
      "The page-actions menu is a phone-only surface."
    );
  });

  for (const journey of PAGE_ACTION_JOURNEYS) {
    /**
     * GIVEN the {page} page on a phone
     * WHEN the investor opens the floating page-actions menu
     * THEN it lists only that page's actions, the first of them in the primary
     * colour, and no navigation destination.
     */
    test(`offers the actions of ${journey.page}`, async ({ page }) => {
      await openStory(page, journey.title, journey.story);
      const fab = pageActionsButton(page);
      await expect(fab).toBeVisible();
      await expect(fab).toHaveAttribute("aria-expanded", "false");
      const background = (locator: Locator) =>
        locator.evaluate((node) => getComputedStyle(node).backgroundColor);
      const fabBackground = await background(fab);
      await fab.click();
      const menu = pageActionsMenu(page);
      await expect(menu).toBeVisible();
      await expect(menu.getByRole("button")).toHaveText([
        ...journey.actions,
        // The close button repeats the floating button in place.
        "",
      ]);
      await expect(menu.getByRole("link")).toHaveCount(0);
      const primary = menu.getByRole("button", { name: journey.actions[0] });
      // The primary pill shares the floating button's primary colour; the
      // others do not.
      expect(await background(primary)).toBe(fabBackground);
      for (const other of journey.actions.slice(1)) {
        expect(
          await background(menu.getByRole("button", { name: other }))
        ).not.toBe(fabBackground);
      }
    });
  }

  /**
   * GIVEN the overview on a phone
   * WHEN the menu is opened with a tap, closed with Escape, then opened again
   * and closed by a tap on the dimmed page
   * THEN focus moves into the menu when it opens and returns to the floating
   * button when it closes, and the button's expanded state follows.
   */
  test("opens and closes with focus moving in and back", async ({ page }) => {
    await openStory(
      page,
      "Compositions / Portfolio overview",
      "Populated Mobile"
    );
    const fab = pageActionsButton(page);
    await fab.click();
    const menu = pageActionsMenu(page);
    await expect(menu).toBeVisible();
    await expect(menu.getByRole("button", { name: "Add asset" })).toBeFocused();
    await expect(
      page.getByRole("button", { name: "Close page actions" })
    ).toBeVisible();

    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
    await expect(fab).toBeFocused();
    await expect(fab).toHaveAttribute("aria-expanded", "false");

    await fab.click();
    await expect(menu).toBeVisible();
    // A tap on the dimmed page, away from the actions, closes the menu.
    await page.mouse.click(40, 300);
    await expect(menu).toHaveCount(0);
    await expect(fab).toBeFocused();

    await fab.click();
    await page.getByRole("button", { name: "Close page actions" }).click();
    await expect(menu).toHaveCount(0);
    await expect(fab).toBeFocused();
  });

  /**
   * GIVEN the open menu
   * WHEN the investor tabs and shift-tabs
   * THEN focus stays in the menu: actions in reading order, then the close
   * button, then back to the first action.
   */
  test("keeps keyboard focus inside the open menu in reading order", async ({
    page,
  }) => {
    await openStory(
      page,
      "Compositions / Portfolio overview",
      "Populated Mobile"
    );
    await pageActionsButton(page).click();
    const menu = pageActionsMenu(page);
    await expect(menu.getByRole("button", { name: "Add asset" })).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(menu.getByRole("button", { name: "Invest" })).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(
      menu.getByRole("button", { name: "Close page actions" })
    ).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(menu.getByRole("button", { name: "Add asset" })).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await expect(
      menu.getByRole("button", { name: "Close page actions" })
    ).toBeFocused();
  });

  /**
   * GIVEN the overview on a phone
   * WHEN the investor chooses Add asset from the menu
   * THEN the menu closes and the Add an asset drawer opens with focus inside
   * it, not pulled back to the floating button.
   */
  test("runs the chosen action after closing, keeping its focus", async ({
    page,
  }) => {
    await openStory(page, "Compositions / Add asset", "Entry point Mobile");
    await chooseFloatingAction(page, "Add asset");
    await expect(pageActionsMenu(page)).toHaveCount(0);
    const dialog = page.getByRole("dialog", { name: "Add an asset" });
    await expect(dialog).toBeVisible();
    expect(
      await dialog.evaluate((node) => node.contains(document.activeElement))
    ).toBe(true);
  });

  /**
   * GIVEN the Invest drift view with targets that total 100%, then without
   * WHEN the investor opens the menu
   * THEN the paths are available in the first case and visible but disabled
   * in the second, matching the page's own buttons.
   */
  test("disables the Invest paths while targets are blocked", async ({
    page,
  }) => {
    const storyId = await findStory(
      page,
      "Compositions / Invest",
      "Drift overview Mobile"
    );
    await page.goto(
      `/iframe.html?id=${encodeURIComponent(storyId)}&args=proposalState:blocked`
    );
    await page.waitForLoadState("networkidle");
    await pageActionsButton(page).click();
    const menu = pageActionsMenu(page);
    await expect(
      menu.getByRole("button", { name: "Add money" })
    ).toBeDisabled();
    await expect(
      menu.getByRole("button", { name: "Rebalance" })
    ).toBeDisabled();
  });

  /**
   * GIVEN the closed and the open menu on each page's story
   * WHEN accessibility is checked
   * THEN there are no violations and the open menu does not scroll sideways.
   */
  test("has no accessibility violations closed or open", async ({ page }) => {
    for (const story of [
      "Floating Actions Mobile",
      "Floating Actions Open Mobile",
      "Floating Actions Invest Open Mobile",
      "Floating Actions Settings Open Mobile",
    ]) {
      await openStory(page, "Patterns / Portfolio", story);
      await expectNoHorizontalOverflow(page);
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations).toEqual([]);
    }
  });

  /**
   * GIVEN the Invest plan, proposal and result steps that pin an action bar
   * WHEN each is shown on a phone
   * THEN no floating page-actions button is offered, so it never overlaps
   * the bar.
   */
  test("is absent where a sticky action bar is pinned", async ({ page }) => {
    for (const story of [
      "Plan add money Mobile",
      "Proposal add money Mobile",
      "Updated Mobile",
    ]) {
      await openStory(page, "Compositions / Invest", story);
      await expect(page.locator(".ds-sticky-action-bar:visible")).toHaveCount(
        1
      );
      await expect(pageActionsButton(page)).toHaveCount(0);
    }
  });

  /**
   * GIVEN the Settings page on a phone with a Strategic selection
   * WHEN Save changes is chosen from the menu
   * THEN it runs the same save as the page's own button.
   */
  test("Save changes in the menu saves the settings", async ({ page }) => {
    await openStory(
      page,
      "Compositions / Portfolio settings",
      "Settings simple Mobile"
    );
    await chooseFloatingAction(page, "Save changes");
    await expect(page.getByText("Portfolio settings saved")).toBeVisible();
  });
});

/**
 * GIVEN the workspace pages on desktop
 * WHEN they render
 * THEN no floating page-actions button is visible, even though the page
 * supplies actions.
 */
test("page-actions menu is absent on desktop", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name === "storybook-mobile", "Desktop only.");
  for (const [title, story] of [
    ["Patterns / Portfolio", "Floating Actions Desktop"],
    ["Compositions / Invest", "Drift overview"],
    ["Compositions / Portfolio settings", "Settings simple"],
  ]) {
    await openStory(page, title, story);
    await expect(
      page.getByRole("button", { name: "Open page actions" })
    ).toBeHidden();
    await expect(
      page.getByRole("button", { name: "Open page actions" })
    ).not.toBeInViewport();
  }
});

/**
 * GIVEN a table wider than its container (edit story on a tablet and the
 * narrow Strategic story) on desktop
 * WHEN the wrapper is scrolled fully to the right and back
 * THEN the Edit / More actions cells stay inside the visible wrapper edge and
 * the header, group and total cells keep the row background, so scrolled
 * content never shows through them.
 */
test("sticky actions column stays visible while the table scrolls", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name === "storybook-mobile", "Desktop only.");
  const stories: [string, string][] = [
    ["Compositions / Edit and remove asset", "Edit Details"],
    ["Patterns / Portfolio", "Assets Strategic Narrow"],
  ];
  for (const [title, name] of stories) {
    // The overview table fits on a desktop, so use a tablet width to scroll it.
    await page.setViewportSize({
      width: title === "Compositions / Edit and remove asset" ? 820 : 1280,
      height: 900,
    });
    await openStory(page, title, name);
    const wrap = page.locator(".ds-table-wrap").first();
    await expect(wrap).toHaveAttribute("data-overflow-end", "true");
    const edit = page.getByRole("button", { name: /^Edit [A-Z]/ }).first();
    await expect(edit).toBeVisible();

    const visibleInWrap = async () => {
      const w = await wrap.boundingBox();
      const b = await edit.boundingBox();
      expect(b && w && b.x >= w.x && b.x + b.width <= w.x + w.width + 1).toBe(
        true
      );
    };
    await visibleInWrap();
    await wrap.evaluate((el) => (el.scrollLeft = el.scrollWidth));
    await expect(wrap).not.toHaveAttribute("data-overflow-end", "true");
    await visibleInWrap();
    await wrap.evaluate((el) => (el.scrollLeft = 0));
    await visibleInWrap();

    // Pinned cells are opaque and match their row.
    const mismatches = await page.evaluate(() => {
      const bad: string[] = [];
      for (const row of document.querySelectorAll(".ds-table tr")) {
        const pinned = row.querySelector<HTMLElement>(".ds-table__actions");
        const sibling = row.querySelector<HTMLElement>(
          "td:not(.ds-table__actions)"
        );
        if (!pinned) continue;
        const bg = getComputedStyle(pinned).backgroundColor;
        if (bg === "rgba(0, 0, 0, 0)") bad.push("transparent");
        // Plain asset rows paint no cell background of their own (the wrapper
        // surface shows through), so only group and total rows are compared.
        const tinted = /ds-table__row--(group|total)/.test(row.className);
        if (
          tinted &&
          sibling &&
          getComputedStyle(sibling).backgroundColor !== bg
        ) {
          bad.push(`${row.className}: ${bg}`);
        }
      }
      return bad;
    });
    expect(mismatches).toEqual([]);
  }
});

/**
 * GIVEN the Edit and remove asset journey's shared portfolio collection
 * WHEN it renders
 * THEN the collection shows the stored 34.8% current weight, the same figure
 * the drift diagnostic and edit form use, not a recomputed 100%.
 */
test("the edit journey shows the stored fixture weight", async ({ page }) => {
  const storyId = await findStory(
    page,
    "Compositions / Edit and remove asset",
    "Edit Details"
  );
  await page.goto(`/iframe.html?id=${encodeURIComponent(storyId)}`);
  await page.waitForLoadState("networkidle");
  const collection = page.locator(".ds-asset-collection");
  await expect(collection).toContainText("34.8%");
  await expect(collection).not.toContainText("100.0%");
  // The asset name keeps a readable width instead of collapsing to "Va...".
  const testInfo = test.info();
  if (testInfo.project.name !== "storybook-mobile") {
    const name = page.locator(".ds-asset-identity__name").first();
    await expect(name).toBeVisible();
    const truncated = await name.evaluate(
      (el) => el.scrollWidth > el.clientWidth
    );
    expect(truncated).toBe(false);
    expect((await name.boundingBox())?.width ?? 0).toBeGreaterThan(200);
  }
});

/**
 * GIVEN an asset editor with an unsaved target weight
 * WHEN the investor opens and dismisses removal, then confirms removal
 * THEN the draft and focus return to the editor on dismissal and the holding
 * disappears from the portfolio on confirmation.
 */
test("removal preserves the edit draft until confirmed", async ({ page }) => {
  await openStory(page, "Compositions / Edit and remove asset", "Edit Details");
  await page.getByRole("button", { name: "Edit VWCE" }).click();
  const editor = page.getByRole("dialog", { name: "Edit VWCE" });
  await editor.getByLabel("Target weight").fill("42");
  const remove = editor.getByRole("button", { name: "Remove asset" });
  await remove.click();
  await expect(
    page.getByRole("heading", { name: "Remove VWCE from this portfolio?" })
  ).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(remove).toBeFocused();
  await expect(editor.getByLabel("Target weight")).toHaveValue("42");
  await remove.click();
  await page
    .getByRole("dialog", { name: "Remove VWCE from this portfolio?" })
    .getByRole("button", { name: "Remove asset", exact: true })
    .click();
  await expect(page.getByText("VWCE removed from the portfolio")).toBeVisible();
  await expect(page.getByRole("button", { name: "Edit VWCE" })).toHaveCount(0);
});

/**
 * GIVEN the Invest proposal's transactions table and the shared holdings
 * tables (Updated result, drift overview)
 * WHEN a desktop viewer reads the asset identity
 * THEN the transactions table keeps its stacked (grid) identity, while the
 * holdings tables show the shared one-line (flex) identity, so holdings
 * table rules never leak into the transactions table.
 */
test.describe("Table asset identity layouts", () => {
  test.beforeEach(({}, testInfo) => {
    test.skip(
      testInfo.project.name === "storybook-mobile",
      "Tables are desktop."
    );
  });

  test("transactions table keeps its stacked asset identity", async ({
    page,
  }) => {
    await openStory(page, INVEST_TITLE, "Proposal add money");
    await expect(
      page
        .locator(".ds-table--transactions .ds-table__asset-identity:visible")
        .first()
    ).toHaveCSS("display", "grid");
  });

  for (const name of ["Updated", "Drift Overview"]) {
    test(`${name} holdings table uses the shared one-line asset identity`, async ({
      page,
    }) => {
      await openStory(page, INVEST_TITLE, name);
      await expect(
        page.locator(".ds-asset-identity:visible").first()
      ).toHaveCSS("display", "flex");
    });
  }
});

test.describe("Invest journey in Strategic allocation", () => {
  /** The kinds of the class and asset rows of the visible list, in document order. */
  async function rowKinds(page: Page, scope: string) {
    return page
      .locator(`${scope} [data-row-kind]:visible`)
      .evaluateAll((nodes) =>
        nodes.map((node) => node.getAttribute("data-row-kind"))
      );
  }

  /**
   * GIVEN the Invest drift step in Strategic allocation
   * WHEN it is shown
   * THEN the strategic chip names the class targets, classes are listed by
   * widest gap with their assets nested right after them, cash is a class
   * row only, and Simple mode still shows no class rows.
   */
  test("drift groups assets under classes sorted by gap", async ({
    page,
  }, testInfo) => {
    const mobileVariant = testInfo.project.name === "storybook-mobile";
    await openInvest(page, "Drift strategic", { mobileVariant });
    await expect(page.getByText("Strategic allocation").first()).toBeVisible();
    await expect(
      page.getByText("Class targets: Equities 65% · Bonds 25% · Cash 10%")
    ).toBeVisible();

    // The shared collection lists classes by widest gap with their assets.
    const collection = page.getByTestId("portfolio-asset-collection");
    await expect(collection).toHaveAttribute("data-surface", "invest-drift");
    const classNames = mobileVariant
      ? collection.locator(".ds-asset-group-card__name:visible")
      : collection.locator(".ds-table__row--group strong:visible");
    await expect(classNames).toHaveText(["Cash", "Bonds", "Equities"]);
    await expect(
      collection.locator(":visible").getByText("30.8% of class").first()
    ).toBeVisible();
    await expect(page.getByText("Cash +25.9 pp")).toBeVisible();
    // The collection judges the class by the same figure as the header.
    await expect(
      collection
        .locator(".ds-table__row--group:visible, .ds-asset-group-card:visible")
        .first()
    ).toContainText("+25.9 pp");

    await openInvest(page, "Drift overview", { mobileVariant });
    await expect(
      page.locator(
        ".ds-table__row--group:visible, .ds-asset-group-card:visible"
      )
    ).toHaveCount(0);
  });

  /**
   * GIVEN the Strategic proposal for adding money
   * WHEN it is shown
   * THEN transactions are grouped by class (class row first, then its
   * assets), untouched assets stay as Hold rows, allocation after has one bar
   * per class, and the class-level drift metric is shown.
   */
  test("proposal groups transactions and allocation by class", async ({
    page,
  }, testInfo) => {
    const mobileVariant = testInfo.project.name === "storybook-mobile";
    await openInvest(page, "Proposal strategic add money", { mobileVariant });
    const transactions = mobileVariant
      ? ".ds-transactions__cards"
      : ".ds-transactions__table";
    const kinds = await rowKinds(page, transactions);
    // Cash is a class-only row, so it never has an asset row after it.
    expect(kinds).toEqual([
      "class",
      "asset",
      "class",
      "asset",
      "asset",
      "asset",
      "class",
    ]);
    const scope = page.locator(`${transactions}:visible`);
    await expect(scope.getByText("Hold").first()).toBeVisible();
    await expect(scope.getByText(/^\+€\d/).first()).toBeVisible();
    await expect(page.getByText("25.9 pp → 22.9 pp").first()).toBeVisible();

    const after = page.getByRole("region", { name: "Allocation after" });
    await expect(after.locator("[data-row-kind='class']")).toHaveCount(3);
    await expect(after).toContainText("from target after");
    await expect(
      page.getByRole("img", { name: /^Equities class: today/ })
    ).toBeVisible();
  });

  /**
   * GIVEN the plan and result steps in Strategic allocation
   * WHEN they are shown
   * THEN "Where you are today" and "Updated quantities" list classes before
   * their assets, with class-level drift in the plan badge and one visible
   * result collection suited to the screen width.
   */
  test("plan and result list classes before assets", async ({
    page,
  }, testInfo) => {
    const mobileVariant = testInfo.project.name === "storybook-mobile";
    await openInvest(page, "Plan strategic", { mobileVariant });
    const today = page.locator(".ds-plan-form__today");
    await expect(today).toContainText("25.9 pp drift");
    await expect(
      today.locator(".ds-asset-group-card:visible").first()
    ).toBeVisible();

    await openInvest(page, "Updated strategic", { mobileVariant });
    const result = mobileVariant ? ".ds-result__cards" : ".ds-result__table";
    await expect(
      page.getByTestId(
        mobileVariant ? "result-asset-table" : "result-asset-cards"
      )
    ).toBeHidden();
    const kinds = await rowKinds(page, result);
    expect(kinds[0]).toBe("class");
    expect(kinds).toContain("asset");
    await expect(
      page.locator(`${result}:visible`).getByText("Cash").first()
    ).toBeVisible();
  });

  /**
   * GIVEN target weights that do not total 100% in Strategic allocation
   * WHEN the proposal step is shown
   * THEN nothing can be approved, the explanation quotes the actual totals,
   * and Edit targets is offered; Simple mode quotes its own total.
   */
  test("blocked proposal states the real totals and offers Edit targets", async ({
    page,
  }, testInfo) => {
    const mobileVariant = testInfo.project.name === "storybook-mobile";
    await openInvest(page, "Proposal blocked strategic", { mobileVariant });
    await expect(
      visibleText(page, "Target weights must total 100%")
    ).toBeVisible();
    await expect(page.getByText(/class targets total 95%/)).toBeVisible();
    await expect(
      page.getByText(/Equities asset shares total 97\.8%/)
    ).toBeVisible();
    await expect(
      page.getByRole("button", { name: "Update portfolio" })
    ).toHaveCount(0);
    const edit = page.getByRole("button", { name: "Edit targets" });
    await expect(edit).toBeVisible();
    await edit.click();
    await expect(edit).toBeVisible();

    await openInvest(page, "Proposal blocked");
    await expect(page.getByText(/Your target weights total 95%/)).toBeVisible();
  });

  /**
   * GIVEN each Strategic step on desktop and phone
   * WHEN it is rendered
   * THEN the page has no accessibility violations or horizontal overflow.
   */
  for (const story of [
    "Drift strategic",
    "Plan strategic",
    "Proposal strategic add money",
    "Proposal strategic rebalance",
    "Updated strategic",
    "Proposal blocked strategic",
  ]) {
    test(`${story.toLowerCase()} passes accessibility checks`, async ({
      page,
    }, testInfo) => {
      await openInvest(page, story, {
        mobileVariant: testInfo.project.name === "storybook-mobile",
      });
      await expectNoHorizontalOverflow(page);
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations).toEqual([]);
    });
  }
});

test.describe("Allocation method and weight editing", () => {
  const SETTINGS = "Compositions / Portfolio settings";
  const OVERVIEW = "Compositions / Portfolio overview";
  const EDIT = "Compositions / Edit and remove asset";

  /** The single overlay that is open: a dialog from 48rem, a drawer below it. */
  async function expectOverlayKind(page: Page, mobile: boolean) {
    await expect(
      page.locator(
        mobile ? ".ds-drawer-popup:visible" : ".ds-dialog-popup:visible"
      )
    ).toHaveCount(1);
    await expect(
      page.locator(
        mobile ? ".ds-dialog-popup:visible" : ".ds-drawer-popup:visible"
      )
    ).toHaveCount(0);
  }

  /**
   * GIVEN Portfolio settings with the Simple method saved
   * WHEN the investor selects Strategic and saves
   * THEN the Set your asset class weights dialog (a drawer on mobile) lists
   * all six classes, and Escape keeps Simple as the saved method.
   */
  test("switching to Strategic opens the class weights dialog", async ({
    page,
  }, testInfo) => {
    const mobile = testInfo.project.name === "storybook-mobile";
    await openStory(page, SETTINGS, "Settings simple");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await page.getByRole("radio", { name: "Strategic" }).click();
    await page.getByRole("button", { name: "Save changes" }).click();
    await expect(
      page.getByRole("heading", { name: "Set your asset class weights" })
    ).toBeVisible();
    await expectOverlayKind(page, mobile);
    for (const name of [
      "Equities",
      "Bonds",
      "Cash",
      "Crypto",
      "Commodities",
      "Other",
    ]) {
      await expect(page.getByLabel(`${name} class weight`)).toBeVisible();
    }
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByRole("radio", { name: "Simple" })).toBeChecked();
  });

  /**
   * GIVEN the class weights dialog with weights totalling 95%
   * WHEN it renders
   * THEN Save is enabled, the total says "Short by 5.0 pp" and a note warns
   * that Invest stays unavailable; editing to 100% clears the note.
   */
  test("unbalanced class weights can be saved with a warning", async ({
    page,
  }) => {
    await openStory(page, SETTINGS, "Set class weights unbalanced");
    const dialog = page.getByRole("dialog");
    await expect(
      dialog.getByRole("button", { name: "Save and switch to Strategic" })
    ).toBeEnabled();
    await expect(dialog.getByText("Short by 5.0 pp")).toBeVisible();
    await expect(dialog.getByRole("status")).toContainText(
      "Invest stays unavailable"
    );
    await dialog.getByLabel("Equities class weight").fill("65");
    await expect(dialog.getByText("Balanced")).toBeVisible();
    await expect(dialog.getByRole("status")).toHaveCount(0);
    // Clear sets every class to 0 without redistributing; Save stays enabled.
    await dialog.getByRole("button", { name: "Clear" }).click();
    await expect(dialog.getByLabel("Cash class weight")).toHaveValue("0");
    await expect(
      dialog.getByRole("button", { name: "Save and switch to Strategic" })
    ).toBeEnabled();
  });

  /**
   * GIVEN the class weights dialog
   * WHEN it is saved
   * THEN the dialog closes and the settings page confirms the save.
   */
  test("saving class weights switches the method", async ({ page }) => {
    await openStory(page, SETTINGS, "Set class weights");
    await page
      .getByRole("button", { name: "Save and switch to Strategic" })
      .click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByText("Portfolio settings saved")).toBeVisible();
    await expect(page.getByRole("radio", { name: "Strategic" })).toBeChecked();
  });

  /**
   * GIVEN Strategic is the saved method
   * WHEN Portfolio settings render
   * THEN there are no per-class drift bands, one Portfolio-wide Drift band, and
   * a note with a Go to Portfolio link says weights are edited there.
   */
  test("strategic settings point to the Portfolio page", async ({ page }) => {
    await openStory(page, SETTINGS, "Settings strategic");
    await expect(page.getByLabel("Drift band")).toHaveCount(1);
    await expect(
      page.getByText("edited from the Portfolio page", { exact: false })
    ).toBeVisible();
    await expect(
      page.getByRole("button", { name: "Go to Portfolio" })
    ).toBeVisible();
    await expect(
      page.getByRole("heading", { name: "Strategic allocation" })
    ).toHaveCount(0);
  });

  /**
   * GIVEN the Strategic Portfolio overview
   * WHEN it renders
   * THEN the table's own Simple / Strategic switch is hidden, classes are
   * grouped, and portfolio settings is available in workspace navigation.
   */
  test("product compositions hide the table mode toggle", async ({
    page,
  }, testInfo) => {
    await openStory(page, OVERVIEW, "Portfolio overview strategic");
    await expect(page.getByRole("radio", { name: "Strategic" })).toHaveCount(0);
    await expect(page.getByRole("group", { name: "Table mode" })).toHaveCount(
      0
    );
    const settingsLink = page
      .getByRole("navigation", { name: "Portfolio navigation" })
      .getByRole("link", { name: "Portfolio settings" });
    if (testInfo.project.name === "storybook-mobile") {
      await page.getByRole("button", { name: "Open navigation menu" }).click();
      await expect(settingsLink).toBeVisible();
      await page.keyboard.press("Escape");
      await page.getByRole("button", { name: "Table options" }).click();
      await expect(page.getByRole("radio", { name: "Strategic" })).toHaveCount(
        0
      );
      await page.keyboard.press("Escape");
    } else {
      await expect(settingsLink).toBeVisible();
    }
    await openStory(page, OVERVIEW, "Populated");
    await expect(page.getByRole("radio", { name: "Strategic" })).toHaveCount(0);
  });

  /**
   * GIVEN the Strategic Portfolio overview
   * WHEN the investor activates Edit Equities
   * THEN the Edit Equities dialog opens with a class weight field and
   * read-only asset shares, Save is enabled with a warning when the total
   * misses 100%, and Escape closes it.
   */
  test("class edit icon opens the class dialog", async ({ page }, testInfo) => {
    const mobile = testInfo.project.name === "storybook-mobile";
    await openStory(page, OVERVIEW, "Portfolio overview strategic");
    await page.getByRole("button", { name: "Edit Equities" }).click();
    await expect(
      page.getByRole("heading", { name: "Edit Equities" })
    ).toBeVisible();
    await expectOverlayKind(page, mobile);
    const dialog = page.getByRole("dialog");
    await dialog.getByLabel("Equities class weight").fill("55");
    await expect(dialog.getByText("Short by 10.0 pp")).toBeVisible();
    await expect(
      dialog.getByRole("button", { name: "Save", exact: true })
    ).toBeEnabled();
    await expect(dialog.getByText("VWCE").first()).toBeVisible();
    await expect(dialog.locator("input")).toHaveCount(1);
    await dialog.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    // The table shows the stated class target as entered.
    await expect(page.locator("body")).toContainText("55.0%");
  });

  /**
   * GIVEN the Edit Equities dialog story
   * WHEN it is open
   * THEN it has no axe violations and Escape returns focus to the page.
   */
  test("class dialog is accessible and dismisses with Escape", async ({
    page,
  }) => {
    await openStory(page, OVERVIEW, "Edit class dialog");
    await expect(page.getByRole("dialog")).toBeVisible();
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
  });

  /**
   * GIVEN the asset edit dialog in Strategic mode
   * WHEN it opens
   * THEN it shows Share of Equities with each sibling's share and the resulting
   * weight in portfolio; an unbalanced share warns but Save stays enabled.
   */
  test("strategic asset edit shows share and derived weight", async ({
    page,
  }, testInfo) => {
    const mobile = testInfo.project.name === "storybook-mobile";
    await openStory(page, EDIT, "Edit asset strategic");
    await expectOverlayKind(page, mobile);
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByLabel("Share of Equities")).toHaveValue("46.2");
    await expect(dialog.getByText("= 30.0% of portfolio")).toBeVisible();
    await expect(dialog.getByText("Balanced")).toBeVisible();
    await expect(dialog.getByLabel("Target weight")).toHaveCount(0);
    await dialog.getByLabel("Share of Equities").fill("50");
    await expect(dialog.getByText("= 32.5% of portfolio")).toBeVisible();
    await expect(dialog.getByText("Over by 3.8 pp")).toBeVisible();
    await expect(dialog.getByRole("status")).toContainText("Equities shares");
    await expect(
      dialog.getByRole("button", { name: "Save changes" })
    ).toBeEnabled();
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
  });

  /**
   * GIVEN the asset edit dialog in Simple mode
   * WHEN it opens
   * THEN it keeps the single absolute Target weight field and has no share section.
   */
  test("simple asset edit keeps the absolute target weight", async ({
    page,
  }) => {
    await openStory(page, EDIT, "Edit asset simple");
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByLabel("Target weight")).toHaveValue("30");
    await expect(dialog.getByText("Share of Equities")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
  });

  /**
   * GIVEN the class weights dialog story
   * WHEN it is open
   * THEN axe finds no accessibility violations.
   */
  test("class weights dialog has no axe violations", async ({ page }) => {
    await openStory(page, SETTINGS, "Set class weights");
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });

  /**
   * GIVEN the class weights dialog, the Edit Equities dialog and the Strategic
   * asset edit dialog
   * WHEN the investor types a weight that is not a number from 0 to 100
   * THEN the field is marked invalid and described by a visible "Enter a number
   * from 0 to 100" message, the value is kept as typed rather than clamped, and
   * Save stays enabled.
   */
  test("out-of-range weights are flagged, not silently clamped", async ({
    page,
  }) => {
    const message = "Enter a number from 0 to 100";
    await openStory(page, SETTINGS, "Set class weights");
    let dialog = page.getByRole("dialog");
    let field = dialog.getByLabel("Equities class weight");
    await field.fill("250");
    await expect(field).toHaveValue("250");
    await expect(field).toHaveAttribute("aria-invalid", "true");
    await expect(dialog.getByText(message)).toBeVisible();
    // The unit chip follows the error in the description.
    await expect(field).toHaveAccessibleDescription(`${message} %`);
    await expect(
      dialog.getByRole("button", { name: "Save and switch to Strategic" })
    ).toBeEnabled();
    await field.fill("60");
    await expect(field).not.toHaveAttribute("aria-invalid", "true");
    await expect(dialog.getByText(message)).toHaveCount(0);

    await openStory(page, OVERVIEW, "Edit class dialog");
    dialog = page.getByRole("dialog");
    field = dialog.getByLabel("Equities class weight");
    await field.fill("abc");
    await expect(field).toHaveValue("abc");
    await expect(field).toHaveAttribute("aria-invalid", "true");
    await expect(dialog.getByText(message)).toBeVisible();
    await expect(
      dialog.getByRole("button", { name: "Save", exact: true })
    ).toBeEnabled();

    await openStory(page, EDIT, "Edit asset strategic");
    dialog = page.getByRole("dialog");
    field = dialog.getByLabel("Share of Equities");
    await field.fill("-5");
    await expect(field).toHaveValue("-5");
    await expect(field).toHaveAttribute("aria-invalid", "true");
    await expect(dialog.getByText(message)).toBeVisible();
    await expect(
      dialog.getByRole("button", { name: "Save changes" })
    ).toBeEnabled();
  });

  /**
   * GIVEN the Strategic Portfolio overview and Portfolio settings
   * WHEN the investor opens the Edit Equities dialog and the class weights
   * dialog and dismisses each with Escape
   * THEN focus returns to the element that opened it: the Edit Equities icon
   * and the Save changes button.
   */
  test("class dialogs return focus to the element that opened them", async ({
    page,
  }) => {
    await openStory(page, OVERVIEW, "Portfolio overview strategic");
    const edit = page.getByRole("button", { name: "Edit Equities" });
    await edit.click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(edit).toBeFocused();

    await openStory(page, SETTINGS, "Settings simple");
    await page.getByRole("radio", { name: "Strategic" }).click();
    const save = page.getByRole("button", { name: "Save changes" });
    await save.click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(save).toBeFocused();
  });

  /**
   * GIVEN the Strategic Portfolio overview on a phone
   * WHEN the class edit icon, the group collapse toggle and the Table options
   * trigger render
   * THEN each has a hit area of at least 44px.
   */
  test("phone class and table controls have 44px hit areas", async ({
    page,
  }, testInfo) => {
    test.skip(testInfo.project.name !== "storybook-mobile", "Phone only.");
    await openStory(page, OVERVIEW, "Portfolio overview strategic");
    for (const name of [
      "Edit Equities",
      "Collapse Equities",
      "Table options",
    ]) {
      const box = await page
        .getByRole("button", { name })
        .first()
        .boundingBox();
      expect(box?.height ?? 0, `${name} height`).toBeGreaterThanOrEqual(43.5);
      if (name === "Edit Equities") {
        expect(box?.width ?? 0, `${name} width`).toBeGreaterThanOrEqual(43.5);
      }
    }
  });
});

/**
 * GIVEN the Portfolio overview at exactly 768px and at 767px wide
 * WHEN it renders
 * THEN at 768px only the desktop layout shows (header Add asset and Invest, no
 * floating menu, the table, a dialog for edits) and at 767px only the phone
 * layout shows (floating menu, no header actions, cards).
 */
test("phone and desktop layouts never overlap at the 48rem boundary", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name === "storybook-mobile", "Desktop project.");
  await page.setViewportSize({ width: 768, height: 1024 });
  await openStory(page, "Compositions / Portfolio overview", "Populated");
  const header = page.locator(".ds-page-header");
  await expect(header.getByRole("button", { name: "Add asset" })).toBeVisible();
  await expect(header.getByRole("button", { name: "Invest" })).toBeVisible();
  await expect(pageActionsButton(page)).toBeHidden();
  await expect(page.locator(".ds-asset-collection__table")).toBeVisible();
  await expect(page.locator(".ds-asset-collection__cards")).toHaveCount(0);
  await page
    .getByRole("button", { name: /^Edit / })
    .first()
    .click();
  await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(1);
  await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(0);

  await page.setViewportSize({ width: 767, height: 1024 });
  await openStory(page, "Compositions / Portfolio overview", "Populated");
  await expect(pageActionsButton(page)).toBeVisible();
  await expect(
    page.locator(".ds-page-header").getByRole("button", { name: "Add asset" })
  ).toBeHidden();
  await expect(page.locator(".ds-asset-collection__cards")).toBeVisible();
  await expect(page.locator(".ds-asset-collection__table")).toHaveCount(0);
});

/** Asserts that no matched element has its text clipped by its own box. */
async function expectTextNotClipped(locator: Locator) {
  const count = await locator.count();
  expect(count).toBeGreaterThan(0);
  for (let i = 0; i < count; i += 1) {
    const clipped = await locator
      .nth(i)
      .evaluate((node) => node.scrollWidth > node.clientWidth + 1);
    expect(clipped).toBe(false);
  }
}

const NARROW_WIDTHS = [360, 390];

/**
 * GIVEN the mobile Edit asset stories (Strategic, Simple, Details) and the
 * mobile Strategic Invest proposal stories
 * WHEN they render at 360 and 390 pixels wide
 * THEN the page does not scroll horizontally, the Strategic share editor's
 * heading, input and rows are not clipped, and the nested transaction cards'
 * text is not clipped.
 */
test("mobile edit and proposal stories fit narrow phones without clipping", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name !== "storybook-mobile", "Mobile only.");
  const stories: [string, string][] = [
    ["Compositions / Edit and remove asset", "Edit Asset Strategic Mobile"],
    ["Compositions / Edit and remove asset", "Edit Asset Simple Mobile"],
    ["Compositions / Edit and remove asset", "Edit Details Mobile"],
    ["Compositions / Invest", "Proposal Strategic Add Money Mobile"],
    ["Compositions / Invest", "Proposal Strategic Rebalance Mobile"],
    ["Compositions / Invest", "Proposal Blocked Strategic Mobile"],
  ];
  for (const width of NARROW_WIDTHS) {
    await page.setViewportSize({ width, height: 844 });
    for (const [title, name] of stories) {
      await openStory(page, title, name);
      await expectNoHorizontalOverflow(page);
      const section = page.locator(".ds-weight-section");
      if (await section.count()) {
        await expectTextNotClipped(
          section.locator(
            ".ds-weight-section__head h3, .ds-weight-section__head > div > span, .ds-weight-list__change, .ds-weight-list__absolute"
          )
        );
        const input = section.locator(".ds-input-with-suffix").first();
        const box = await input.boundingBox();
        expect(box!.width).toBeGreaterThan(width * 0.6);
      }
      const nested = page.locator(".ds-transaction-card--nested");
      if (await nested.count()) {
        await expectTextNotClipped(
          nested.locator(
            ".ds-transaction-card__subtitle, .ds-transaction-card__amount, .ds-transaction-card__meta"
          )
        );
      }
    }
  }
});

/**
 * GIVEN the Portfolio overview, Edit asset and Invest compositions at the
 * 768 and 820 pixel widths just above the desktop breakpoint
 * WHEN they render
 * THEN the page itself never scrolls horizontally (wide tables scroll inside
 * their own wrapper) and metric card values are not clipped.
 */
test("tablet widths never scroll the page horizontally", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name !== "storybook-mobile", "One project only.");
  const stories: [string, string][] = [
    ["Compositions / Portfolio overview", "Populated"],
    ["Compositions / Portfolio overview", "Portfolio overview Strategic"],
    ["Compositions / Edit and remove asset", "Edit Details"],
    ["Compositions / Invest", "Proposal Strategic Add Money"],
    ["Compositions / Invest", "Drift Overview"],
  ];
  for (const width of [768, 820]) {
    await page.setViewportSize({ width, height: 1024 });
    for (const [title, name] of stories) {
      await openStory(page, title, name);
      await expectNoHorizontalOverflow(page);
      const values = page.locator(".ds-metric-card__value");
      if (await values.count()) await expectTextNotClipped(values);
    }
  }
});

/**
 * Holdings surfaces that must render the one shared PortfolioAssetCollection,
 * with the mode each fixes.
 */
const COLLECTION_SURFACES: {
  title: string;
  name: string;
  mode: "simple" | "strategic";
  /** True for the narrow aside that always shows cards, never the table. */
  cardsOnly?: boolean;
}[] = [
  {
    title: INVEST_TITLE,
    name: "Plan Add Money",
    mode: "simple",
    cardsOnly: true,
  },
  {
    title: INVEST_TITLE,
    name: "Plan Strategic",
    mode: "strategic",
    cardsOnly: true,
  },
  { title: INVEST_TITLE, name: "Drift Overview", mode: "simple" },
  {
    title: INVEST_TITLE,
    name: "Drift Strategic",
    mode: "strategic",
  },
  {
    title: "Compositions / Portfolio overview",
    name: "Populated",
    mode: "simple",
  },
  {
    title: "Compositions / Portfolio overview",
    name: "Portfolio Overview Strategic",
    mode: "strategic",
  },
  {
    title: "Compositions / Edit and remove asset",
    name: "Edit Details",
    mode: "simple",
  },
  {
    title: "Compositions / Edit and remove asset",
    name: "Edit Asset Strategic",
    mode: "strategic",
  },
  { title: "Patterns / Portfolio", name: "Assets", mode: "simple" },
  {
    title: "Patterns / Portfolio",
    name: "Assets Strategic",
    mode: "strategic",
  },
];

test.describe("Holdings surfaces share one asset collection", () => {
  for (const surface of COLLECTION_SURFACES) {
    /**
     * GIVEN a story that shows portfolio holdings in a fixed allocation mode
     * WHEN it renders on desktop or on a phone
     * THEN it shows the shared PortfolioAssetCollection: only the shared table
     * (desktop) or only the shared cards (phone), with class group rows or
     * cards in Strategic mode and none in Simple mode.
     */
    test(`${surface.title} / ${surface.name} uses the shared collection (${surface.mode})`, async ({
      page,
    }, testInfo) => {
      const mobile = testInfo.project.name === "storybook-mobile";
      await openStory(page, surface.title, surface.name);
      const collection = page.getByTestId("portfolio-asset-collection").first();
      await expect(collection).toBeVisible();
      await expect(collection).toHaveAttribute("data-mode", surface.mode);
      const strategic = surface.mode === "strategic";
      const cards = mobile || surface.cardsOnly === true;
      // The scope, asset rows and class rows differ by layout only.
      const layout = cards
        ? {
            scope: collection.getByTestId("portfolio-asset-cards"),
            other: collection.getByTestId("portfolio-asset-table"),
            asset: ".ds-asset-card:visible",
            group: ".ds-asset-group-card",
          }
        : {
            scope: collection.getByTestId("portfolio-asset-table"),
            other: collection.getByTestId("portfolio-asset-cards"),
            asset: ".ds-table__row--asset",
            group: ".ds-table__row--group",
          };
      await expect(layout.scope).toBeVisible();
      await expect(layout.other).toHaveCount(0);
      if (!cards) await expect(layout.scope).toHaveClass(/ds-table--assets/);
      await expect(layout.scope.locator(layout.asset).first()).toBeVisible();
      // Class groups exist in Strategic mode only.
      const groups = layout.scope.locator(layout.group);
      if (strategic) await expect(groups.first()).toBeVisible();
      else await expect(groups).toHaveCount(0);
    });
  }

  /**
   * GIVEN the Invest result in Simple and Strategic allocation
   * WHEN it renders on desktop or on a phone
   * THEN its quantities reuse the shared asset identity (name and ticker
   * chip), asset row and class group row styling, or the shared asset and
   * class group cards, and keep the Before, After and Change columns.
   */
  for (const name of ["Updated", "Updated Strategic"]) {
    test(`Invest result ${name} reuses the shared asset pieces`, async ({
      page,
    }, testInfo) => {
      const mobile = testInfo.project.name === "storybook-mobile";
      const strategic = name === "Updated Strategic";
      await openStory(page, INVEST_TITLE, name);
      const layout = mobile
        ? {
            scope: page.getByTestId("result-asset-cards"),
            asset: ".ds-asset-card",
            group: ".ds-asset-group-card",
          }
        : {
            scope: page.getByTestId("result-asset-table"),
            asset: ".ds-table__row--asset",
            group: ".ds-table__row--group",
          };
      await expect(layout.scope).toBeVisible();
      await expect(layout.scope.locator(layout.asset).first()).toBeVisible();
      if (strategic) {
        await expect(layout.scope.locator(layout.group).first()).toBeVisible();
      }
      if (!mobile) {
        // A change view keeps its quantity columns beside the shared identity.
        for (const column of ["Before", "After", "Change"]) {
          await expect(
            layout.scope.getByRole("columnheader", { name: column })
          ).toBeVisible();
        }
        await expect(
          layout.scope
            .locator(".ds-asset-identity .ds-asset-ticker-chip")
            .first()
        ).toBeVisible();
      }
    });
  }
});

/** One non-empty text a live status showed, and which status node showed it. */
type StatusEntry = { text: string; nodeIndex: number };

/**
 * Starts logging every text the page's statuses show from now on, so that a
 * short-lived announcement cannot be missed between two assertions.
 */
async function recordStatusTexts(page: Page) {
  await page.evaluate(() => {
    const log: StatusEntry[] = [];
    const nodes: Element[] = [];
    (window as unknown as { statusLog: StatusEntry[] }).statusLog = log;
    new MutationObserver(() => {
      for (const status of document.querySelectorAll('[role="status"]')) {
        const text = status.textContent?.trim();
        if (!text) continue;
        if (!nodes.includes(status)) nodes.push(status);
        const nodeIndex = nodes.indexOf(status);
        const last = log.filter((entry) => entry.nodeIndex === nodeIndex).pop();
        if (last?.text !== text) log.push({ text, nodeIndex });
      }
    }).observe(document.body, {
      childList: true,
      characterData: true,
      subtree: true,
    });
  });
}

/** What the statuses have shown since {@link recordStatusTexts}. */
function statusLog(page: Page): Promise<StatusEntry[]> {
  return page.evaluate(
    () => (window as unknown as { statusLog: StatusEntry[] }).statusLog
  );
}

/** Walks from the drift view to the plan step and continues with an amount. */
async function continueWithAmount(
  page: Page,
  isMobile: boolean,
  amount: number
) {
  await openInvest(page, "Drift overview", { mobileVariant: isMobile });
  await page
    .getByRole("group", { name: "Investment paths" })
    .locator("visible=true")
    .getByRole("button", { name: "Add money" })
    .click();
  await page.getByLabel("Amount to invest").fill(String(amount));
  await recordStatusTexts(page);
  await page.getByRole("button", { name: "Continue" }).click();
}

/** Runs the WCAG rules on a component story, which is not a whole page. */
async function expectNoComponentViolations(page: Page) {
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
    .analyze();
  expect(results.violations).toEqual([]);
}

test.describe("accessibility cues and announcements", () => {
  /**
   * GIVEN listings whose drift is over, under and on target
   * WHEN they render
   * THEN every drift badge carries one decorative icon matching its status:
   * up when over target, down when under, a check when on target.
   */
  test("drift badges show an icon for their status", async ({ page }) => {
    const iconClassByStatus: Record<string, RegExp> = {
      "Over target": /lucide-arrow-up\b/,
      "Under target": /lucide-arrow-down\b/,
      "On target": /lucide-check\b/,
    };
    const seen = new Set<string>();
    for (const [title, name] of [
      ["Compositions / Portfolio overview", "Populated"],
      ["Compositions / Invest", "Drift Strategic"],
    ]) {
      await openStory(page, title, name);
      const badges = page.locator(".ds-drift-badge:visible");
      await expect(badges.first()).toBeVisible();
      const cues = await badges.evaluateAll((elements) =>
        elements.map((badge) => ({
          status: badge.getAttribute("title") ?? "",
          icons: [...badge.querySelectorAll('svg[aria-hidden="true"]')].map(
            (icon) => icon.getAttribute("class") ?? ""
          ),
        }))
      );
      for (const { status, icons } of cues) {
        seen.add(status);
        expect(icons).toHaveLength(1);
        expect(icons[0]).toMatch(iconClassByStatus[status]);
      }
    }
    expect([...seen].sort()).toEqual(Object.keys(iconClassByStatus).sort());
  });

  /**
   * GIVEN the setup wizard on its asset step
   * WHEN the investor searches for a match and then for nothing
   * THEN a status announces the number of results each time.
   */
  test("setup asset search announces its result count", async ({ page }) => {
    await openStory(page, "Compositions / Portfolio overview", "First use");
    const wizard = setupWizard(page);
    await wizard
      .getByRole("textbox", { name: "Portfolio name" })
      .fill("Starter");
    await wizard.getByRole("button", { name: "Continue" }).click();
    const status = wizard.getByRole("status");
    await expect(status).toHaveText("");

    const search = wizard.getByRole("searchbox", { name: "Search an asset" });
    await search.fill("agg");
    await expect(status).toHaveText("1 result");
    await search.fill("zzzz");
    await expect(status).toHaveText("0 results");
  });

  /**
   * GIVEN the Add asset search showing its results
   * WHEN the investor clears the search and types again
   * THEN the same status node goes empty and announces the count again;
   * AND GIVEN a search with no matching assets
   * THEN the status reads 0 results and suggests another search.
   */
  test("add asset search announces its result count", async ({ page }) => {
    const status = page
      .getByRole("region", { name: "Search assets" })
      .getByRole("status");
    const search = page.getByRole("textbox", {
      name: "Search by name or ticker",
    });

    await openStory(page, "Compositions / Add asset", "Search results");
    await expect(status).toHaveText("4 results");
    const statusNode = await status.elementHandle();
    await search.fill("");
    await expect(status).toHaveText("");
    await search.fill("VW");
    await expect(status).toHaveText("1 result");
    expect(
      await status.evaluate(
        (element, previous) => element === previous,
        statusNode
      )
    ).toBe(true);

    await search.fill("no matching asset");
    await expect(status).toHaveText("0 results");
    await expect(page.getByText("No assets found")).toBeVisible();
    await search.fill("VIG");
    await expect(status).toHaveText("1 result");
    await expect(page.getByRole("button", { name: /VIG/ })).toBeVisible();
    await expect(page.getByRole("button", { name: /VWCE/ })).toHaveCount(0);

    await openStory(page, "Compositions / Add asset", "Empty result");
    await expect(status).toHaveText("0 results");
  });

  /**
   * GIVEN an asset search that failed with a query entered
   * WHEN the investor retries
   * THEN the query is retained, focus returns to search, and matching results
   * are shown.
   */
  test("retrying an asset search preserves the query", async ({ page }) => {
    await openStory(page, "Compositions / Add asset", "Search error");
    const search = page.getByRole("textbox", {
      name: "Search by name or ticker",
    });
    await expect(search).toHaveValue("VW");
    await page.getByRole("button", { name: "Retry search" }).click();
    await expect(search).toHaveValue("VW");
    await expect(search).toBeFocused();
    await expect(page.getByRole("button", { name: /VWCE/ })).toBeVisible();
    await expect(page.getByText("Search could not be completed")).toHaveCount(
      0
    );
  });

  /**
   * GIVEN the Add asset search while it is still running
   * WHEN it is shown
   * THEN its one status says that assets are being searched.
   */
  test("add asset search announces that it is searching", async ({ page }) => {
    await openStory(page, "Compositions / Add asset", "Search loading");
    await expect(
      page.getByRole("region", { name: "Search assets" }).getByRole("status")
    ).toHaveText("Searching assets");
  });

  /**
   * GIVEN the Invest plan with an amount
   * WHEN the investor continues to the proposal
   * THEN one status node announces the calculation and then that the proposal
   * is ready, without being replaced in between.
   */
  test("one status announces the proposal from loading to ready", async ({
    page,
  }, testInfo) => {
    await continueWithAmount(
      page,
      testInfo.project.name === "storybook-mobile",
      750
    );

    await expect
      .poll(async () => (await statusLog(page)).map((entry) => entry.text))
      .toEqual(["Calculating your proposal", "Proposal ready"]);
    const [loading, ready] = await statusLog(page);
    expect(ready.nodeIndex).toBe(loading.nodeIndex);
    await expect(page.getByRole("status")).toHaveCount(1);
  });

  /**
   * GIVEN the Invest plan with an amount too small for a whole unit
   * WHEN the investor continues to the proposal
   * THEN the status node that announced the calculation announces the outcome,
   * which is shown as a heading in a note rather than in a second live region.
   */
  test("the proposal status announces an outcome with nothing to approve", async ({
    page,
  }, testInfo) => {
    const title = "Your amount is too small for whole units";
    await continueWithAmount(
      page,
      testInfo.project.name === "storybook-mobile",
      priceTooHighPlan.amount
    );

    await expect
      .poll(async () => (await statusLog(page)).map((entry) => entry.text))
      .toEqual(["Calculating your proposal", title]);
    const [loading, outcome] = await statusLog(page);
    expect(outcome.nodeIndex).toBe(loading.nodeIndex);
    await expect(page.getByRole("status")).toHaveCount(1);
    await expect(page.getByRole("heading", { name: title })).toBeVisible();
    await expect(
      page.getByRole("note").filter({ hasText: title })
    ).toBeVisible();
  });

  /**
   * GIVEN the setup wizard's weight step, a percentage field with a description
   * WHEN an invalid weight is typed
   * THEN the input is described by its unit, its description and its error.
   */
  test("a suffixed field is described by its unit and messages", async ({
    page,
  }) => {
    await openStory(page, "Compositions / Portfolio overview", "First use");
    const wizard = setupWizard(page);
    await wizard
      .getByRole("textbox", { name: "Portfolio name" })
      .fill("Starter");
    await wizard.getByRole("button", { name: "Continue" }).click();
    await wizard
      .getByRole("searchbox", { name: "Search an asset" })
      .fill("agg");
    await wizard.getByRole("button", { name: /AGGH/ }).click();
    await wizard.getByRole("button", { name: "Continue" }).click();

    const weight = wizard.getByRole("textbox", { name: "Target weight" });
    await weight.fill("60");
    await expect(weight).toHaveAttribute("aria-invalid", "true");
    await expect(weight).toHaveAccessibleDescription(/%/);
    await expect(weight).toHaveAccessibleDescription(
      /Share of the whole portfolio you want this asset to be\./
    );
    await expect(weight).toHaveAccessibleDescription(
      /Weights must total 100%\. Right now: 60\.0%\./
    );
  });

  /**
   * GIVEN the class weights dialog, whose inputs describe their own errors
   * WHEN a class weight is not a number
   * THEN the input is described by both its error and its unit.
   */
  test("a suffixed field keeps the caller's description", async ({ page }) => {
    await openStory(
      page,
      "Compositions / Portfolio settings",
      "Set class weights unbalanced"
    );
    const weight = page.getByRole("dialog").getByLabel("Equities class weight");
    await expect(weight).toHaveAccessibleDescription("%");
    await weight.fill("abc");
    await expect(weight).toHaveAccessibleDescription(
      /Enter a number from 0 to 100.*%/
    );
  });

  /**
   * GIVEN the top navigation with "My portfolios" as the current page
   * WHEN the investor reads the links, inline on desktop and in the menu on
   * phones
   * THEN only that link is marked as the current page.
   */
  test("top navigation marks the current page", async ({ page }, testInfo) => {
    await openStory(page, "Patterns / Portfolio", "My portfolios empty");
    const isMobile = testInfo.project.name === "storybook-mobile";
    if (isMobile) {
      await page.getByRole("button", { name: "Open navigation menu" }).click();
    }
    const navigation = page.getByRole("navigation", {
      name: isMobile ? "Mobile navigation" : "Primary navigation",
    });
    await expect(
      navigation.getByRole("link", { name: "My portfolios" })
    ).toHaveAttribute("aria-current", "page");
    await expect(navigation.locator("[aria-current]")).toHaveCount(1);
  });

  /**
   * GIVEN the segmented control stories
   * WHEN they render with a selection
   * THEN the selected option, and no other, carries an inset bottom bar.
   */
  test("segmented controls mark the selection with a bar", async ({ page }) => {
    for (const name of ["Segmented Controls", "Segmented Control Block"]) {
      await openStory(page, "UI / Primitives", name);
      const group = page.getByRole("radiogroup").first();
      const options = group.locator(".ds-segmented-control__option");
      const selected = options.filter({
        has: page.getByRole("radio", { checked: true }),
      });
      await expect(selected).toHaveCSS("box-shadow", /inset/);
      const unchecked = options.filter({
        has: page.getByRole("radio", { checked: false }),
      });
      await expect(unchecked.first()).toBeVisible();
      for (const option of await unchecked.all()) {
        await expect(option).toHaveCSS("box-shadow", "none");
      }
    }
  });

  /**
   * GIVEN the ready and loading performance chart stories
   * WHEN they render and the investor changes the range of the ready chart
   * THEN the ready chart names its graphic after the chosen range and lists its
   * classes in a legend and in the data table, the loading story has a status
   * with the loading text, and neither has accessibility violations or
   * horizontal overflow.
   */
  test("performance chart is readable without its colours", async ({
    page,
  }) => {
    await openStory(page, "Patterns / Portfolio", "Chart ready");
    const classes = ["Equities", "Bonds", "Cash", "Crypto"];
    await expect(
      page.getByRole("list", { name: "Asset classes" }).getByRole("listitem")
    ).toHaveText(classes);
    await expect(page.getByRole("table").getByRole("columnheader")).toHaveText([
      "Period",
      ...classes,
      "Total value",
    ]);
    await expect(
      page.locator('svg[aria-label="Portfolio performance chart for 1Y"]')
    ).toBeVisible();
    await page.getByRole("radio", { name: "3Y" }).click();
    await expect(
      page.locator('svg[aria-label="Portfolio performance chart for 3Y"]')
    ).toBeVisible();
    await expectNoHorizontalOverflow(page);
    await expectNoComponentViolations(page);

    await openStory(page, "Patterns / Portfolio", "Chart loading");
    await expect(page.getByRole("status")).toHaveText("Loading chart");
    await expectNoHorizontalOverflow(page);
    await expectNoComponentViolations(page);
  });
});

/** Computed value of one CSS property, optionally of a pseudo-element. */
function styleOf(
  locator: Locator,
  property: "animation-name" | "transition-property" | "font-size",
  pseudoElement?: "::after"
) {
  return locator.evaluate(
    (node, [name, pseudo]) =>
      getComputedStyle(node, pseudo || null).getPropertyValue(name!),
    [property, pseudoElement ?? ""]
  );
}

test.describe("motion preferences", () => {
  /**
   * GIVEN a loading skeleton and a switch
   * WHEN the reader has not asked for reduced motion, and then has
   * THEN the skeleton stops pulsing and the switch thumb stops sliding, while
   * colour transitions and the switch state change keep working.
   */
  test("reduced motion stills the skeleton and switch but keeps colour changes", async ({
    page,
  }) => {
    await openStory(page, "UI / Primitives", "Feedback");
    const skeleton = page.locator(".ds-skeleton").first();
    expect(await styleOf(skeleton, "animation-name")).toBe("ds-pulse");
    await page.emulateMedia({ reducedMotion: "reduce" });
    expect(await styleOf(skeleton, "animation-name")).toBe("none");

    await page.emulateMedia({ reducedMotion: "no-preference" });
    await openStory(page, "UI / Primitives", "Form states");
    const toggle = page.getByRole("switch", { name: "Enable alerts" });
    expect(await styleOf(toggle, "transition-property", "::after")).toBe(
      "transform"
    );
    await page.emulateMedia({ reducedMotion: "reduce" });
    expect(await styleOf(toggle, "transition-property", "::after")).toBe(
      "none"
    );

    const checked = await toggle.getAttribute("aria-checked");
    await toggle.click();
    await expect(toggle).not.toHaveAttribute("aria-checked", checked!);
    await openStory(page, "UI / Primitives", "Button states");
    expect(
      await styleOf(page.locator(".ds-button").first(), "transition-property")
    ).toContain("background-color");
  });

  /**
   * GIVEN the expandable rows and cards of a Strategic proposal and holdings
   * WHEN the reader asks for reduced motion
   * THEN their chevrons turn without a transition.
   */
  test("reduced motion turns disclosure chevrons without animating", async ({
    page,
  }, testInfo) => {
    const isMobile = testInfo.project.name === "storybook-mobile";
    await page.emulateMedia({ reducedMotion: "reduce" });
    await openStory(
      page,
      "Compositions / Invest",
      isMobile ? "Proposal add money mobile" : "Proposal add money"
    );
    const transaction = page
      .locator(".ds-transaction-toggle svg")
      .locator("visible=true")
      .first();
    await expect(transaction).toBeVisible();
    expect(await styleOf(transaction, "transition-property")).toBe("none");

    await openStory(
      page,
      "Compositions / Portfolio overview",
      isMobile
        ? "Portfolio overview strategic mobile"
        : "Portfolio overview strategic"
    );
    const group = page
      .locator(
        isMobile ? ".ds-asset-group-card__toggle svg" : ".ds-table__toggle svg"
      )
      .first();
    await expect(group).toBeVisible();
    expect(await styleOf(group, "transition-property")).toBe("none");
  });
});

test.describe("layout width", () => {
  /**
   * GIVEN a desktop holdings table wider than its wrapper, with screen-reader
   * text inside its cells
   * WHEN the page is measured and the table is then scrolled to its end
   * THEN only the table wrapper scrolls sideways, never the page, and the
   * wrapper's hidden-columns flag follows its scroll position.
   */
  // Both journeys use the overview table, which overflows at a narrow desktop width.
  for (const [title, name] of [
    ["Compositions / Edit and remove asset", "Edit details"],
    ["Compositions / Portfolio overview", "Populated"],
  ] as const) {
    test(`holdings table never scrolls the page sideways: ${name}`, async ({
      page,
    }, testInfo) => {
      test.skip(
        testInfo.project.name === "storybook-mobile",
        "Desktop only: phones show cards."
      );
      await page.setViewportSize({ width: 800, height: 720 });
      await openStory(page, title, name);
      const wrap = page.locator(".ds-table-wrap").first();
      await expect(wrap).toBeVisible();
      expect(
        await page.evaluate(
          () =>
            document.documentElement.scrollWidth -
            document.documentElement.clientWidth
        )
      ).toBeLessThanOrEqual(0);

      // The scroll range comes from the table alone, not from hidden text.
      expect(
        await wrap.evaluate((node) => {
          const table = node.querySelector("table")!;
          return (
            node.scrollWidth - Math.max(table.offsetWidth, node.clientWidth)
          );
        })
      ).toBeLessThanOrEqual(1);
      await expect(wrap).toHaveAttribute("data-overflow-end", "true");
      await wrap.evaluate((node) => (node.scrollLeft = node.scrollWidth));
      await expect(wrap).not.toHaveAttribute("data-overflow-end", "true");
    });
  }

  /**
   * GIVEN a 320px phone and a Portfolio with a long name
   * WHEN the top bar renders the brand, portfolio selector, avatar and menu
   * THEN every item stays inside the bar's gutters without overlapping, and
   * the menu button keeps its size.
   */
  test("top bar fits a 320px phone", async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== "storybook-mobile", "Phone only.");
    await page.setViewportSize({ width: 320, height: 640 });
    await openStory(page, "Compositions / Portfolio overview", "Populated");
    const bar = page.locator(".ds-top-nav");
    await bar
      .locator(".ds-top-nav__portfolio span")
      .evaluate((node) => (node.textContent = "Retirement and long-term pot"));

    const boxes = await bar.evaluate((node) =>
      Array.from(node.children)
        .map((child) => child.getBoundingClientRect())
        .filter((box) => box.width > 0)
        .map((box) => ({ left: box.left, right: box.right }))
    );
    const gutter = await bar.evaluate((node) =>
      parseFloat(getComputedStyle(node).paddingRight)
    );
    expect(boxes).toHaveLength(4);
    boxes.forEach((box, index) => {
      expect(box.left).toBeGreaterThanOrEqual(
        index === 0 ? gutter : boxes[index - 1].right
      );
      expect(box.right).toBeLessThanOrEqual(320 - gutter + 0.5);
    });
    const menu = await bar
      .getByRole("button", { name: "Open navigation menu" })
      .boundingBox();
    expect(menu!.width).toBeGreaterThanOrEqual(44);
  });
});

test.describe("phone sizing", () => {
  test.beforeEach(({}, testInfo) => {
    test.skip(testInfo.project.name !== "storybook-mobile", "Phone only.");
  });

  /**
   * GIVEN the holdings cards on a phone
   * WHEN the investor reaches for a card's Edit or More actions button
   * THEN each button is at least 44px (2.75rem) in both directions.
   */
  test("asset card icon buttons are thumb sized", async ({ page }) => {
    await openStory(page, "Patterns / Portfolio", "Assets mobile");
    await expect(
      page.getByRole("button", { name: /^More actions for/ }).first()
    ).toBeVisible();
    const buttons = page.locator(".ds-asset-card__trailing > .ds-icon-button");
    await expect(buttons.first()).toBeVisible();
    for (const button of await buttons.all()) {
      const box = await button.boundingBox();
      expect(box!.width).toBeGreaterThanOrEqual(44);
      expect(box!.height).toBeGreaterThanOrEqual(44);
    }
  });

  /**
   * GIVEN text fields, a textarea, select triggers and the card sort select on
   * a phone
   * WHEN one of them is about to take focus
   * THEN its text is at least 16px, so iOS does not zoom the page.
   */
  test("form controls use 16px text", async ({ page }) => {
    const expectLargeText = async (selector: string) => {
      const controls = page.locator(selector).locator("visible=true");
      await expect(controls.first()).toBeVisible();
      for (const control of await controls.all()) {
        expect(
          parseFloat(await styleOf(control, "font-size"))
        ).toBeGreaterThanOrEqual(16);
      }
    };
    await openStory(page, "UI / Primitives", "Form states");
    await expectLargeText(".ds-input");
    await expectLargeText(".ds-textarea");

    await openStory(page, "Compositions / Portfolio overview", "First use");
    await expectLargeText(".ds-select-trigger");

    await openStory(page, "Patterns / Portfolio", "Assets");
    await page.getByRole("button", { name: "Table options" }).click();
    await expectLargeText(".ds-asset-collection__sort-select");
  });

  /**
   * GIVEN the narrow class weight fields on a 320px and a Pixel-sized phone
   * WHEN the investor types 100, 12.5 or 33.33
   * THEN the whole figure is visible inside the field at the 16px text size.
   */
  test("narrow weight fields show whole figures", async ({ page }) => {
    for (const width of [320, 393]) {
      await page.setViewportSize({ width, height: 800 });
      await openStory(
        page,
        "Compositions / Portfolio settings",
        "Set class weights mobile"
      );
      const input = page.locator(".ds-class-weights .ds-input").first();
      await expect(input).toBeVisible();
      await page.evaluate(() => document.fonts.ready);
      for (const value of ["100", "12.5", "33.33"]) {
        await input.fill(value);
        const spare = await input.evaluate((node: HTMLInputElement) => {
          const style = getComputedStyle(node);
          const context = document.createElement("canvas").getContext("2d")!;
          context.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
          return (
            node.offsetWidth -
            parseFloat(style.borderLeftWidth) -
            parseFloat(style.borderRightWidth) -
            parseFloat(style.paddingLeft) -
            parseFloat(style.paddingRight) -
            context.measureText(node.value).width
          );
        });
        // A few pixels of slack keep a fallback font from clipping the figure.
        expect(spare, `${value} at ${width}px`).toBeGreaterThanOrEqual(4);
      }
    }
  });
});

/**
 * GIVEN a phone, with every table that ever gets mounted being recorded
 * WHEN a story with holdings renders for the first time
 * THEN the cards are shown and the holdings table was never in the document.
 */
test("phones never mount the holdings table", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "storybook-mobile", "Mobile only.");
  await page.addInitScript(() => {
    const state = window as unknown as { hasMountedTable: boolean };
    state.hasMountedTable = false;
    const table = ".ds-asset-collection__table";
    // Reads the added nodes, so a table removed again at once still counts.
    new MutationObserver((records) => {
      const added = records.flatMap((record) => [...record.addedNodes]);
      const hasTable = added.some(
        (node) =>
          node instanceof Element &&
          (node.matches(table) || node.querySelector(table) !== null)
      );
      if (hasTable) state.hasMountedTable = true;
    }).observe(document, { childList: true, subtree: true });
  });
  await openStory(page, "Patterns / Portfolio", "Assets");
  await expect(page.getByTestId("portfolio-asset-cards")).toBeVisible();
  expect(
    await page.evaluate(
      () => (window as unknown as { hasMountedTable: boolean }).hasMountedTable
    )
  ).toBe(false);
});

/**
 * GIVEN the Strategic holdings table, sorted by asset name with the Equities
 * class collapsed
 * WHEN the window narrows below 48rem and widens again without reloading
 * THEN exactly one layout is mounted at each width, and the order and the
 * collapsed class are the same in the table, the cards and the table again.
 */
test("sort and collapsed classes survive crossing 48rem", async ({
  page,
}, testInfo) => {
  test.skip(testInfo.project.name === "storybook-mobile", "Desktop project.");
  await openStory(page, "Patterns / Portfolio", "Assets Strategic");
  const table = page.locator(".ds-asset-collection__table");
  const cards = page.locator(".ds-asset-collection__cards");
  const toggle = page.getByRole("button", { name: /Equities/ }).first();
  const shownTickers = (layout: Locator) =>
    layout.locator(".ds-asset-ticker-chip:visible").allInnerTexts();

  // Collapsed first, so both orders list the same assets and differ by sort.
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  const defaultOrder = await shownTickers(table);
  const assetHeader = table.getByRole("columnheader", { name: /^Asset/ });
  const sortByName = assetHeader.getByRole("button");
  await sortByName.click();
  await sortByName.click();
  await expect(assetHeader).toHaveAttribute("aria-sort", "descending");
  const chosenOrder = await shownTickers(table);
  expect(chosenOrder).not.toEqual(defaultOrder);
  await expect(cards).toHaveCount(0);

  await page.setViewportSize({ width: 767, height: 900 });
  await expect(cards).toBeVisible();
  await expect(table).toHaveCount(0);
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  expect(await shownTickers(cards)).toEqual(chosenOrder);

  await page.setViewportSize({ width: 1280, height: 900 });
  await expect(table).toBeVisible();
  await expect(cards).toHaveCount(0);
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(assetHeader).toHaveAttribute("aria-sort", "descending");
  expect(await shownTickers(table)).toEqual(chosenOrder);
});

/** Asserts that focus settles, and stays, inside the open overlay. */
async function expectFocusInOverlay(page: Page) {
  const isInside = () =>
    page.evaluate(
      () => document.activeElement?.closest('[role="dialog"]') != null
    );
  await expect.poll(isInside).toBe(true);
  // Late focus moves of the replaced overlay would land within this time.
  await page.waitForTimeout(500);
  expect(await isInside()).toBe(true);
}

const focusReturnCases = [
  { story: "Populated", button: "Edit VWCE" },
  { story: "Portfolio overview strategic", button: "Edit Equities" },
];

/**
 * GIVEN the holdings table, with the edit dialog of an asset or an asset class
 * open
 * WHEN the window narrows below 48rem, optionally widens again, and the
 * investor presses Escape
 * THEN focus stays inside the overlay while it is open, and then lands on the
 * button for the same asset or class in the layout now shown, not lost to the
 * page.
 */
for (const { story, button } of focusReturnCases) {
  for (const roundTrip of [false, true]) {
    const crossing = roundTrip ? "a round trip over" : "crossing";
    test(`${button} gets focus back after ${crossing} 48rem`, async ({
      page,
    }, testInfo) => {
      test.skip(
        testInfo.project.name === "storybook-mobile",
        "Desktop project."
      );
      await openStory(page, "Compositions / Portfolio overview", story);
      const table = page.locator(".ds-asset-collection__table");
      const cards = page.locator(".ds-asset-collection__cards");
      await table.getByRole("button", { name: button }).click();
      await expect(page.getByRole("dialog")).toBeVisible();

      await page.setViewportSize({ width: 767, height: 900 });
      await expect(page.locator(".ds-drawer-popup:visible")).toHaveCount(1);
      await expect(cards).toHaveCount(1);
      await expectFocusInOverlay(page);
      if (roundTrip) {
        await page.setViewportSize({ width: 1280, height: 900 });
        await expect(page.locator(".ds-dialog-popup:visible")).toHaveCount(1);
        await expect(table).toHaveCount(1);
        await expectFocusInOverlay(page);
      }

      await page.keyboard.press("Escape");
      await expect(page.getByRole("dialog")).toHaveCount(0);
      await expect(
        (roundTrip ? table : cards).getByRole("button", { name: button })
      ).toBeFocused();
    });
  }
}

/**
 * GIVEN the Add asset composition, where one Portfolio-wide Drift band applies
 * WHEN a selected search result is shown for adding
 * THEN the asset details offer a target weight and no drift band of their own.
 */
test("adding an asset offers no per-asset drift band", async ({ page }) => {
  await openStory(page, "Compositions / Add asset", "New asset edit");
  const details = page.getByRole("region", { name: "Asset details" });
  await expect(details.getByLabel("Target weight")).toBeVisible();
  await expect(details.getByText("Drift band")).toHaveCount(0);
  await expect(details.locator(".ds-select-trigger")).toHaveCount(0);
});

/**
 * GIVEN a shell without a signed-in investor, and one with the fixture
 * investor
 * WHEN each renders
 * THEN only the second shows a name and avatar, and on phones the menu button
 * keeps the right edge without them.
 */
test("the top bar shows a name and avatar only when given one", async ({
  page,
}, testInfo) => {
  await openStory(page, "Patterns / Portfolio", "Signed Out Shell");
  const bar = page.locator(".ds-top-nav");
  await expect(bar).toBeVisible();
  await expect(bar.locator(".ds-top-nav__user")).toHaveCount(0);
  await expect(bar.locator(".ds-avatar")).toHaveCount(0);
  if (testInfo.project.name === "storybook-mobile") {
    const menu = await bar
      .getByRole("button", { name: "Open navigation menu" })
      .boundingBox();
    const barBox = await bar.boundingBox();
    const gutter = barBox!.x + barBox!.width - (menu!.x + menu!.width);
    expect(gutter).toBeLessThanOrEqual(32);
  }

  await openStory(page, "Patterns / Portfolio", "Shell");
  await expect(bar.locator(".ds-avatar")).toHaveText("AM");
  // Phones have room for the avatar only.
  if (testInfo.project.name !== "storybook-mobile") {
    await expect(bar.locator(".ds-top-nav__user-name")).toBeVisible();
    await expect(bar.locator(".ds-top-nav__user-name")).toHaveText(
      "Alex Morgan"
    );
  }
});

/**
 * GIVEN the performance chart
 * WHEN the investor points at a month
 * THEN a tooltip lists that month's amount for each class and in total, with a
 * currency, in the ink colour rather than the class colours, and meets contrast.
 */
test("chart tooltip shows readable amounts", async ({ page }) => {
  await openStory(page, "Patterns / Portfolio", "Chart ready");
  await page.locator(".ds-chart__plot-wrap .recharts-surface").first().hover();
  const tooltip = page.locator(".ds-chart__tooltip");
  await expect(tooltip).toBeVisible();
  await expect(tooltip.locator("dt")).toHaveText([
    "Equities",
    "Bonds",
    "Cash",
    "Crypto",
    "Total value",
  ]);
  for (const amount of await tooltip.locator("dd").allInnerTexts()) {
    expect(amount).toMatch(/^€[\d,]+\.\d{2}$/);
  }
  const ink = await tooltip.evaluate((node) => getComputedStyle(node).color);
  await expect(tooltip.locator("dt").first()).toHaveCSS("color", ink);
  const results = await new AxeBuilder({ page })
    .include(".ds-chart__tooltip")
    .withRules(["color-contrast"])
    .analyze();
  expect(results.violations).toEqual([]);
});

/**
 * GIVEN a chart whose caller converts its data, and one without a currency
 * handler
 * WHEN the investor picks US dollars in the first
 * THEN the amounts are converted along with their label, and the second offers
 * no currency selector.
 */
test("chart currency never relabels unconverted amounts", async ({ page }) => {
  await openStory(page, "Patterns / Portfolio", "Chart ready");
  const latestTotal = page.locator("tbody tr").last().locator("td").last();
  const inEuro = await latestTotal.textContent();
  await page.getByRole("combobox", { name: "Display currency" }).click();
  await page.getByRole("option", { name: "USD" }).click();
  await expect(latestTotal).toContainText("US$");
  const digits = (text: string | null) => Number(text!.replace(/[^\d.]/g, ""));
  expect(digits(await latestTotal.textContent())).toBeCloseTo(
    digits(inEuro) * 1.1,
    1
  );

  await openStory(page, "Patterns / Portfolio", "Chart fixed currency");
  await expect(page.locator(".ds-chart")).toBeVisible();
  await expect(page.locator(".ds-chart__currency")).toHaveCount(0);
});

/**
 * GIVEN the Edit asset dialog
 * WHEN the investor saves a new quantity and cost basis, typed with a comma,
 * and reopens the dialog
 * THEN both fields show what was saved.
 */
test("edit asset keeps the saved quantity and cost basis", async ({ page }) => {
  await openStory(page, "Compositions / Edit and remove asset", "Edit Details");
  const editButton = page
    .getByRole("button", { name: "Edit VWCE" })
    .locator("visible=true");
  await editButton.click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Quantity").fill("40");
  await dialog.getByLabel("Average cost basis").fill("101,5");
  await dialog.getByRole("button", { name: "Save changes" }).click();
  await expect(dialog).toHaveCount(0);

  await editButton.click();
  await expect(dialog.getByLabel("Quantity")).toHaveValue("40");
  await expect(dialog.getByLabel("Average cost basis")).toHaveValue("101.50");
});

/**
 * GIVEN the Edit asset dialog
 * WHEN the quantity is blank or the cost basis is not a number of zero or more
 * THEN the field is marked invalid with a message and saving is blocked, while
 * a blank cost basis is allowed.
 */
test("edit asset blocks saving unusable holding values", async ({ page }) => {
  await openStory(page, "Compositions / Edit and remove asset", "Edit Details");
  await page
    .getByRole("button", { name: "Edit VWCE" })
    .locator("visible=true")
    .click();
  const dialog = page.getByRole("dialog");
  const save = dialog.getByRole("button", { name: "Save changes" });
  const quantity = dialog.getByLabel("Quantity");
  const basis = dialog.getByLabel("Average cost basis");

  await quantity.fill("");
  await expect(quantity).toHaveAttribute("aria-invalid", "true");
  await expect(save).toBeDisabled();
  await quantity.fill("3");

  await basis.fill("-abc");
  await expect(basis).toHaveAccessibleDescription(
    /Enter a number of 0 or more\./
  );
  await expect(save).toBeDisabled();
  await basis.fill("");
  await expect(save).toBeEnabled();
});

/**
 * GIVEN the Add asset form of a picked asset
 * WHEN the investor types unusable values, then usable ones, and adds it
 * THEN adding is blocked until the values are usable and the caller receives
 * them, with no cost basis when the field was left blank.
 */
test("add asset validates and reports what was typed", async ({ page }) => {
  await openStory(page, "Compositions / Add asset", "Reports Added Asset");
  const dialog = page.getByRole("dialog");
  const add = dialog.getByRole("button", {
    name: "Add asset",
    exact: true,
  });
  await dialog.getByLabel("Quantity").fill("-abc");
  await dialog.getByLabel("Target weight").fill("900");
  await expect(dialog.getByLabel("Quantity")).toHaveAttribute(
    "aria-invalid",
    "true"
  );
  await expect(dialog.getByLabel("Target weight")).toHaveAttribute(
    "aria-invalid",
    "true"
  );
  await expect(add).toBeDisabled();

  await dialog.getByLabel("Quantity").fill("12,5");
  await dialog.getByLabel("Target weight").fill("20");
  await dialog.getByLabel("Average cost basis").fill("");
  await add.click();
  await expect(page.getByLabel("Added asset")).toHaveText(
    JSON.stringify({ assetId: "vwce", quantity: 12.5, targetWeight: 20 })
  );
});

/**
 * GIVEN the Edit asset dialog in Simple mode
 * WHEN the target weight is blank or above 100
 * THEN saving is blocked with a message, and the drift shows its status in
 * words.
 */
test("edit asset blocks an unusable target weight", async ({ page }) => {
  await openStory(page, "Compositions / Edit and remove asset", "Edit Details");
  await page
    .getByRole("button", { name: "Edit VWCE" })
    .locator("visible=true")
    .click();
  const dialog = page.getByRole("dialog");
  const target = dialog.getByLabel("Target weight");
  const save = dialog.getByRole("button", { name: "Save changes" });
  for (const unusable of ["", "900", "abc"]) {
    await target.fill(unusable);
    await expect(target).toHaveAccessibleDescription(
      /Enter a number from 0 to 100/
    );
    await expect(save).toBeDisabled();
  }
  await target.fill("30");
  await expect(save).toBeEnabled();
  await expect(dialog.locator(".ds-drift-badge")).toContainText("On target");
});

/**
 * GIVEN Portfolio settings with variable fees
 * WHEN a fee is not a number, or the minimum exceeds the maximum
 * THEN the field points at its message, saving is blocked and nothing claims
 * the settings were saved.
 */
test("settings refuse unusable transaction fees", async ({ page }) => {
  await openStory(page, "Compositions / Portfolio settings", "Settings Simple");
  await page.locator("label", { hasText: "Variable" }).click();
  const save = page
    .getByRole("button", { name: "Save changes" })
    .locator("visible=true");
  const minimum = page.getByLabel("Min fee");
  const impact = page.getByLabel("Maximum impact");
  await minimum.fill("99");
  await expect(minimum).toHaveAccessibleDescription(
    /Minimum fee must not exceed maximum fee\./
  );
  await minimum.fill("1");
  await impact.fill("abc");
  await expect(impact).toHaveAttribute("aria-invalid", "true");
  if (await save.count()) await expect(save.first()).toBeDisabled();
  await expect(page.getByText("Portfolio settings saved")).toHaveCount(0);
  await impact.fill("0.5");
  await expect(impact).not.toHaveAttribute("aria-invalid", "true");
});

/**
 * GIVEN the performance chart with its tooltip open
 * WHEN the investor moves onto the tooltip, then presses Escape
 * THEN it stays on the same month, never covers the legend, is announced, and
 * closes.
 */
test("chart tooltip can be reached and dismissed", async ({ page }) => {
  await openStory(page, "Patterns / Portfolio", "Chart ready");
  const plot = page.locator(".ds-chart__plot-wrap .recharts-surface").first();
  const box = (await plot.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height - 60);
  const tooltip = page.locator(".ds-chart__tooltip");
  await expect(tooltip).toBeVisible();
  const month = await tooltip.locator("strong").textContent();
  await expect(
    page.getByRole("status").filter({ hasText: "Total value" })
  ).toContainText(month!);

  const panel = (await tooltip.boundingBox())!;
  const legend = (await page.locator(".ds-chart__legend").boundingBox())!;
  expect(panel.y + panel.height).toBeLessThanOrEqual(legend.y);
  await page.mouse.move(panel.x + panel.width / 2, panel.y + 20);
  await page.mouse.move(panel.x + panel.width / 2 + 5, panel.y + 30);
  await expect(tooltip.locator("strong")).toHaveText(
    (await tooltip.locator("strong").textContent())!
  );
  await expect(tooltip).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(tooltip).toHaveCount(0);
});

/**
 * GIVEN forced colours
 * WHEN a segmented control has a selected option
 * THEN that option is painted differently from the others.
 */
test("forced colours keep the selection visible", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await openStory(page, "Patterns / Portfolio", "Chart ready");
  const fills = await page
    .locator(".ds-chart__ranges .ds-segmented-control__option")
    .evaluateAll((options) =>
      options.map((option) => getComputedStyle(option).backgroundColor)
    );
  expect(new Set(fills).size).toBeGreaterThan(1);
});

/**
 * GIVEN a proposal at a phone or desktop width
 * WHEN it renders
 * THEN exactly one of the table and the cards is mounted.
 */
test("proposed transactions mount one layout", async ({ page }) => {
  await openStory(page, "Patterns / Invest", "Proposed transactions expanded");
  await expect(
    page.locator(".ds-transactions__cards, .ds-transactions__table")
  ).toHaveCount(1);
});

/**
 * GIVEN first use on a small tablet, and large text on a phone
 * WHEN the overview renders
 * THEN the page does not scroll sideways.
 */
test("narrow cards and large text do not widen the page", async ({ page }) => {
  const overflow = () =>
    page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  await page.setViewportSize({ width: 768, height: 900 });
  await openStory(page, "Compositions / Portfolio overview", "First use");
  await expect.poll(overflow).toBeLessThanOrEqual(0);

  await page.setViewportSize({ width: 390, height: 900 });
  await openStory(
    page,
    "Compositions / Portfolio overview",
    "Portfolio overview strategic"
  );
  await page.addStyleTag({ content: "html { font-size: 32px !important; }" });
  await expect.poll(overflow).toBeLessThanOrEqual(0);
});

/**
 * GIVEN the Add asset dialog on a desktop
 * WHEN it shows a field error
 * THEN the close button is at the dialog's edge and the message starts where
 * its input does.
 */
test("add asset header and errors line up", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name === "storybook-mobile", "Desktop layout.");
  await openStory(page, "Compositions / Add asset", "New Asset Edit");
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Quantity").fill("abc");
  const frame = (await dialog.boundingBox())!;
  const close = (await dialog
    .getByRole("button", { name: "Close dialog" })
    .boundingBox())!;
  expect(frame.x + frame.width - (close.x + close.width)).toBeLessThan(32);
  const input = (await dialog.getByLabel("Quantity").boundingBox())!;
  const message = (await dialog
    .locator("#asset-quantity-error")
    .boundingBox())!;
  expect(Math.abs(message.x - input.x)).toBeLessThan(2);
});
