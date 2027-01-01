import * as React from "react";
import { cn } from "../../lib/cn";
import { buildSamplePortfolioValueHistory } from "../../fixtures/portfolio-value-history";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  CircleAlert,
  Compass,
  Info,
  Pencil,
  Plus,
  Search,
  Settings,
  TrendingUp,
  X,
} from "lucide-react";
import { DriftDiagnostic } from "./drift-diagnostic";
import { EditAssetClassDialog } from "./edit-asset-class-dialog";
import { EditPortfolioAssetDialog } from "./edit-portfolio-asset-dialog";
import type { FloatingActionMenuAction } from "./floating-action-menu";
import type { AllocationMode } from "./invest-types";
import { SetClassWeightsDialog } from "./set-class-weights-dialog";
import { useReturnFocus } from "./use-return-focus";
import { useEditedHoldings } from "./holdings";
import {
  assetClassLabels,
  formatAssetClass,
  formatCurrency,
  formatDrift,
  formatPercent,
} from "./portfolio-format";
import { AddAssetDetails, type AddedPortfolioAsset } from "./add-asset-details";
import { checkTransactionFees } from "./transaction-fee-validation";
import {
  buildPortfolioAssetSummary,
  driftState,
} from "./portfolio-asset-groups";
import { classTargetsFromAssets } from "./strategic-allocation";
import { useNarrowViewport } from "./use-narrow-viewport";
import { usePortfolioAllocation } from "./use-portfolio-allocation";
import type { ClassWeights } from "./strategic-allocation";
import { AssetClassDot } from "./portfolio-asset-identity";
import { PageHeader } from "./page-header";
import { PortfolioAssetCollection } from "./portfolio-asset-collection";
import { ResponsiveOverlay } from "./responsive-overlay";
import { PortfolioSetupWizard } from "./portfolio-setup";
import { PortfolioValueHistory } from "./portfolio-value-history";
import {
  emptySetupWizardValues,
  setupAssetOptions,
  type SetupWizardStepId,
} from "./portfolio-setup-wizard";
import {
  usePortfolioSetup,
  type PortfolioSetupContinueDetails,
} from "./use-portfolio-setup";
import {
  PortfolioWorkspace,
  type PortfolioWorkspaceNavItem,
} from "./portfolio-workspace";
import {
  TransactionFeeConfiguration,
  TransactionFeeConfigurationForm,
  formatFeeAmount,
} from "./transaction-fee-configuration";
import { formatResultCount, type ResultCountText } from "./result-count";
import { useDelayedAnnouncement } from "./use-delayed-announcement";
import {
  Alert,
  AssetTickerChip,
  Badge,
  Button,
  Card,
  CardContent,
  Dialog,
  DialogCloseButton,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  Drawer,
  DrawerClose,
  DrawerContent,
  DrawerDescription,
  DrawerTitle,
  EmptyState,
  Field,
  FieldLabel,
  IconButton,
  Input,
  RadioCardGroup,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Skeleton,
} from "../ui";
import {
  fixtureUserName,
  portfolioAssets,
  type AssetClass,
  type PortfolioAsset,
} from "../../fixtures/portfolio";

type FeePolicy = "portfolio" | "zero" | "fixed" | "variable";
type FeeValues = {
  maximumImpact: string;
  amount: string;
  feeRate: string;
  minFee: string;
  maxFee: string;
};

/** Quote currency of the sample portfolios. */
const compositionCurrency = "EUR";

const defaultFeeValues: FeeValues = {
  maximumImpact: "0.5",
  amount: "2.50",
  feeRate: "0.25",
  minFee: "1.00",
  maxFee: "25.00",
};

/** Shows the selected fee rule and the deterministic values behind it. */
function FeeConfigurationSummary({
  policy,
  values,
  portfolioValues = defaultFeeValues,
  onEdit,
  buttonRef,
}: {
  policy: FeePolicy;
  values: FeeValues;
  portfolioValues?: FeeValues;
  onEdit: () => void;
  buttonRef?: React.Ref<HTMLButtonElement>;
}) {
  const label = transactionFeeLabels[policy];
  const inheritedValues = portfolioValues;
  const amountOf = (raw: string) => formatFeeAmount(raw, compositionCurrency);
  const details =
    policy === "portfolio"
      ? `Maximum impact ${inheritedValues.maximumImpact}% · Amount ${amountOf(inheritedValues.amount)}`
      : policy === "fixed"
        ? `Maximum impact ${values.maximumImpact}% · Amount ${amountOf(values.amount)}`
        : policy === "variable"
          ? `Maximum impact ${values.maximumImpact}% · Fee percentage ${values.feeRate}% · Min fee ${amountOf(values.minFee)} · Max fee ${amountOf(values.maxFee)}`
          : "No transaction fees are charged";
  return (
    <div className="ds-fee-summary">
      <div className="ds-fee-summary__copy">
        <strong>{label}</strong>
        <span>{details}</span>
      </div>
      <IconButton
        ref={buttonRef}
        label="Edit transaction fees"
        variant="ghost"
        size="sm"
        onClick={onEdit}
      >
        <Pencil size={15} aria-hidden />
      </IconButton>
    </div>
  );
}

/**
 * Owns the fee policy and values of one asset together with the nested fee
 * editor overlay, so every surface that edits an asset shares one behaviour.
 */
function useAssetFeeEditor(defaultOverlayOpen = false) {
  const [policy, setPolicy] = React.useState<FeePolicy>("variable");
  const [values, setValues] = React.useState<FeeValues>(defaultFeeValues);
  const [overlayOpen, setOverlayOpen] = React.useState(defaultOverlayOpen);
  const triggerRef = React.useRef<HTMLButtonElement>(null);
  const summary = (
    <FeeConfigurationSummary
      policy={policy}
      values={values}
      portfolioValues={defaultFeeValues}
      onEdit={() => setOverlayOpen(true)}
      buttonRef={triggerRef}
    />
  );
  const overlay = (
    <TransactionFeeConfiguration
      currency={compositionCurrency}
      open={overlayOpen}
      policy={policy}
      onOpenChange={setOverlayOpen}
      onPolicyChange={setPolicy}
      onSave={(next) => {
        setPolicy(next.policy);
        setValues({
          maximumImpact: next.maximumImpact,
          amount: next.amount,
          feeRate: next.feeRate,
          minFee: next.minFee,
          maxFee: next.maxFee,
        });
      }}
      includePortfolioDefault
      portfolioDefaults={defaultFeeValues}
      finalFocus={triggerRef}
    />
  );
  return { summary, overlay, setOverlayOpen };
}

const compositionPortfolioOptions = [
  {
    label: "Core portfolio",
    value: "core",
    dayChangeRate: 0.0049,
    assets: portfolioAssets,
  },
  {
    label: "Long-term growth",
    value: "growth",
    dayChangeRate: 0.0069,
    assets: portfolioAssets.slice(0, 3),
  },
  {
    label: "Emergency fund",
    value: "emergency",
    dayChangeRate: 0.0008,
    assets: portfolioAssets.slice(4),
  },
] as const;

