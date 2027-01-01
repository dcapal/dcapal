import * as React from "react";
import {
  Button,
  Dialog,
  DialogCloseButton,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Drawer,
  DrawerClose,
  DrawerContent,
  DrawerDescription,
  DrawerFooter,
  DrawerTitle,
  Field,
  FieldGroup,
  FieldLabel,
  IconButton,
  InputWithSuffix,
  SegmentedControl,
} from "../ui";
import { X } from "lucide-react";
import { inputErrorA11y, InputError } from "./input-error";
import { parseDecimal } from "./number-input";
import { formatCurrency } from "./portfolio-format";
import {
  checkTransactionFees,
  type TransactionFeeField,
} from "./transaction-fee-validation";

const MOBILE_QUERY = "(max-width: 47.99rem)";

/** A typed fee amount with its currency, or the text itself when unusable. */
export function formatFeeAmount(raw: string, currency: string): string {
  const value = parseDecimal(raw);
  return value === null ? raw : formatCurrency(value, currency);
}

/** Fee choices used by portfolio and asset fee controls. */
export type TransactionFeePolicy = "portfolio" | "zero" | "fixed" | "variable";

/** Presentation-only values submitted by the fee configuration form. */
export interface TransactionFeeConfigurationValues {
  policy: TransactionFeePolicy;
  maximumImpact: string;
  amount: string;
  feeRate: string;
  minFee: string;
  maxFee: string;
}

/** Props for the shared inline and responsive transaction-fee forms. */
export interface TransactionFeeConfigurationFormProps {
  /** Quote currency of the fee amounts. */
  currency: string;
  policy: TransactionFeePolicy;
  onPolicyChange: (policy: TransactionFeePolicy) => void;
  maximumImpact: string;
  amount: string;
  feeRate: string;
  minFee: string;
  maxFee: string;
  onMaximumImpactChange: (value: string) => void;
  onAmountChange: (value: string) => void;
  onFeeRateChange: (value: string) => void;
  onMinFeeChange: (value: string) => void;
  onMaxFeeChange: (value: string) => void;
  /** Asset controls include the inherited portfolio policy in the editor. */
  includePortfolioDefault?: boolean;
  /** Portfolio-level values shown when the asset inherits the global policy. */
  portfolioValues?: Pick<
    TransactionFeeConfigurationValues,
    "maximumImpact" | "amount" | "feeRate" | "minFee" | "maxFee"
  >;
  /** A unique prefix keeps inline and portalled labels independent. */
  idPrefix?: string;
  className?: string;
}

function getIsMobileSnapshot() {
  return (
    typeof window !== "undefined" && window.matchMedia(MOBILE_QUERY).matches
  );
}

/** Subscribes to the responsive fee-overlay breakpoint without mounting both primitives. */
function subscribeToViewport(callback: () => void) {
  if (typeof window === "undefined") return () => undefined;
  const mediaQuery = window.matchMedia(MOBILE_QUERY);
  if (mediaQuery.addEventListener)
    mediaQuery.addEventListener("change", callback);
  else mediaQuery.addListener(callback);
  return () => {
    if (mediaQuery.removeEventListener)
      mediaQuery.removeEventListener("change", callback);
    else mediaQuery.removeListener(callback);
  };
}

/** Tracks the responsive overlay breakpoint without mounting both primitives. */
function useIsMobileViewport() {
  return React.useSyncExternalStore(
    subscribeToViewport,
    getIsMobileSnapshot,
    () => false
  );
}

