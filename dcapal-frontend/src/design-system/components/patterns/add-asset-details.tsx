import * as React from "react";
import {
  AssetTickerChip,
  Button,
  Field,
  FieldGroup,
  FieldLabel,
  Input,
  InputWithSuffix,
  Separator,
} from "../ui";
import type { PortfolioAsset } from "../../fixtures/portfolio";
import { useHoldingFields, type HoldingEdit } from "./holdings";
import { InputError, inputErrorA11y } from "./input-error";
import type { AllocationMode } from "./invest-types";
import { assetClassLabels, formatAssetClass } from "./portfolio-format";
import { readWeightInput, targetWeightError } from "./strategic-allocation";

/** What the investor entered for the Portfolio Asset being added. */
export interface AddedPortfolioAsset extends HoldingEdit {
  assetId: string;
  /**
   * Target weight in percent: of the Portfolio in Simple mode, of the asset's
   * class in Strategic mode.
   */
  targetWeight: number;
}

/**
 * The holding and target fields of the asset picked in the search. Give it the
 * asset's id as `key` so that each pick starts from that asset.
 */
export function AddAssetDetails({
  asset,
  allocationMethod,
  initialTargetWeight,
  feeSummary,
  onBack,
  onAdd,
}: {
  asset: PortfolioAsset;
  allocationMethod: AllocationMode;
  /** Suggested target, on the scale of {@link AddedPortfolioAsset.targetWeight}. */
  initialTargetWeight: number;
  /** Transaction fee summary and editor trigger, owned by the caller. */
  feeSummary: React.ReactNode;
  onBack: () => void;
  onAdd: (added: AddedPortfolioAsset) => void;
}) {
  const holding = useHoldingFields(asset);
  const [targetDraft, setTargetDraft] = React.useState(
    String(Number(initialTargetWeight.toFixed(1)))
  );
  const targetError = targetWeightError(targetDraft);
  const isAddBlocked =
    holding.quantity === undefined ||
    holding.basisError !== null ||
    targetError !== null;

  return (
    <>
      <div className="ds-add-asset-overlay__asset-heading">
        <div>
          <p className="ds-eyebrow">Selected asset</p>
          <h2>{asset.name}</h2>
          <p>{formatAssetClass(asset)}</p>
        </div>
        <AssetTickerChip ticker={asset.ticker} />
      </div>
      <Separator />
      <FieldGroup>
        <Field orientation="inline">
          <FieldLabel htmlFor="asset-quantity">Quantity</FieldLabel>
          <Input
            id="asset-quantity"
            inputMode="decimal"
            value={holding.quantityDraft}
            onChange={(event) => holding.setQuantityDraft(event.target.value)}
            {...inputErrorA11y(holding.quantityError, "asset-quantity-error")}
          />
          <InputError id="asset-quantity-error" error={holding.quantityError} />
        </Field>
        <Field orientation="inline">
          <FieldLabel htmlFor="asset-basis">Basis cost / PMC</FieldLabel>
          <InputWithSuffix
            id="asset-basis"
            inputMode="decimal"
            value={holding.basisDraft}
            onChange={(event) => holding.setBasisDraft(event.target.value)}
            suffix={asset.currency ?? "EUR"}
            {...inputErrorA11y(holding.basisError, "asset-basis-error")}
          />
          <InputError id="asset-basis-error" error={holding.basisError} />
        </Field>
        <Field orientation="inline">
          <FieldLabel htmlFor="asset-target">
            {allocationMethod === "strategic"
              ? `Share of ${assetClassLabels[asset.assetClass]}`
              : "Target weight"}
          </FieldLabel>
          <InputWithSuffix
            id="asset-target"
            inputMode="decimal"
            suffix="%"
            value={targetDraft}
            onChange={(event) => setTargetDraft(event.target.value)}
            {...inputErrorA11y(targetError, "asset-target-error")}
          />
          <InputError id="asset-target-error" error={targetError} />
        </Field>
        <Field>
          <FieldLabel>Transaction fees</FieldLabel>
          {feeSummary}
        </Field>
      </FieldGroup>
      <div className="ds-add-asset-overlay__actions">
        <Button variant="outline" onClick={onBack}>
          Choose another asset
        </Button>
        <Button
          disabled={isAddBlocked}
          onClick={() => {
            if (holding.quantity === undefined) return;
            onAdd({
              assetId: asset.id,
              quantity: holding.quantity,
              averageCostBasis: holding.averageCostBasis,
              targetWeight: readWeightInput(targetDraft).value,
            });
          }}
        >
          Add asset
        </Button>
      </div>
    </>
  );
}