type CompositionPortfolio = (typeof compositionPortfolioOptions)[number];

function primaryPortfolioAsset(
  portfolio: CompositionPortfolio
): PortfolioAsset {
  return portfolio.assets[0] ?? portfolioAssets[0];
}

/** Describes the value change implied by the demo portfolio's daily rate. */
function formatOverviewDayChange(
  value: number,
  dailyRate: number,
  currency: string
): string {
  const change = value - value / (1 + dailyRate);
  const sign = dailyRate >= 0 ? "+" : "−";
  return `${sign}${formatCurrency(Math.abs(change), currency)} (${sign}${(Math.abs(dailyRate) * 100).toFixed(2)}%)`;
}

/** Selects one of the sample portfolios shared by the journey compositions. */
export function useCompositionPortfolio() {
  const [portfolioId, setPortfolioId] = React.useState("core");
  const portfolio =
    compositionPortfolioOptions.find(
      (option) => option.value === portfolioId
    ) ?? compositionPortfolioOptions[0];

  return { portfolio, setPortfolioId };
}

/** Shared selected-portfolio shell for every journey composition. */
export function PortfolioCompositionShell({
  children,
  portfolio,
  onPortfolioChange,
  selectedItem = "overview",
  onSelectItem,
  pageActions,
}: {
  children: React.ReactNode;
  portfolio: CompositionPortfolio;
  onPortfolioChange: (value: string) => void;
  selectedItem?: string;
  onSelectItem?: (item: PortfolioWorkspaceNavItem) => boolean | void;
  /** Actions of the page, offered through the phone's floating actions menu. */
  pageActions?: ReadonlyArray<FloatingActionMenuAction>;
}) {
  const [activeItem, setActiveItem] = React.useState(selectedItem);

  React.useEffect(() => {
    setActiveItem(selectedItem);
  }, [selectedItem]);

  const handleSelectItem = onSelectItem
    ? (item: PortfolioWorkspaceNavItem) => {
        setActiveItem(item.id);
        return onSelectItem(item);
      }
    : undefined;

  return (
    <PortfolioWorkspace
      userName={fixtureUserName}
      asOf="As of 2 Aug 2026"
      portfolioName={portfolio.label}
      portfolioOptions={compositionPortfolioOptions}
      onPortfolioChange={onPortfolioChange}
      selectedItem={activeItem}
      onSelectItem={handleSelectItem}
      pageActions={pageActions}
    >
      {children}
    </PortfolioWorkspace>
  );
}

const transactionFeeLabels = {
  portfolio: "Default",
  zero: "Zero",
  fixed: "Fixed",
  variable: "Variable",
} as const;

export type PortfolioFirstUseStage = "empty" | "name" | "asset" | "weights";

/** Where the setup wizard starts for a first-use stage; "weights" means it is finished. */
function setupStart(stage: PortfolioFirstUseStage) {
  const step = stage === "empty" ? 0 : stage === "name" ? 1 : 2;
  return {
    initialStep: step,
    initialDone: stage === "weights",
    initialValues: {
      ...emptySetupWizardValues,
      name: stage === "empty" ? "" : "Starter",
      assetId:
        stage === "asset" || stage === "weights"
          ? setupAssetOptions[0].id
          : null,
    },
  };
}

export interface PortfolioOverviewCompositionProps {
  state?: "empty" | "populated";
  /** Selected portfolio can be shared with an overlay composition. */
  portfolioId?: string;
  /** Updates the selected portfolio when the selector changes. */
  onPortfolioChange?: (value: string) => void;
  /** Deterministic first-use stage used by the storyboard journey boards. */
  firstUseStage?: PortfolioFirstUseStage;
  /**
   * Optional desktop-only actions rendered beside the page heading. Phones
   * reach Add asset and Invest through the floating page-actions menu.
   */
  headerActions?: React.ReactNode;
  onAddAsset?: () => void;
  /** Opens the Invest journey. */
  onInvest?: () => void;
  onEditAsset?: (assetId: string) => void;
  /** Opens the asset editor provided by the surrounding journey. */
  onOpenAssetEditor?: (assetId: string) => void;
  /** Shares target edits with a surrounding journey. */
  allocationState?: ReturnType<typeof usePortfolioAllocation>;
  /** Omits holdings removed during the surrounding journey. */
  removedAssetIds?: readonly string[];
  /** Hides page actions when the surrounding journey has no actions to offer. */
  showPageActions?: boolean;
  /** Shows the asset menu control when this journey supplies its actions. */
  showAssetMenu?: boolean;
  /** Shows a journey status message within the overview workspace. */
  notice?: React.ReactNode;
  /** The Portfolio's allocation method; it fixes the asset table's mode. */
  allocationMethod?: AllocationMode;
  /** Opens the Portfolio settings page. */
  onOpenSettings?: () => void;
  /** Opens the Edit {Class} dialog on first render (Canvas stories). */
  defaultEditClass?: AssetClass;
  /** Opens the asset edit dialog for this asset id on first render (Canvas stories). */
  defaultEditAssetId?: string;
  onAssetMenu?: (assetId: string) => void;
  onSetupStepSelect?: (stepId: SetupWizardStepId) => void;
  onSetupContinue?: (details: PortfolioSetupContinueDetails) => void;
  /** Announced when the setup asset search changes. Defaults to "N results". */
  resultCountText?: ResultCountText;
}