/** Renders the legacy fee fields for the selected policy. */
export function TransactionFeeConfigurationForm({
  currency,
  policy,
  onPolicyChange,
  maximumImpact,
  amount,
  feeRate,
  minFee,
  maxFee,
  onMaximumImpactChange,
  onAmountChange,
  onFeeRateChange,
  onMinFeeChange,
  onMaxFeeChange,
  includePortfolioDefault = false,
  portfolioValues,
  idPrefix = "transaction-fee",
  className,
}: TransactionFeeConfigurationFormProps) {
  const options = [
    ...(includePortfolioDefault
      ? [{ value: "portfolio", label: "Default" }]
      : []),
    { value: "zero", label: "Zero" },
    { value: "fixed", label: "Fixed" },
    { value: "variable", label: "Variable" },
  ] as const;
  const fieldId = (name: string) => `${idPrefix}-${name}`;
  const errors = checkTransactionFees(policy, {
    maximumImpact,
    amount,
    feeRate,
    minFee,
    maxFee,
  });
  /** One labelled fee field with its unit and inline message. */
  const numberField = (
    field: TransactionFeeField,
    name: string,
    label: string,
    value: string,
    suffix: string,
    onChange: (value: string) => void
  ) => {
    const error = errors[field] ?? null;
    const errorId = fieldId(`${name}-error`);
    return (
      <Field orientation="inline">
        <FieldLabel htmlFor={fieldId(name)}>{label}</FieldLabel>
        <InputWithSuffix
          id={fieldId(name)}
          inputMode="decimal"
          value={value}
          onChange={(event) => onChange(event.target.value)}
          suffix={suffix}
          {...inputErrorA11y(error, errorId)}
        />
        <InputError id={errorId} error={error} />
      </Field>
    );
  };
  const inheritedValues = portfolioValues ?? {
    maximumImpact,
    amount,
    feeRate,
    minFee,
    maxFee,
  };
  return (
    <div className={className}>
      <SegmentedControl
        label="Transaction fee policy"
        value={policy}
        size="sm"
        onValueChange={(value) => onPolicyChange(value as TransactionFeePolicy)}
        options={options}
      />
      {policy === "portfolio" ? (
        <p className="ds-description ds-fee-configuration__inherited">
          Uses the configured portfolio transaction fees: maximum impact{" "}
          {inheritedValues.maximumImpact || "0"}% · amount{" "}
          {formatFeeAmount(inheritedValues.amount || "0", currency)}.
        </p>
      ) : null}
      {policy === "zero" ? (
        <p className="ds-description ds-fee-configuration__zero">
          No transaction fees are charged.
        </p>
      ) : null}
      {policy === "fixed" ? (
        <FieldGroup className="ds-fee-configuration__fields">
          {numberField(
            "maximumImpact",
            "maximum-impact",
            "Maximum impact",
            maximumImpact,
            "%",
            onMaximumImpactChange
          )}
          {numberField(
            "amount",
            "amount",
            "Amount",
            amount,
            currency,
            onAmountChange
          )}
        </FieldGroup>
      ) : null}
      {policy === "variable" ? (
        <FieldGroup className="ds-fee-configuration__fields">
          {numberField(
            "maximumImpact",
            "maximum-impact",
            "Maximum impact",
            maximumImpact,
            "%",
            onMaximumImpactChange
          )}
          {numberField(
            "feeRate",
            "fee-rate",
            "Fee percentage",
            feeRate,
            "%",
            onFeeRateChange
          )}
          {numberField(
            "minFee",
            "min-fee",
            "Min fee",
            minFee,
            currency,
            onMinFeeChange
          )}
          {numberField(
            "maxFee",
            "max-fee",
            "Max fee",
            maxFee,
            currency,
            onMaxFeeChange
          )}
          <p className="ds-description ds-fee-configuration__explanation">
            Variable fees are estimated from the asset&apos;s spread and
            expected market impact.
          </p>
        </FieldGroup>
      ) : null}
    </div>
  );
}

/** Props for the responsive transaction-fee editor overlay. */
export interface TransactionFeeConfigurationProps {
  /** Quote currency of the fee amounts. */
  currency: string;
  open: boolean;
  policy: TransactionFeePolicy;
  onOpenChange: (open: boolean) => void;
  onPolicyChange?: (policy: TransactionFeePolicy) => void;
  onSave?: (values: TransactionFeeConfigurationValues) => void;
  finalFocus?: React.RefObject<HTMLElement | null>;
  initialMaximumImpact?: string;
  initialAmount?: string;
  initialFeeRate?: string;
  initialMinFee?: string;
  initialMaxFee?: string;
  /** Values inherited by the portfolio default, kept separate from asset overrides. */
  portfolioDefaults?: Pick<
    TransactionFeeConfigurationValues,
    "maximumImpact" | "amount" | "feeRate" | "minFee" | "maxFee"
  >;
  includePortfolioDefault?: boolean;
}

