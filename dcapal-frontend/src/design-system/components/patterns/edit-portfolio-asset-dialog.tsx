import * as React from "react";
import {
  Alert,
  AssetTickerChip,
  Badge,
  Button,
  Field,
  FieldGroup,
  FieldLabel,
  Input,
  InputWithSuffix,
  Separator,
} from "../ui";
import {
  assetClassLabels,
  formatAssetClass,
  formatPercent,
} from "./portfolio-format";
import type { PortfolioAsset } from "../../fixtures/portfolio";
import type { AllocationMode } from "./invest-types";
import { useHoldingFields, type HoldingEdit } from "./holdings";
import { PortfolioDriftBadge } from "./portfolio-asset-drift-badge";
import { ResponsiveOverlay } from "./responsive-overlay";
import { inputErrorA11y, InputError } from "./input-error";
import {
  readWeightInput,
  previewShareChange,
  targetWeightError,
  type StrategicAllocation,
} from "./strategic-allocation";

/** What the investor changed in the asset's target weight. */
export type EditedAssetWeight =
  | { method: "simple"; absoluteWeight: number }
  | { method: "strategic"; share: number };

/** Everything the investor can change about a Portfolio Asset in the dialog. */
export interface PortfolioAssetEdit extends HoldingEdit {
  weight: EditedAssetWeight;
}

export interface EditPortfolioAssetDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  asset: PortfolioAsset;
  /** Every Portfolio Asset; the siblings of the asset's class are listed in Strategic mode. */
  assets: readonly PortfolioAsset[];
  /** The Portfolio's allocation method. */
  method: AllocationMode;
  allocation: StrategicAllocation;
  /** Transaction fee summary and editor trigger, owned by the caller. */
  feeSummary: React.ReactNode;
  /** Shows a Remove asset action when set. */
  onRemove?: () => void;
  /** Called with the edited target weight and holding when the investor saves. */
  onSave: (edit: PortfolioAssetEdit) => void;
  finalFocus?: React.ComponentProps<typeof ResponsiveOverlay>["finalFocus"];
}

/**
 * The asset edit form. Simple mode edits the single absolute target weight.
 * Strategic mode edits the asset's share of its class (relative target
 * weight) and previews the resulting weight in the portfolio and every
 * sibling's share; shares that miss 100% only produce a note.
 */