/** The overview hub shown in the portfolio journey boards. */
export function PortfolioOverviewComposition({
  state = "populated",
  portfolioId,
  onPortfolioChange,
  firstUseStage = "empty",
  headerActions,
  onAddAsset = () => undefined,
  onInvest = () => undefined,
  onEditAsset,
  onOpenAssetEditor,
  allocationState,
  removedAssetIds = [],
  showPageActions = true,
  showAssetMenu = true,
  notice,
  allocationMethod = "simple",
  onOpenSettings,
  defaultEditClass,
  defaultEditAssetId,
  onAssetMenu = () => undefined,
  onSetupStepSelect,
  onSetupContinue,
  resultCountText,
}: PortfolioOverviewCompositionProps) {
  const [uncontrolledPortfolioId, setUncontrolledPortfolioId] =
    React.useState("core");
  const selectedPortfolioId = portfolioId ?? uncontrolledPortfolioId;
  const portfolio =
    compositionPortfolioOptions.find(
      (option) => option.value === selectedPortfolioId
    ) ?? compositionPortfolioOptions[0];
  const handlePortfolioChange = (nextPortfolioId: string) => {
    setUncontrolledPortfolioId(nextPortfolioId);
    onPortfolioChange?.(nextPortfolioId);
  };
  const holdings = useEditedHoldings(portfolioAssets);
  const localAllocation = usePortfolioAllocation(
    holdings.assets,
    allocationMethod
  );
  const allocation = allocationState ?? localAllocation;
  const { switchToSimple, switchToStrategic } = allocation;
  // Switching by prop uses the class targets the current weights imply, so
  // Simple edits carry over to Strategic.
  const classTargetsRef = React.useRef(
    classTargetsFromAssets(allocation.assets)
  );
  classTargetsRef.current = classTargetsFromAssets(allocation.assets);
  const methodRef = React.useRef(allocation.method);
  methodRef.current = allocation.method;
  React.useEffect(() => {
    // Follow the method prop when a story changes it after mount.
    if (methodRef.current === allocationMethod) return;
    if (allocationMethod === "simple") switchToSimple();
    else switchToStrategic(classTargetsRef.current);
  }, [allocationMethod, switchToSimple, switchToStrategic]);
  const strategic = allocation.method === "strategic";
  const portfolioAssetIds = portfolio.assets.map((asset) => asset.id);
  const portfolioAllocationAssets = allocation.assets.filter(
    (asset) =>
      portfolioAssetIds.includes(asset.id) &&
      !removedAssetIds.includes(asset.id)
  );
  const [editClass, setEditClass] = React.useState<AssetClass | null>(
    defaultEditClass ?? null
  );
  const [editAssetId, setEditAssetId] = React.useState(
    defaultEditAssetId ?? portfolioAssets[0].id
  );
  const [editAssetOpen, setEditAssetOpen] = React.useState(
    defaultEditAssetId !== undefined
  );
  const assetFees = useAssetFeeEditor();
  const classFocus = useReturnFocus();
  const assetFocus = useReturnFocus();
  const editedAsset =
    allocation.assets.find((asset) => asset.id === editAssetId) ??
    allocation.assets[0];
  const headerId = React.useId();
  const holdingsRef = React.useRef<HTMLDivElement>(null);
  const start = setupStart(firstUseStage);
  const setup = usePortfolioSetup({
    ...start,
    allocationMode: allocation.method,
    onContinue: onSetupContinue,
    onStepSelect: onSetupStepSelect,
    onFinish: () => {
      // The card unmounts, so focus moves to the page heading.
      window.requestAnimationFrame(() =>
        document.getElementById(headerId)?.focus()
      );
    },
  });

  const isFirstUse = state === "empty";
  const hasFirstAsset = isFirstUse
    ? setup.completedCount >= 2 || setup.done
    : portfolioAllocationAssets.length > 0;
  const firstAsset =
    allocation.assets.find((asset) => asset.id === setup.values.assetId) ??
    portfolioAllocationAssets[0];
  const overviewAssets = isFirstUse
    ? hasFirstAsset && firstAsset
      ? [firstAsset]
      : []
    : portfolioAllocationAssets;
  const largestDriftAsset =
    overviewAssets.reduce<PortfolioAsset | null>(
      (largestGap, asset) =>
        !largestGap || Math.abs(asset.driftPp) > Math.abs(largestGap.driftPp)
          ? asset
          : largestGap,
      null
    ) ?? primaryPortfolioAsset(portfolio);
  const {
    groups: classGroups,
    totalValue: portfolioValue,
    currency,
  } = buildPortfolioAssetSummary(
    portfolioAllocationAssets,
    strategic ? allocation.allocation : undefined
  );
  const cashBalance =
    classGroups.find((group) => group.assetClass === "cash")?.value ?? 0;
  // Strategic diagnostics use class targets, while Simple uses asset targets.
  const largestClassGap = (strategic ? classGroups : []).reduce<
    (typeof classGroups)[number] | null
  >(
    (best, group) =>
      !best || Math.abs(group.driftPp) > Math.abs(best.driftPp) ? group : best,
    null
  );
  const diagnosticDrift = largestClassGap
    ? largestClassGap.driftPp
    : largestDriftAsset.driftPp;
  const diagnosticState = driftState(diagnosticDrift);
  const diagnostic = {
    name: largestClassGap ? largestClassGap.label : largestDriftAsset.name,
    driftPp: diagnosticDrift,
    status:
      diagnosticState === "on-target" ? ("within" as const) : diagnosticState,
  };
  const firstHolding = overviewAssets[0];
  const dayChangeTrend =
    portfolio.dayChangeRate > 0
      ? "positive"
      : portfolio.dayChangeRate < 0
        ? "negative"
        : "neutral";
  const displayedValue =
    isFirstUse && firstHolding ? firstHolding.value : portfolioValue;
  const displayedCurrency = isFirstUse
    ? (firstHolding?.currency ?? currency)
    : currency;

  // The table follows the Portfolio's allocation method; it has no mode switch.
  const collectionProps = {
    mode: allocation.method,
    showModeToggle: false,
    targets: strategic ? allocation.allocation : undefined,
    onEditClass: strategic
      ? (assetClass: AssetClass) => {
          classFocus.remember();
          setEditClass(assetClass);
        }
      : undefined,
    onEdit: (asset: PortfolioAsset) => {
      if (onOpenAssetEditor) {
        onOpenAssetEditor(asset.id);
        onEditAsset?.(asset.id);
        return;
      }
      assetFocus.remember();
      setEditAssetId(asset.id);
      setEditAssetOpen(true);
      onEditAsset?.(asset.id);
    },
    onMenu: showAssetMenu
      ? (asset: PortfolioAsset) => onAssetMenu(asset.id)
      : undefined,
  };

  return (
    <PortfolioCompositionShell
      portfolio={portfolio}
      onPortfolioChange={handlePortfolioChange}
      selectedItem="overview"
      onSelectItem={(item) => {
        if (!showPageActions) return false;
        if (item.id === "invest") {
          onInvest();
          return true;
        }
        if (item.id === "settings" && onOpenSettings) {
          onOpenSettings();
          return true;
        }
        return false;
      }}
      pageActions={
        showPageActions
          ? [
              {
                label: "Add asset",
                icon: <Plus aria-hidden />,
                primary: true,
                onClick: onAddAsset,
              },
              {
                label: "Invest",
                icon: <TrendingUp aria-hidden />,
                onClick: onInvest,
              },
            ]
          : undefined
      }
    >
      <PageHeader
        id={headerId}
        tabIndex={-1}
        className="ds-page-header--overview"
        title={portfolio.label}
        description={
          <span className="ds-overview-meta">
            As of 2 Aug 2026 <span aria-hidden>·</span>{" "}
            <Badge>{strategic ? "Strategic" : "Simple"}</Badge>
          </span>
        }
        actions={
          <div className="ds-overview-header-actions">
            {showPageActions ? (
              <div className="ds-overview-header-actions__desktop">
                {headerActions ?? (
                  <>
                    <Button onClick={onAddAsset}>Add asset</Button>
                    <Button variant="outline" onClick={onInvest}>
                      Invest
                    </Button>
                  </>
                )}
              </div>
            ) : null}
            {onOpenSettings ? (
              <IconButton
                label="Open portfolio settings"
                variant="ghost"
                onClick={onOpenSettings}
              >
                <Settings size={18} aria-hidden />
              </IconButton>
            ) : null}
          </div>
        }
      />
      {notice}
      <section
        className="ds-overview-summary"
        aria-label="Portfolio value"
        data-placeholder={!hasFirstAsset || undefined}
      >
        <div className="ds-overview-summary__current">
          <span>Current value</span>
          <strong>
            {hasFirstAsset
              ? formatCurrency(displayedValue, displayedCurrency)
              : "—"}
          </strong>
          {!hasFirstAsset ? (
            <small>Add an asset to see your portfolio value</small>
          ) : null}
        </div>
        <div className="ds-overview-summary__figure">
          <span>Day change</span>
          <strong
            className={cn(
              hasFirstAsset &&
                dayChangeTrend === "positive" &&
                "ds-overview-summary__positive",
              hasFirstAsset &&
                dayChangeTrend === "negative" &&
                "ds-overview-summary__negative"
            )}
          >
            {hasFirstAsset
              ? formatOverviewDayChange(
                  displayedValue,
                  portfolio.dayChangeRate,
                  displayedCurrency
                )
              : "—"}
          </strong>
          {!hasFirstAsset ? (
            <small>Available after your first asset</small>
          ) : null}
        </div>
        {!isFirstUse && hasFirstAsset ? (
          <div className="ds-overview-summary__figure">
            <span>Cash balance</span>
            <strong>{formatCurrency(cashBalance, currency)}</strong>
          </div>
        ) : null}
      </section>
      {!isFirstUse && hasFirstAsset ? (
        <PortfolioValueHistory
          key={portfolio.value}
          observations={buildSamplePortfolioValueHistory(
            portfolio.value,
            portfolioValue
          )}
          currency={currency}
          caption="Sample history for this demo portfolio."
        />
      ) : null}
      {!isFirstUse && hasFirstAsset && strategic ? (
        <section
          className="ds-overview-allocation"
          aria-label="Current vs class target"
        >
          <h2>Current vs class target</h2>
          <div className="ds-overview-allocation__groups">
            {classGroups.map((group) => {
              const status = driftState(group.driftPp);
              return (
                <div
                  className="ds-overview-allocation__group"
                  data-asset-class={group.assetClass}
                  key={group.assetClass}
                >
                  <span className="ds-overview-allocation__label">
                    <AssetClassDot /> {group.label}
                  </span>
                  <strong>
                    {formatPercent(group.currentWeight)} →{" "}
                    {formatPercent(group.targetWeight)}
                  </strong>
                  <span className="ds-overview-allocation__drift">
                    {formatDrift(group.driftPp)}
                    {status === "on-target" ? (
                      <span className="ds-sr-only">, within target</span>
                    ) : (
                      <span>
                        {status === "over"
                          ? " · Above target"
                          : " · Below target"}
                      </span>
                    )}
                  </span>
                </div>
              );
            })}
          </div>
        </section>
      ) : null}
      {state === "empty" ? (
        <>
          <PortfolioSetupWizard
            setup={setup}
            resultCountText={resultCountText}
          />
          {hasFirstAsset ? (
            <PortfolioAssetCollection
              assets={overviewAssets}
              presentation="overview"
              {...collectionProps}
            />
          ) : null}
        </>
      ) : (
        <>
          {hasFirstAsset ? (
            <div
              className={cn(
                "ds-overview-diagnostic",
                diagnostic.status === "within" &&
                  "ds-overview-diagnostic--within"
              )}
            >
              <DriftDiagnostic
                assetName={diagnostic.name}
                driftPp={diagnostic.driftPp}
                status={diagnostic.status}
                onReview={() => {
                  const investmentsHeading =
                    holdingsRef.current?.querySelector<HTMLElement>(
                      "[data-focus-fallback]"
                    );
                  investmentsHeading?.focus({ preventScroll: true });
                  investmentsHeading?.scrollIntoView({ block: "start" });
                }}
              />
            </div>
          ) : null}
          <div ref={holdingsRef}>
            <PortfolioAssetCollection
              assets={overviewAssets}
              presentation="overview"
              {...collectionProps}
            />
          </div>
        </>
      )}
      <EditAssetClassDialog
        open={editClass !== null}
        onOpenChange={(next) => {
          if (!next) setEditClass(null);
        }}
        assetClass={editClass ?? "equities"}
        finalFocus={classFocus.finalFocus}
        assets={portfolioAllocationAssets}
        allocation={allocation.allocation}
        onSave={(weight) => {
          if (editClass) allocation.setClassWeight(editClass, weight);
        }}
      />
      {editedAsset ? (
        <EditPortfolioAssetDialog
          open={editAssetOpen}
          onOpenChange={setEditAssetOpen}
          asset={editedAsset}
          assets={portfolioAllocationAssets}
          finalFocus={assetFocus.finalFocus}
          method={allocation.method}
          allocation={allocation.allocation}
          feeSummary={assetFees.summary}
          onSave={({ weight, ...holding }) => {
            holdings.saveHoldingEdit(editedAsset.id, holding);
            if (weight.method === "strategic") {
              allocation.setAssetShare(editedAsset.id, weight.share);
            } else {
              allocation.setAbsoluteWeight(
                editedAsset.id,
                weight.absoluteWeight
              );
            }
          }}
        />
      ) : null}
      {assetFees.overlay}
    </PortfolioCompositionShell>
  );
}