/** A responsive fee editor that uses one nested Dialog or Drawer at a time. */
export function TransactionFeeConfiguration({
  currency,
  open,
  policy,
  onOpenChange,
  onPolicyChange,
  onSave,
  finalFocus,
  initialMaximumImpact = "0.5",
  initialAmount = "2.50",
  initialFeeRate = "0.25",
  initialMinFee = "1.00",
  initialMaxFee = "25.00",
  portfolioDefaults = {
    maximumImpact: "0.5",
    amount: "2.50",
    feeRate: "0.25",
    minFee: "1.00",
    maxFee: "25.00",
  },
  includePortfolioDefault = false,
}: TransactionFeeConfigurationProps) {
  const isMobile = useIsMobileViewport();
  const [draftPolicy, setDraftPolicy] = React.useState(policy);
  const [values, setValues] = React.useState({
    maximumImpact: initialMaximumImpact,
    amount: initialAmount,
    feeRate: initialFeeRate,
    minFee: initialMinFee,
    maxFee: initialMaxFee,
  });
  React.useEffect(() => {
    if (open) {
      setDraftPolicy(policy);
      setValues({
        maximumImpact: initialMaximumImpact,
        amount: initialAmount,
        feeRate: initialFeeRate,
        minFee: initialMinFee,
        maxFee: initialMaxFee,
      });
    }
  }, [
    initialAmount,
    initialFeeRate,
    initialMaximumImpact,
    initialMaxFee,
    initialMinFee,
    open,
    policy,
  ]);
  const isSaveBlocked =
    Object.keys(checkTransactionFees(draftPolicy, values)).length > 0;
  const save = () => {
    if (isSaveBlocked) return;
    onPolicyChange?.(draftPolicy);
    onSave?.({ policy: draftPolicy, ...values });
    onOpenChange(false);
  };
  const form = (
    <TransactionFeeConfigurationForm
      currency={currency}
      policy={draftPolicy}
      onPolicyChange={setDraftPolicy}
      {...values}
      onMaximumImpactChange={(maximumImpact) =>
        setValues((current) => ({ ...current, maximumImpact }))
      }
      onAmountChange={(amount) =>
        setValues((current) => ({ ...current, amount }))
      }
      onFeeRateChange={(feeRate) =>
        setValues((current) => ({ ...current, feeRate }))
      }
      onMinFeeChange={(minFee) =>
        setValues((current) => ({ ...current, minFee }))
      }
      onMaxFeeChange={(maxFee) =>
        setValues((current) => ({ ...current, maxFee }))
      }
      includePortfolioDefault={includePortfolioDefault}
      portfolioValues={portfolioDefaults}
      idPrefix="transaction-fee-overlay"
    />
  );
  if (isMobile) {
    return (
      <Drawer open={open} onOpenChange={onOpenChange}>
        <DrawerContent
          className="ds-fee-configuration ds-fees-dialog"
          layer="nested"
          finalFocus={finalFocus}
        >
          <DialogHeader className="ds-fee-configuration__header">
            <div>
              <DrawerTitle>Transaction fees</DrawerTitle>
              <DrawerDescription>
                Configure the fee assumptions used for this asset.
              </DrawerDescription>
            </div>
            <DrawerClose
              render={
                <IconButton label="Close transaction fees" variant="ghost">
                  <X aria-hidden strokeWidth={1.8} />
                </IconButton>
              }
            />
          </DialogHeader>
          {form}
          <DrawerFooter>
            <Button disabled={isSaveBlocked} onClick={save}>
              Save
            </Button>
          </DrawerFooter>
        </DrawerContent>
      </Drawer>
    );
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        className="ds-fee-configuration ds-fees-dialog"
        density="compact"
        layer="nested"
        finalFocus={finalFocus}
      >
        <DialogHeader className="ds-fee-configuration__header">
          <div>
            <DialogTitle>Transaction fees</DialogTitle>
            <DialogDescription>
              Configure the fee assumptions used for this asset.
            </DialogDescription>
          </div>
          <DialogCloseButton label="Close transaction fees" />
        </DialogHeader>
        {form}
        <DialogFooter>
          <Button disabled={isSaveBlocked} onClick={save}>
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