export function EditPortfolioAssetDialog({
  open,
  onOpenChange,
  asset,
  assets,
  method,
  allocation,
  feeSummary,
  onRemove,
  onSave,
  finalFocus,
}: EditPortfolioAssetDialogProps) {
  const strategic = method === "strategic";
  const initial = strategic
    ? (allocation.shares[asset.id] ?? 0)
    : asset.targetWeight;
  // Shown to one decimal; an untouched field keeps the exact stored value so
  // a share such as 46.15 is not nudged by rounding.
  const initialText = String(Number(initial.toFixed(1)));
  const [draft, setDraft] = React.useState(initialText);
  const holdingFields = useHoldingFields(asset);
  React.useEffect(() => {
    if (open) {
      setDraft(initialText);
      holdingFields.reset();
    }
    // Re-seed only when the dialog opens for an asset.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, asset.id]);

  const className = assetClassLabels[asset.assetClass];
  const { value: weight, error: weightError } =
    draft === initialText
      ? { value: initial, error: null }
      : readWeightInput(draft);
  // A share that counts as 0 can be saved; an unusable Simple target cannot.
  const targetError =
    strategic || draft === initialText ? null : targetWeightError(draft);
  const isSaveBlocked =
    holdingFields.quantity === undefined ||
    holdingFields.basisError !== null ||
    targetError !== null;
  const preview = strategic
    ? previewShareChange(assets, allocation, asset.id, weight)
    : null;

  return (
    <ResponsiveOverlay
      open={open}
      onOpenChange={onOpenChange}
      className="ds-edit-asset-dialog"
      closeLabel="edit asset"
      finalFocus={finalFocus}
      title={`Edit ${asset.ticker}`}
      description="Review and edit asset details."
      footer={
        <>
          {onRemove ? (
            <Button variant="destructive" type="button" onClick={onRemove}>
              Remove asset
            </Button>
          ) : null}
          <Button
            disabled={isSaveBlocked}
            onClick={() => {
              if (holdingFields.quantity === undefined) return;
              onSave({
                weight: strategic
                  ? { method: "strategic", share: weight }
                  : { method: "simple", absoluteWeight: weight },
                quantity: holdingFields.quantity,
                averageCostBasis: holdingFields.averageCostBasis,
              });
              onOpenChange(false);
            }}
          >
            Save changes
          </Button>
        </>
      }
    >
      <div className="ds-asset-dialog-identity">
        <span
          className={`ds-asset-card__dot ds-asset-card__dot--${asset.assetClass}`}
          aria-hidden
        />
        <div>
          <strong>{asset.name}</strong>
          <span>{formatAssetClass(asset)}</span>
        </div>
        <AssetTickerChip ticker={asset.ticker} />
      </div>
      <Separator />
      <FieldGroup>
        <Field orientation="inline">
          <FieldLabel htmlFor="edit-quantity">Quantity</FieldLabel>
          <Input
            id="edit-quantity"
            inputMode="decimal"
            value={holdingFields.quantityDraft}
            onChange={(event) =>
              holdingFields.setQuantityDraft(event.target.value)
            }
            {...inputErrorA11y(
              holdingFields.quantityError,
              "edit-quantity-error"
            )}
          />
          <InputError
            id="edit-quantity-error"
            error={holdingFields.quantityError}
          />
        </Field>
        <Field orientation="inline">
          <FieldLabel htmlFor="edit-basis">Average cost basis</FieldLabel>
          <InputWithSuffix
            id="edit-basis"
            inputMode="decimal"
            value={holdingFields.basisDraft}
            onChange={(event) =>
              holdingFields.setBasisDraft(event.target.value)
            }
            suffix={asset.currency ?? "EUR"}
            {...inputErrorA11y(holdingFields.basisError, "edit-basis-error")}
          />
          <InputError id="edit-basis-error" error={holdingFields.basisError} />
        </Field>
        {strategic && preview ? (
          <section
            className="ds-weight-section"
            aria-label={`${className} share editor`}
          >
            <div className="ds-weight-section__head">
              <div>
                <h3>
                  <label htmlFor="edit-share">Share of {className}</label>
                </h3>
                <span>
                  {className} target is{" "}
                  {formatPercent(allocation.classTargets[asset.assetClass])} of
                  the portfolio. Change it from the {className} row.
                </span>
              </div>
              <InputWithSuffix
                id="edit-share"
                inputMode="decimal"
                suffix="%"
                value={draft}
                onChange={(event) => setDraft(event.target.value)}
                {...inputErrorA11y(weightError, "edit-share-error")}
              />
              <InputError id="edit-share-error" error={weightError} />
            </div>
            <ul className="ds-weight-list ds-weight-list--shares">
              {preview.rows.map((row) => (
                <li key={row.assetId} data-edited={row.edited || undefined}>
                  <AssetTickerChip ticker={row.ticker} />
                  <span className="ds-weight-list__text">
                    <span className="ds-weight-list__change">
                      <span className="ds-muted">
                        {formatPercent(row.before)}
                      </span>{" "}
                      → {formatPercent(row.after)}
                    </span>{" "}
                    <span className="ds-muted ds-weight-list__absolute">
                      = {formatPercent(row.absolute)} of portfolio
                    </span>
                  </span>
                </li>
              ))}
            </ul>
            <div className="ds-weight-total">
              <span>Shares total</span>
              <span>
                <strong>{preview.total.total.toFixed(1)}%</strong>
                <Badge
                  variant={
                    preview.total.state === "balanced" ? "success" : "warning"
                  }
                >
                  {preview.total.label}
                </Badge>
              </span>
            </div>
            {preview.total.state !== "balanced" || weightError ? (
              <Alert variant="warning">
                <span>
                  {weightError
                    ? "The share isn't a number from 0 to 100, so it counts as 0. "
                    : ""}
                  {className} shares don&apos;t total 100%. You can save, but
                  Invest stays unavailable until they do.
                </span>
              </Alert>
            ) : null}
          </section>
        ) : (
          <Field orientation="inline">
            <FieldLabel htmlFor="edit-target">Target weight</FieldLabel>
            <InputWithSuffix
              id="edit-target"
              inputMode="decimal"
              suffix="%"
              value={draft}
              onChange={(event) => setDraft(event.target.value)}
              {...inputErrorA11y(targetError, "edit-target-error")}
            />
            <InputError id="edit-target-error" error={targetError} />
          </Field>
        )}
        <Field orientation="inline">
          <FieldLabel>Current weight</FieldLabel>
          <span className="ds-value-readonly">
            {asset.currentWeight.toFixed(1)}%
          </span>
        </Field>
        <Field orientation="inline">
          <FieldLabel>Drift</FieldLabel>
          <span className="ds-value-readonly">
            <PortfolioDriftBadge driftPp={asset.driftPp} showStatus />
          </span>
        </Field>
        <Field>
          <FieldLabel>Transaction fees</FieldLabel>
          {feeSummary}
        </Field>
      </FieldGroup>
    </ResponsiveOverlay>
  );
}