export type AddAssetState =
  | "entry"
  | "loading"
  | "search-results"
  | "empty"
  | "error"
  | "unpriced"
  | "edit";

export interface AddAssetCompositionProps {
  state?: AddAssetState;
  /** Opened by default only for focused interactive state stories. */
  open?: boolean;
  /**
   * The Portfolio's allocation method. Simple asks for an absolute target
   * weight; Strategic asks for the asset's share of its class.
   */
  allocationMethod?: AllocationMode;
  /** Announced when the asset search changes. Defaults to "N results". */
  resultCountText?: ResultCountText;
  /** Announced while the asset search runs. Defaults to "Searching assets". */
  searchingText?: string;
  /**
   * Called with what the investor entered when they add an asset. The sample
   * search only offers assets already held, so no row is added.
   */
  onAssetAdded?: (added: AddedPortfolioAsset) => void;
}

const searchableAssets = portfolioAssets.filter(
  (asset) => asset.assetClass !== "cash"
);

/** Search the Storybook asset catalogue by name or ticker. */
function findMatchingAssetFixtures(query: string) {
  const searchTerm = query.trim().toLowerCase();
  return searchTerm
    ? searchableAssets.filter(
        (asset) =>
          asset.name.toLowerCase().includes(searchTerm) ||
          asset.ticker.toLowerCase().includes(searchTerm)
      )
    : [];
}

/** Provide representative queries for the search state stories. */
function initialAssetSearchQuery(state: AddAssetState): string {
  if (state === "search-results") return "e";
  if (state === "empty") return "unknown";
  if (state === "error") return "VW";
  return "";
}

