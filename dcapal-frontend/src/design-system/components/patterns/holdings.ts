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

/**
 * Reads a holding field, accepting a comma as the decimal separator. Blank text
 * has no value and no error; any other unusable text has no value and an error.
 */
export function readHoldingInput(raw: string): {
  value: number | undefined;
  error: string | null;
} {
  const text = raw.trim().replace(",", ".");
  if (text === "") return { value: undefined, error: null };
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
  holdings: Readonly<Record<string, HoldingEdit>>
): PortfolioAsset[] {
  let isRevalued = false;
  const edited = assets.map((asset) => {
    const holding = holdings[asset.id];
    if (!holding) return asset;
    if (holding.quantity === asset.quantity) return { ...asset, ...holding };
    isRevalued = true;
    return { ...asset, ...holding, value: holding.quantity * asset.price };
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
  const [holdings, setHoldings] = React.useState<Record<string, HoldingEdit>>(
    {}
  );
  const assets = React.useMemo(
    () => withHoldingEdits(baseAssets, holdings),
    [baseAssets, holdings]
  );
  const saveHoldingEdit = React.useCallback(
    (assetId: string, holding: HoldingEdit) =>
      setHoldings((current) => ({ ...current, [assetId]: holding })),
    []
  );
  return { assets, saveHoldingEdit };
}
