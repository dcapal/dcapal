import * as React from "react";
import type { PortfolioAsset } from "../../fixtures/portfolio";

/** What the investor can edit about their holding of a Portfolio Asset. */
export interface HoldingEdit {
  quantity: number;
  /** Average purchase price; undefined when the investor gave none. */
  averageCostBasis: number | undefined;
}

/** Message for a holding field that is not a number of zero or more. */
export const HOLDING_INPUT_ERROR = "Enter a number of 0 or more.";

/** Message for text such as "1,000", which could be one or a thousand. */
export const AMBIGUOUS_COMMA_ERROR =
  "Use a point for decimals and no thousands separator.";

/**
 * Reads a holding field, accepting a comma as the decimal separator unless the
 * text could also be a grouped thousand. Blank text has no value and no error;
 * any other unusable text has no value and an error.
 */
export function readHoldingInput(raw: string): {
  value: number | undefined;
  error: string | null;
} {
  const trimmed = raw.trim();
  if (trimmed === "") return { value: undefined, error: null };
  // A leading zero rules out thousands, so "0,125" stays a decimal.
  if (/^[1-9]\d{0,2},\d{3}$/.test(trimmed)) {
    return { value: undefined, error: AMBIGUOUS_COMMA_ERROR };
  }
  const text = trimmed.replace(",", ".");
  const value = Number(text);
  return Number.isFinite(value) && value >= 0
    ? { value, error: null }
    : { value: undefined, error: HOLDING_INPUT_ERROR };
}

/**
 * Applies edited holdings to the assets. A changed quantity revalues the asset
 * at its price and recalculates every current weight from the new values; the
 * drift follows once target weights are applied.
 */
export function withHoldingEdits(
  assets: readonly PortfolioAsset[],
  edits: Readonly<Record<string, HoldingEdit>>
): PortfolioAsset[] {
  let isRevalued = false;
  const edited = assets.map((asset) => {
    const edit = edits[asset.id];
    if (!edit) return asset;
    if (edit.quantity === asset.quantity) return { ...asset, ...edit };
    isRevalued = true;
    return { ...asset, ...edit, value: edit.quantity * asset.price };
  });
  if (!isRevalued) return edited;

  const total = edited.reduce((sum, asset) => sum + asset.value, 0);
  return edited.map((asset) => ({
    ...asset,
    currentWeight: total > 0 ? (asset.value / total) * 100 : 0,
  }));
}

/** Keeps the holdings saved during a demo journey and applies them to the assets. */
export function useEditedHoldings(baseAssets: readonly PortfolioAsset[]) {
  const [edits, setEdits] = React.useState<Record<string, HoldingEdit>>({});
  const assets = React.useMemo(
    () => withHoldingEdits(baseAssets, edits),
    [baseAssets, edits]
  );
  const saveHoldingEdit = React.useCallback(
    (assetId: string, edit: HoldingEdit) =>
      setEdits((current) => ({ ...current, [assetId]: edit })),
    []
  );
  return { assets, saveHoldingEdit };
}