function SearchResultCard({
  asset,
  selected = false,
  onSelect,
}: {
  asset: (typeof portfolioAssets)[number];
  selected?: boolean;
  onSelect?: () => void;
}) {
  return (
    <Button
      type="button"
      variant="ghost"
      className="ds-search-result"
      pressed={selected}
      onClick={onSelect}
    >
      <span className="ds-search-result__copy">
        <AssetTickerChip ticker={asset.ticker} />
        <strong>{asset.name}</strong>
        <small>{formatAssetClass(asset)}</small>
      </span>
      <span className="ds-search-result__price">
        {formatCurrency(asset.price, asset.currency)}
      </span>
    </Button>
  );
}

/** Add-asset search and configuration stages used by the Storybook journey. */
export function AddAssetComposition({
  state = "entry",
  open = state !== "entry",
  allocationMethod = "simple",
  resultCountText = formatResultCount,
  searchingText = "Searching assets",
  onAssetAdded,
}: AddAssetCompositionProps) {
  const [portfolioId, setPortfolioId] = React.useState("core");
  const portfolio =
    compositionPortfolioOptions.find(
      (option) => option.value === portfolioId
    ) ?? compositionPortfolioOptions[0];
  const [searchState, setSearchState] = React.useState<AddAssetState>(state);
  const [overlayOpen, setOverlayOpen] = React.useState(open);
  const isMobile = useNarrowViewport();
  const [searchValue, setSearchValue] = React.useState(() =>
    initialAssetSearchQuery(state)
  );
  const [selectedAssetId, setSelectedAssetId] = React.useState<string | null>(
    state === "edit" ? (portfolio.assets[0]?.id ?? portfolioAssets[0].id) : null
  );
  const [feePolicy, setFeePolicy] = React.useState<FeePolicy>("portfolio");
  const [feeValues, setFeeValues] = React.useState<FeeValues>(defaultFeeValues);
  const [feeOverlayOpen, setFeeOverlayOpen] = React.useState(false);
  const feeTriggerRef = React.useRef<HTMLButtonElement>(null);
  const searchInputRef = React.useRef<HTMLInputElement>(null);
  const assetHeadingRef = React.useRef<HTMLHeadingElement>(null);
  const pendingFocus = React.useRef<"search" | "details" | null>(null);
  const portfolioAsset =
    portfolio.assets.find((asset) => asset.id === selectedAssetId) ??
    portfolioAssets.find((asset) => asset.id === selectedAssetId) ??
    primaryPortfolioAsset(portfolio);
  const isEdit = searchState === "edit" || selectedAssetId !== null;
  const classTargetFor = (assetClass: AssetClass) =>
    portfolioAssets
      .filter((asset) => asset.assetClass === assetClass)
      .reduce((sum, asset) => sum + asset.targetWeight, 0) || 100;
  const matchingAssets = findMatchingAssetFixtures(searchValue);
  const showResults =
    searchState === "search-results" && matchingAssets.length > 0;
  const hasNoResults =
    searchState === "empty" ||
    (searchState === "search-results" && matchingAssets.length === 0);
  // How many assets the search pane lists; undefined when there is nothing to
  // count: entry, edit, loading and error, which announces itself.
  const resultCount = showResults
    ? matchingAssets.length
    : searchState === "unpriced"
      ? 1
      : hasNoResults
        ? 0
        : undefined;

  let searchAnnouncement = "";
  if (searchState === "loading") searchAnnouncement = searchingText;
  else if (resultCount !== undefined) {
    searchAnnouncement = resultCountText(resultCount);
  }
  const announcement = useDelayedAnnouncement(searchAnnouncement);

  React.useEffect(() => {
    setSearchState(state);
    setSearchValue(initialAssetSearchQuery(state));
    setSelectedAssetId(
      state === "edit"
        ? (portfolio.assets[0]?.id ?? portfolioAssets[0].id)
        : null
    );
  }, [state]);

  React.useEffect(() => {
    setOverlayOpen(open);
  }, [open]);

  React.useEffect(() => {
    if (pendingFocus.current === "details" && isEdit) {
      assetHeadingRef.current?.focus();
    } else if (pendingFocus.current === "search" && !isEdit) {
      searchInputRef.current?.focus();
    } else {
      return;
    }
    pendingFocus.current = null;
  }, [isEdit]);

  const handleOverlayOpenChange = (nextOpen: boolean) => {
    setOverlayOpen(nextOpen);
    if (!nextOpen) {
      setSelectedAssetId(null);
      setSearchState("entry");
      setSearchValue("");
    }
  };

  const openAddAsset = () => {
    setSelectedAssetId(null);
    setSearchState("entry");
    setSearchValue("");
    setOverlayOpen(true);
  };

  const handleFeePolicyChange = (nextPolicy: FeePolicy) => {
    setFeePolicy(nextPolicy);
  };

  const handleSearch = (value: string) => {
    setSearchValue(value);
    setSearchState(value.trim() ? "search-results" : "entry");
    setSelectedAssetId(null);
  };

  const handleSelectResult = (assetId: string) => {
    pendingFocus.current = "details";
    setSelectedAssetId(assetId);
    setSearchState("edit");
  };

  const searchPane = (
    <section
      className="ds-add-asset-overlay__search"
      aria-label="Search assets"
    >
      <Field>
        <FieldLabel htmlFor="asset-search">Search by name or ticker</FieldLabel>
        <div className="ds-input-with-icon">
          <Search size={16} aria-hidden />
          <Input
            ref={searchInputRef}
            id="asset-search"
            value={searchValue}
            onChange={(event) => handleSearch(event.target.value)}
            placeholder="Search ETFs and more"
          />
        </div>
      </Field>
      {/* Stays mounted so that each change of the search is announced. */}
      <p className="ds-sr-only" role="status">
        {announcement}
      </p>
      {searchState === "loading" ? (
        <div className="ds-story-stack">
          <Skeleton />
          <Skeleton />
          <Skeleton />
        </div>
      ) : null}
      {showResults ? (
        <section
          className="ds-search-results"
          aria-label="Asset search results"
        >
          {matchingAssets.map((asset) => (
            <SearchResultCard
              key={asset.id}
              asset={asset}
              selected={asset.id === selectedAssetId}
              onSelect={() => handleSelectResult(asset.id)}
            />
          ))}
        </section>
      ) : null}
      {hasNoResults ? (
        <EmptyState
          title="No assets found"
          description="Check the name or ticker and try another search."
        />
      ) : null}
      {searchState === "error" ? (
        <Alert variant="destructive">
          <CircleAlert size={18} aria-hidden />
          <div>
            <strong>Search could not be completed</strong>
            <p>Your search is still available.</p>
            <Button
              variant="outline"
              onClick={() => {
                searchInputRef.current?.focus();
                setSearchState(searchValue.trim() ? "search-results" : "entry");
              }}
            >
              Retry search
            </Button>
          </div>
        </Alert>
      ) : null}
      {searchState === "unpriced" ? (
        <Card className="ds-search-result-card">
          <CardContent>
            <AssetTickerChip ticker="VWCE.DE" />
            <p className="ds-description ds-allocation-note">
              Vanguard FTSE All-World UCITS ETF
            </p>
            <Badge variant="warning">Price unavailable</Badge>
          </CardContent>
        </Card>
      ) : null}
    </section>
  );

  const assetDetails = (
    <section
      className="ds-add-asset-overlay__details"
      aria-label="Asset details"
    >
      <AddAssetDetails
        key={portfolioAsset.id}
        asset={portfolioAsset}
        headingRef={assetHeadingRef}
        allocationMethod={allocationMethod}
        initialTargetWeight={
          allocationMethod === "strategic"
            ? (portfolioAsset.targetWeight /
                classTargetFor(portfolioAsset.assetClass)) *
              100
            : portfolioAsset.targetWeight
        }
        feeSummary={
          <FeeConfigurationSummary
            policy={feePolicy}
            values={feeValues}
            portfolioValues={defaultFeeValues}
            onEdit={() => setFeeOverlayOpen(true)}
            buttonRef={feeTriggerRef}
          />
        }
        onBack={() => {
          pendingFocus.current = "search";
          setSelectedAssetId(null);
          setSearchState(searchValue.trim() ? "search-results" : "entry");
        }}
        onAdd={(added) => {
          onAssetAdded?.(added);
          handleOverlayOpenChange(false);
        }}
      />
    </section>
  );

  return (
    <>
      <PortfolioOverviewComposition
        state="populated"
        portfolioId={portfolioId}
        onPortfolioChange={setPortfolioId}
        onAddAsset={openAddAsset}
        allocationMethod={allocationMethod}
      />
      {isMobile ? (
        <Drawer open={overlayOpen} onOpenChange={handleOverlayOpenChange}>
          <DrawerContent className="ds-add-asset-drawer">
            <div className="ds-add-asset-overlay__header">
              <div>
                <DrawerTitle>Add an asset</DrawerTitle>
                <DrawerDescription>
                  {isEdit
                    ? `Review the asset and set its target weight in ${portfolio.label}.`
                    : `Search for an investment to add to ${portfolio.label}.`}
                </DrawerDescription>
              </div>
              <DrawerClose
                render={
                  <IconButton label="Close add asset" variant="ghost">
                    <X aria-hidden />
                  </IconButton>
                }
              />
            </div>
            <div
              className="ds-add-asset-overlay__body"
              data-editing={isEdit || undefined}
            >
              {isEdit ? assetDetails : searchPane}
            </div>
          </DrawerContent>
        </Drawer>
      ) : (
        <Dialog open={overlayOpen} onOpenChange={handleOverlayOpenChange}>
          <DialogContent className="ds-add-asset-dialog">
            <DialogHeader className="ds-add-asset-overlay__header">
              <div>
                <DialogTitle>Add an asset</DialogTitle>
                <DialogDescription>
                  {isEdit
                    ? `Review the asset and set its target weight in ${portfolio.label}.`
                    : `Search for an investment to add to ${portfolio.label}.`}
                </DialogDescription>
              </div>
              <DialogCloseButton />
            </DialogHeader>
            <div
              className="ds-add-asset-overlay__body"
              data-editing={isEdit || undefined}
            >
              {isEdit ? assetDetails : searchPane}
            </div>
          </DialogContent>
        </Dialog>
      )}
      <TransactionFeeConfiguration
        currency={compositionCurrency}
        open={feeOverlayOpen}
        policy={feePolicy}
        onOpenChange={setFeeOverlayOpen}
        onPolicyChange={handleFeePolicyChange}
        onSave={(values) => {
          setFeePolicy(values.policy);
          setFeeValues({
            maximumImpact: values.maximumImpact,
            amount: values.amount,
            feeRate: values.feeRate,
            minFee: values.minFee,
            maxFee: values.maxFee,
          });
        }}
        includePortfolioDefault
        portfolioDefaults={defaultFeeValues}
        finalFocus={feeTriggerRef}
      />
    </>
  );
}

