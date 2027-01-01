import type { AssetClass, PortfolioAsset } from "../../fixtures/portfolio";
import { priceFractionDigits } from "../../../utils/precision";

/** Labels used in the investor-facing portfolio surfaces. */
export const assetClassLabels: Record<AssetClass, string> = {
  equities: "Equities",
  bonds: "Bonds",
  cash: "Cash",
  crypto: "Crypto",
  commodities: "Commodities",
  other: "Other",
};

/** Builds the compact asset-class label shown in cards and tables. */
export function formatAssetClass(
  asset: Pick<PortfolioAsset, "assetClass" | "currency" | "region">
): string {
  if (asset.assetClass === "cash") {
    return `${assetClassLabels.cash} · ${asset.currency ?? "EUR"}`;
  }

  return `${assetClassLabels[asset.assetClass]} · ${asset.region ?? "Global"}`;
}

/** Formats quote-currency values consistently across responsive presentations. */
export function formatCurrency(
  value: number,
  currency = "EUR",
  locale = "en-IE"
): string {
  return new Intl.NumberFormat(locale, {
    style: "currency",
    currency,
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(value);
}

/**
 * Formats a unit price in a currency. Prices below 0.01 show enough digits to
 * stay readable instead of collapsing to 0.00.
 */
export function formatUnitPrice(
  value: number,
  currency = "EUR",
  locale = "en-IE"
): string {
  const abs = Math.abs(value);
  if (!Number.isFinite(abs) || abs === 0 || abs >= 0.01) {
    return formatCurrency(value, currency, locale);
  }
  return new Intl.NumberFormat(locale, {
    style: "currency",
    currency,
    ...priceFractionDigits(value),
  }).format(value);
}

/** Formats percentages with tabular, presentation-ready precision. */
export function formatPercent(value: number): string {
  return `${value.toFixed(1)}%`;
}

/** Formats drift in percentage points while retaining the sign for positive values. */
export function formatDrift(value: number): string {
  return `${value > 0 ? "+" : ""}${value.toFixed(1)} pp`;
}