export type EditAssetStage = "details" | "fees" | "remove";

export interface EditRemoveAssetCompositionProps {
  state?: "editing" | "saved" | "error" | "remove-confirmation";
  stage?: EditAssetStage;
  open?: boolean;
  /**
   * The Portfolio's allocation method. Simple edits one absolute target
   * weight and lists only the edited asset; Strategic edits the asset's share
   * of its class and lists the whole portfolio so the class is complete.
   */
  allocationMethod?: AllocationMode;
}

function RemoveAssetDialog({
  asset,
  open,
  onOpenChange,
  onRemove,
  finalFocus,
}: {
  asset: PortfolioAsset;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onRemove: () => void;
  finalFocus: React.ComponentProps<typeof ResponsiveOverlay>["finalFocus"];
}) {
  return (
    <ResponsiveOverlay
      open={open}
      onOpenChange={onOpenChange}
      className="ds-remove-dialog"
      layer="nested"
      finalFocus={finalFocus}
      closeLabel="remove asset confirmation"
      title={`Remove ${asset.ticker} from this portfolio?`}
      description={`This asset has a target weight of ${asset.targetWeight.toFixed(1)}% and a current holding value of ${formatCurrency(asset.value, asset.currency)}. Removing it also removes its holding details and target weight from this portfolio.`}
      footer={
        <Button variant="destructive" onClick={onRemove}>
          Remove asset
        </Button>
      }
    >
      <div className="ds-remove-dialog__identity">
        <CircleAlert size={18} aria-hidden />
        <span>{asset.name}</span>
        <AssetTickerChip ticker={asset.ticker} />
      </div>
    </ResponsiveOverlay>
  );
}

/** Edit, fee configuration, and destructive removal stages for one asset. */
export function EditRemoveAssetComposition({
  state = "editing",
  stage = state === "remove-confirmation" ? "remove" : "details",
  open = false,
  allocationMethod = "simple",
}: EditRemoveAssetCompositionProps) {
  const { portfolio, setPortfolioId } = useCompositionPortfolio();
  const holdings = useEditedHoldings(portfolioAssets);
  const allocation = usePortfolioAllocation(holdings.assets, allocationMethod);
  const primaryId = primaryPortfolioAsset(portfolio).id;
  const [editingId, setEditingId] = React.useState(primaryId);
  const portfolioAsset =
    allocation.assets.find((asset) => asset.id === editingId) ??
    allocation.assets[0];
  const [saved, setSaved] = React.useState(state === "saved");
  const [removedAssetIds, setRemovedAssetIds] = React.useState<
    Record<string, string[]>
  >({});
  const portfolioRemovedAssetIds = removedAssetIds[portfolio.value] ?? [];
  const [removedTicker, setRemovedTicker] = React.useState<string | null>(null);
  const [editOpen, setEditOpen] = React.useState(stage === "details" && open);
  const [removeOpen, setRemoveOpen] = React.useState(
    state === "remove-confirmation" || stage === "remove"
  );
  const fees = useAssetFeeEditor(stage === "fees");
  const { setOverlayOpen: setFeeOverlayOpen } = fees;
  const editFocus = useReturnFocus();
  const removeFocus = useReturnFocus();
  const removalConfirmed = React.useRef(false);
  const portfolioAllocationAssets = allocation.assets.filter(
    (asset) =>
      portfolio.assets.some((candidate) => candidate.id === asset.id) &&
      !portfolioRemovedAssetIds.includes(asset.id)
  );
  React.useEffect(() => {
    setEditOpen(stage === "details" && open);
    setFeeOverlayOpen(stage === "fees");
    setRemoveOpen(state === "remove-confirmation" || stage === "remove");
  }, [open, stage, state, setFeeOverlayOpen]);

  const handleEditOpenChange = (nextOpen: boolean) => {
    setEditOpen(nextOpen);
  };

  const openEditDialog = (assetId: string) => {
    editFocus.remember();
    setRemovedTicker(null);
    setSaved(false);
    setEditingId(assetId);
    setEditOpen(true);
  };
  const notice = (
    <>
      {state === "saved" || saved ? (
        <Alert variant="success" className="ds-edit-remove-asset__save-alert">
          <Check size={18} aria-hidden />
          <strong>Asset changes saved</strong>
        </Alert>
      ) : null}
      {removedTicker ? (
        <Alert variant="success" className="ds-edit-remove-asset__save-alert">
          <Check size={18} aria-hidden />
          <strong>{removedTicker} removed from the portfolio</strong>
        </Alert>
      ) : null}
      {state === "error" ? (
        <Alert
          variant="destructive"
          className="ds-edit-remove-asset__save-alert"
        >
          <CircleAlert size={18} aria-hidden />
          <div>
            <strong>Could not save asset changes</strong>
            <p>Open the asset editor and try saving again.</p>
          </div>
        </Alert>
      ) : null}
    </>
  );
  return (
    <>
      <PortfolioOverviewComposition
        portfolioId={portfolio.value}
        onPortfolioChange={(value) => {
          setPortfolioId(value);
          setRemovedTicker(null);
          setSaved(false);
        }}
        allocationMethod={allocation.method}
        allocationState={allocation}
        removedAssetIds={portfolioRemovedAssetIds}
        onOpenAssetEditor={openEditDialog}
        showPageActions={false}
        showAssetMenu={false}
        notice={notice}
      />
      <EditPortfolioAssetDialog
        open={editOpen}
        onOpenChange={handleEditOpenChange}
        asset={portfolioAsset}
        assets={portfolioAllocationAssets}
        finalFocus={editFocus.finalFocus}
        method={allocation.method}
        allocation={allocation.allocation}
        feeSummary={fees.summary}
        onRemove={() => {
          removeFocus.remember();
          removalConfirmed.current = false;
          setRemoveOpen(true);
        }}
        onSave={({ weight, ...holding }) => {
          holdings.saveHoldingEdit(portfolioAsset.id, holding);
          if (weight.method === "strategic") {
            allocation.setAssetShare(portfolioAsset.id, weight.share);
          } else {
            allocation.setAbsoluteWeight(
              portfolioAsset.id,
              weight.absoluteWeight
            );
          }
          setSaved(true);
        }}
      />
      {fees.overlay}
      <RemoveAssetDialog
        asset={portfolioAsset}
        open={removeOpen}
        onOpenChange={setRemoveOpen}
        finalFocus={() =>
          removalConfirmed.current
            ? editFocus.finalFocus()
            : removeFocus.finalFocus()
        }
        onRemove={() => {
          removalConfirmed.current = true;
          setRemoveOpen(false);
          setEditOpen(false);
          setRemovedAssetIds((current) => ({
            ...current,
            [portfolio.value]: [
              ...(current[portfolio.value] ?? []),
              portfolioAsset.id,
            ],
          }));
          setRemovedTicker(portfolioAsset.ticker);
        }}
      />
    </>
  );
}

export interface PortfolioSettingsCompositionProps {
  saveState?: "idle" | "success" | "error";
  /** The Portfolio's saved allocation method when the page opens. */
  allocationMethod?: AllocationMode;
  /** The method card selected when the page opens; defaults to the saved method. */
  initialSelection?: AllocationMode;
  /** Opens the Set your asset class weights dialog on first render (Canvas stories). */
  classWeightsOpen?: boolean;
  /** Class weights the dialog opens with; defaults to the weights implied by the asset targets. */
  classWeightsInitial?: ClassWeights;
  /** Returns to the Portfolio page. */
  onGoToPortfolio?: () => void;
}

const driftBandOptions = ["±2 pp", "±5 pp", "±10 pp"] as const;

/**
 * Portfolio settings: the allocation method, one Portfolio-wide drift band and
 * the transaction fees. Moving to Strategic opens the dialog that sets every
 * asset class weight at once; the method only changes when that dialog is saved.
 */
export function PortfolioSettingsComposition({
  saveState = "idle",
  allocationMethod = "simple",
  initialSelection,
  classWeightsOpen = false,
  classWeightsInitial,
  onGoToPortfolio = () => undefined,
}: PortfolioSettingsCompositionProps) {
  const { portfolio, setPortfolioId } = useCompositionPortfolio();
  const settingsHeadingId = React.useId();
  const allocation = usePortfolioAllocation(portfolioAssets, allocationMethod);
  const [selected, setSelected] = React.useState<AllocationMode>(
    initialSelection ?? allocationMethod
  );
  const [weightsOpen, setWeightsOpen] = React.useState(classWeightsOpen);
  const [localSaveState, setLocalSaveState] = React.useState<"success" | null>(
    null
  );
  const [settingsFeePolicy, setSettingsFeePolicy] = React.useState<
    "zero" | "fixed" | "variable"
  >("zero");
  const [settingsFeeValues, setSettingsFeeValues] =
    React.useState<FeeValues>(defaultFeeValues);
  const [driftBand, setDriftBand] = React.useState<string>("±5 pp");
  React.useEffect(() => setWeightsOpen(classWeightsOpen), [classWeightsOpen]);
  const requestedSaveState = localSaveState ?? saveState;
  const weightsFocus = useReturnFocus();
  const classWeightsSavedRef = React.useRef(false);

  const hasFeeErrors =
    Object.keys(checkTransactionFees(settingsFeePolicy, settingsFeeValues))
      .length > 0;
  const handleSave = () => {
    // The fee fields show what to correct.
    if (hasFeeErrors) return;
    if (selected === "strategic" && allocation.method === "simple") {
      weightsFocus.remember();
      setWeightsOpen(true);
      return;
    }
    if (selected === "simple" && allocation.method === "strategic") {
      allocation.switchToSimple();
    }
    setLocalSaveState("success");
  };

  // A "saved" message must not stand beside a fee that needs correcting.
  const visibleSaveState =
    hasFeeErrors && requestedSaveState === "success"
      ? null
      : requestedSaveState;

  return (
    <PortfolioCompositionShell
      portfolio={portfolio}
      onPortfolioChange={setPortfolioId}
      selectedItem="settings"
      pageActions={[
        {
          label: "Save changes",
          icon: <Check aria-hidden />,
          primary: true,
          onClick: handleSave,
        },
        ...(allocation.method === "strategic"
          ? [
              {
                label: "Review strategic allocation",
                icon: <Compass aria-hidden />,
                onClick: onGoToPortfolio,
              },
            ]
          : []),
      ]}
    >
      <PageHeader
        className="ds-settings-page__header"
        title="Portfolio settings"
        description={`Set target weights, the drift band and transaction fees for ${portfolio.label}.`}
        actions={
          <Button variant="outline" onClick={onGoToPortfolio}>
            <ArrowLeft size={16} aria-hidden /> Back to {portfolio.label}
          </Button>
        }
      />
      {visibleSaveState === "success" ? (
        <Alert variant="success">
          <Check size={18} aria-hidden />
          <strong>Portfolio settings saved</strong>
        </Alert>
      ) : null}
      {visibleSaveState === "error" ? (
        <Alert variant="destructive">
          <CircleAlert size={18} aria-hidden />
          <div>
            <strong>Could not save portfolio settings</strong>
            <p>Try saving your changes again.</p>
          </div>
        </Alert>
      ) : null}
      <Card className="ds-settings-page" variant="ghost">
        <CardContent>
          <div className="ds-settings-page__sections">
            <section
              className="ds-settings-page__section"
              aria-labelledby={`${settingsHeadingId}-allocation`}
            >
              <div className="ds-settings-page__intro">
                <h2 id={`${settingsHeadingId}-allocation`}>
                  Allocation method
                </h2>
                <p>Choose how this portfolio sets target weights.</p>
              </div>
              <div className="ds-settings-page__controls">
                <RadioCardGroup
                  label="Allocation method"
                  value={selected}
                  onValueChange={(value) =>
                    setSelected(value as AllocationMode)
                  }
                  options={[
                    {
                      value: "simple",
                      title: "Simple",
                      description:
                        "One target weight per asset. Weights across all assets total 100%.",
                    },
                    {
                      value: "strategic",
                      title: "Strategic",
                      description:
                        "Targets per asset class, then each asset's share inside its class.",
                    },
                  ]}
                />
                {selected === "strategic" &&
                allocation.method === "strategic" ? (
                  <Alert variant="info">
                    <Info size={18} aria-hidden />
                    <span>
                      Class weights and asset shares are edited from the
                      Portfolio page. Use the edit icon on a class row.{" "}
                      <Button variant="link" onClick={onGoToPortfolio}>
                        Go to Portfolio
                      </Button>
                    </span>
                  </Alert>
                ) : null}
                {selected === "strategic" && allocation.method === "simple" ? (
                  <Alert variant="info">
                    <Info size={18} aria-hidden />
                    <span>
                      Saving opens a dialog to set all class weights at once.
                      Later edits happen on the Portfolio page.
                    </span>
                  </Alert>
                ) : null}
                {selected === "simple" && allocation.method === "strategic" ? (
                  <Alert variant="info">
                    <Info size={18} aria-hidden />
                    <span>
                      Switching to Simple keeps each asset&apos;s current
                      absolute weight (class target × share) as its target. You
                      can switch back at any time.
                    </span>
                  </Alert>
                ) : null}
              </div>
            </section>
            <section className="ds-settings-page__section">
              <div className="ds-settings-page__intro">
                <h2>Drift band</h2>
                <p id={`${settingsHeadingId}-drift`}>
                  One range applies to the whole portfolio.
                </p>
              </div>
              <div className="ds-settings-page__controls">
                <Field>
                  <FieldLabel className="ds-sr-only">Drift band</FieldLabel>
                  <Select
                    value={driftBand}
                    onValueChange={(value) => setDriftBand(String(value))}
                  >
                    <SelectTrigger
                      aria-label="Drift band"
                      aria-describedby={`${settingsHeadingId}-drift`}
                    >
                      <SelectValue>
                        {(value) => String(value ?? "")}
                      </SelectValue>
                    </SelectTrigger>
                    <SelectContent>
                      {driftBandOptions.map((option) => (
                        <SelectItem key={option} value={option}>
                          {option}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </Field>
              </div>
            </section>
            <section
              className="ds-settings-page__section"
              aria-labelledby={`${settingsHeadingId}-fees`}
            >
              <div className="ds-settings-page__intro">
                <h2 id={`${settingsHeadingId}-fees`}>Transaction fees</h2>
                <p>Set the portfolio-level fee policy.</p>
              </div>
              <div className="ds-settings-page__controls">
                <Field>
                  <FieldLabel className="ds-sr-only">
                    Portfolio-level transaction fees
                  </FieldLabel>
                  <TransactionFeeConfigurationForm
                    currency={compositionCurrency}
                    policy={settingsFeePolicy}
                    onPolicyChange={(value) =>
                      setSettingsFeePolicy(
                        value as "zero" | "fixed" | "variable"
                      )
                    }
                    {...settingsFeeValues}
                    onMaximumImpactChange={(maximumImpact) =>
                      setSettingsFeeValues((current) => ({
                        ...current,
                        maximumImpact,
                      }))
                    }
                    onAmountChange={(amount) =>
                      setSettingsFeeValues((current) => ({
                        ...current,
                        amount,
                      }))
                    }
                    onFeeRateChange={(feeRate) =>
                      setSettingsFeeValues((current) => ({
                        ...current,
                        feeRate,
                      }))
                    }
                    onMinFeeChange={(minFee) =>
                      setSettingsFeeValues((current) => ({
                        ...current,
                        minFee,
                      }))
                    }
                    onMaxFeeChange={(maxFee) =>
                      setSettingsFeeValues((current) => ({
                        ...current,
                        maxFee,
                      }))
                    }
                    idPrefix="portfolio-fee"
                  />
                </Field>
              </div>
            </section>
          </div>
          <div className="ds-settings-page__footer">
            <Button disabled={hasFeeErrors} onClick={handleSave}>
              Save changes
            </Button>
          </div>
        </CardContent>
      </Card>
      <SetClassWeightsDialog
        open={weightsOpen}
        onOpenChange={(next) => {
          setWeightsOpen(next);
          // Leaving the dialog without saving keeps the saved method.
          if (!next && !classWeightsSavedRef.current) setSelected("simple");
          if (!next) classWeightsSavedRef.current = false;
        }}
        assets={allocation.assets}
        shares={allocation.sharesOnSwitch}
        finalFocus={weightsFocus.finalFocus}
        initialWeights={classWeightsInitial}
        onSave={(weights) => {
          classWeightsSavedRef.current = true;
          allocation.switchToStrategic(weights);
          setSelected("strategic");
          setLocalSaveState("success");
        }}
      />
    </PortfolioCompositionShell>
  );
}
