import * as React from "react";
import { CircleCheck, TriangleAlert } from "lucide-react";
import { formatCurrency } from "./portfolio-format";
import {
  Alert,
  AlertDescription,
  AlertTitle,
  Badge,
  Button,
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  DescriptionList,
  Skeleton,
  type AlertVariant,
} from "../ui";
import { AllocationAfterList } from "./allocation-after-list";
import { groupProposalByClass } from "./invest-classes";
import { formatPoints } from "./invest-format";
import type {
  AllocationMode,
  InvestmentPlan,
  InvestmentProposalModel,
  ProposalState,
} from "./invest-types";
import { MetricStrip } from "./metric-card";
import { ProposedTransactionCollection } from "./proposed-transaction-collection";
import { StickyActionBar } from "./sticky-action-bar";
import { useDelayedAnnouncement } from "./use-delayed-announcement";

/** Title and explanation shown for a proposal state that has no transactions to approve. */
export interface ProposalStateMessage {
  title: string;
  description: string;
}

type MessageState = Exclude<ProposalState, "ready" | "loading">;

const defaultMessages: Record<MessageState, ProposalStateMessage> = {
  blocked: {
    title: "Target weights must total 100%",
    description:
      "Adjust your target weights from the Portfolio page, then try again.",
  },
  "needs-amount": {
    title: "Nothing to invest yet",
    description:
      "Enter an amount to invest, or add holdings to your portfolio, to see proposed transactions.",
  },
  "on-target": {
    title: "You already reached your target allocation",
    description: "There are no proposed transactions.",
  },
  "fees-too-high": {
    title: "Transaction fees are too high",
    description:
      "The fee impact of every proposed buy exceeds your limit. Raise the limit or invest a larger amount.",
  },
  "price-too-high": {
    title: "Your amount is too small for whole units",
    description:
      "No asset can be bought with whole units for this amount. Invest more, or allow fractional units where the asset supports them.",
  },
  error: {
    title: "We could not calculate your transactions",
    description: "Try calculating the proposal again.",
  },
};

const messageVariant: Record<MessageState, AlertVariant> = {
  blocked: "destructive",
  "needs-amount": "warning",
  "on-target": "success",
  "fees-too-high": "warning",
  "price-too-high": "warning",
  error: "destructive",
};

export interface InvestmentProposalProps {
  /** Which step of the proposal the investor is looking at. */
  state: ProposalState;
  /** The recommendation; needed by the ready, fees-too-high and price-too-high states. */
  proposal: InvestmentProposalModel | null;
  /** Allocation mode: Strategic groups transactions and bars by asset class. Defaults to simple. */
  mode?: AllocationMode;
  /** The choices that produced the proposal, summarised under "Your rules". */
  plan: InvestmentPlan;
  /** One line describing the active fee policy. */
  commissionSummary: string;
  /** Suggested investment amount, offered as a recovery when the amount is too small. */
  suggestedAmount?: number;
  /** Overrides the default title and explanation of a state without transactions. */
  stateMessage?: ProposalStateMessage;
  /** Goes back to the plan step. */
  onBack?: () => void;
  /** Applies the proposal to the holdings. */
  onUpdate?: () => void;
  /** Reopens the rules summarised under "Your rules". */
  onChangeRules?: () => void;
  onEditCommissions?: () => void;
  onEditTargets?: () => void;
  onUseSuggested?: () => void;
  onTryAgain?: () => void;
  onBackToDrift?: () => void;
  /** Announced while the proposal is calculated. */
  loadingAnnouncement?: string;
  /** Announced once the proposed transactions are shown. */
  readyAnnouncement?: string;
}

/** Funding sources and costs shown in the proposal review. */
function fundingAndCostItems(model: InvestmentProposalModel) {
  const funding = model.fundedBy;
  const commission = model.metrics.find(
    (metric) => metric.label === "Commissions"
  );
  return [
    ...(funding && funding.newMoney > 0
      ? [
          {
            label: "New money",
            value: formatCurrency(funding.newMoney, model.currency),
          },
        ]
      : []),
    ...(funding && funding.saleProceeds > 0
      ? [
          {
            label: "Sale proceeds",
            value: formatCurrency(funding.saleProceeds, model.currency),
          },
        ]
      : []),
    ...(funding && funding.cashUsed > 0
      ? [
          {
            label: "Cash used",
            value: formatCurrency(funding.cashUsed, model.currency),
          },
        ]
      : []),
    ...(commission
      ? [{ label: "Transaction fees", value: commission.value }]
      : []),
    {
      label: "Unallocated cash",
      value: formatCurrency(model.leftoverCash, model.currency),
    },
  ];
}

/** Counts transactions per action for the card badge, such as "4 transactions · 2 sells". */
function summarise(proposal: InvestmentProposalModel): string {
  const real = proposal.transactions.filter((t) => t.action !== "hold");
  const sells = real.filter((t) => t.action === "sell").length;
  const noun = real.length === 1 ? "transaction" : "transactions";
  const base = `${real.length} ${noun}`;
  return sells > 0
    ? `${base} · ${sells} ${sells === 1 ? "sell" : "sells"}`
    : base;
}

const strategyName = {
  "add-money": "Add money",
  rebalance: "Rebalance",
} as const;

/** The summary rows of "Your rules". */
function rulesItems(
  plan: InvestmentPlan,
  currency: string,
  commission: string
) {
  const rebalancing = plan.strategy === "rebalance";
  return [
    {
      id: "strategy",
      label: "Investment path",
      value: strategyName[plan.strategy],
    },
    {
      id: "amount",
      label: rebalancing ? "New money" : "Amount to invest",
      value: formatCurrency(plan.amount, currency),
    },
    ...(rebalancing
      ? [{ id: "sells", label: "Sales", value: "Allowed" }]
      : [
          {
            id: "budget",
            label: "Full budget",
            value: plan.useAllBudget ? "On" : "Off",
          },
        ]),
    {
      id: "fractional",
      label: "Fractional quantities",
      value: plan.wholeUnits ? "Off" : "On",
    },
    { id: "commission", label: "Transaction fees", value: commission },
  ];
}

/**
 * The recommendation of an Allocation or a Rebalancing, or the reason there is
 * none. It shows what to do, where the money comes from, how the allocation
 * changes, and the rules behind it. Nothing changes until the investor updates
 * their portfolio.
 */
export function InvestmentProposal({
  loadingAnnouncement = "Calculating your proposal",
  readyAnnouncement = "Proposal ready",
  ...props
}: InvestmentProposalProps) {
  const displayedState = displayedProposalState(props.state, props.proposal);
  let announcementText = "";
  if (displayedState === "loading") {
    announcementText = loadingAnnouncement;
  } else if (displayedState === "ready") {
    announcementText = readyAnnouncement;
  } else if (messageVariant[displayedState] !== "destructive") {
    // A destructive alert announces itself; the other outcomes do not.
    announcementText = (props.stateMessage ?? defaultMessages[displayedState])
      .title;
  }
  const announcement = useDelayedAnnouncement(announcementText);

  return (
    <>
      {/* One node for every state, so that it stays mounted between them. */}
      <p className="ds-sr-only" role="status">
        {announcement}
      </p>
      <ProposalBody {...props} />
    </>
  );
}

/** The state to show: one that needs a proposal is an error without it. */
function displayedProposalState(
  state: ProposalState,
  proposal: InvestmentProposalModel | null
): ProposalState {
  const needsProposal =
    state === "ready" ||
    state === "fees-too-high" ||
    state === "price-too-high";
  return needsProposal && !proposal ? "error" : state;
}

/** The visible content of the current proposal state. */
function ProposalBody({
  state,
  proposal,
  mode = "simple",
  plan,
  commissionSummary,
  suggestedAmount,
  stateMessage,
  onBack,
  onUpdate,
  onChangeRules,
  onEditCommissions,
  onEditTargets,
  onUseSuggested,
  onTryAgain,
  onBackToDrift,
}: Omit<InvestmentProposalProps, "loadingAnnouncement" | "readyAnnouncement">) {
  const displayedState = displayedProposalState(state, proposal);

  if (displayedState === "loading") {
    return (
      <Card
        className="ds-proposal ds-proposal--loading ds-invest-flow"
        aria-busy="true"
      >
        <CardHeader>
          <CardTitle>Calculating your proposal&hellip;</CardTitle>
          <p className="ds-card__description">
            Running in your browser. This takes a moment.
          </p>
        </CardHeader>
        <CardContent className="ds-proposal__skeleton">
          <Skeleton style={{ width: "90%" }} />
          <Skeleton style={{ width: "70%" }} />
          <Skeleton style={{ width: "80%" }} />
          <Skeleton style={{ width: "55%" }} />
        </CardContent>
      </Card>
    );
  }

  if (displayedState !== "ready") {
    const message = stateMessage ?? defaultMessages[displayedState];
    const variant = messageVariant[displayedState];
    const Icon = variant === "success" ? CircleCheck : TriangleAlert;
    const actions: Record<
      MessageState,
      { secondary?: React.ReactNode; primary: React.ReactNode }
    > = {
      blocked: {
        secondary: (
          <Button variant="link" onClick={onBack}>
            Back to rules
          </Button>
        ),
        primary: <Button onClick={onEditTargets}>Edit targets</Button>,
      },
      "needs-amount": {
        primary: <Button onClick={onBack}>Back to rules</Button>,
      },
      "on-target": {
        secondary: (
          <Button variant="link" onClick={onBack}>
            Back to rules
          </Button>
        ),
        primary: (
          <Button variant="outline" onClick={onBackToDrift}>
            Back to drift
          </Button>
        ),
      },
      "fees-too-high": {
        secondary: (
          <Button variant="link" onClick={onBack}>
            Back to rules
          </Button>
        ),
        primary: (
          <Button onClick={onEditCommissions}>Edit transaction fees</Button>
        ),
      },
      "price-too-high": {
        secondary: (
          <Button variant="link" onClick={onBack}>
            Back to rules
          </Button>
        ),
        primary:
          suggestedAmount !== undefined ? (
            <Button onClick={onUseSuggested}>
              Use suggested{" "}
              {formatCurrency(suggestedAmount, proposal?.currency)}
            </Button>
          ) : (
            <Button onClick={onBack}>Change amount</Button>
          ),
      },
      error: {
        secondary: (
          <Button variant="link" onClick={onBack}>
            Back to rules
          </Button>
        ),
        primary: <Button onClick={onTryAgain}>Try again</Button>,
      },
    };

    return (
      <div className="ds-proposal ds-proposal--state ds-invest-flow">
        {proposal &&
        (displayedState === "fees-too-high" ||
          displayedState === "price-too-high") ? (
          <MetricStrip label="Proposal summary" metrics={proposal.metrics} />
        ) : null}
        <Card>
          <CardContent className="ds-proposal__state">
            {/* Not live unless destructive: the status above announces it. */}
            <Alert
              variant={variant}
              role={variant === "destructive" ? undefined : "note"}
            >
              <Icon aria-hidden size={18} />
              <div>
                <AlertTitle aria-level={2} role="heading">
                  {message.title}
                </AlertTitle>
                <AlertDescription>{message.description}</AlertDescription>
              </div>
            </Alert>
            {proposal && displayedState === "fees-too-high" ? (
              <ProposedTransactionCollection
                transactions={proposal.transactions}
                currency={proposal.currency}
                defaultExpandedIds={proposal.transactions
                  .filter((t) => t.feeRejected)
                  .map((t) => t.id)}
              />
            ) : null}
            <StickyActionBar
              label="Proposal actions"
              secondary={actions[displayedState].secondary}
              primary={actions[displayedState].primary}
            />
          </CardContent>
        </Card>
      </div>
    );
  }

  // `ready` always has a proposal: otherwise `displayedState` fell back to error.
  const model = proposal as InvestmentProposalModel;

  return (
    <div className="ds-proposal ds-invest-flow">
      <section className="ds-proposal__review" aria-label="Proposal review">
        <div className="ds-proposal__drift">
          <span>{mode === "strategic" ? "Class drift" : "Total drift"}</span>
          <strong>
            <span>{formatPoints(model.driftBefore)}</span> →{" "}
            <span>{formatPoints(model.driftAfter)}</span>
          </strong>
          <small>Before and after these transactions</small>
        </div>
        <DescriptionList
          className="ds-proposal__funding"
          aria-label="Funding and costs"
          items={fundingAndCostItems(model)}
        />
        {model.salesCommissionNotEstimated &&
        model.transactions.some(
          (transaction) => transaction.action === "sell"
        ) ? (
          <p className="ds-proposal__note">
            Sale commissions are not estimated.
          </p>
        ) : null}
      </section>
      <Card className="ds-proposal__allocation">
        <CardContent>
          <AllocationAfterList rows={model.allocationAfter} mode={mode} />
        </CardContent>
      </Card>
      <Card className="ds-proposal__transactions">
        <CardHeader className="ds-proposal__card-heading">
          <CardTitle>Proposed transactions</CardTitle>
          <Badge variant={strategyBadge(model)}>{summarise(model)}</Badge>
        </CardHeader>
        <CardContent className="ds-proposal__card-body">
          <ProposedTransactionCollection
            transactions={model.transactions}
            currency={model.currency}
            groups={
              mode === "strategic" ? groupProposalByClass(model) : undefined
            }
          />
        </CardContent>
      </Card>
      <div className="ds-proposal__rules">
        <details>
          <summary>Your rules</summary>
          <DescriptionList
            aria-label="Your rules"
            items={rulesItems(plan, model.currency, commissionSummary)}
          />
        </details>
        <Button variant="link" size="sm" onClick={onChangeRules}>
          Change rules
        </Button>
      </div>
      <StickyActionBar
        label="Proposal actions"
        secondary={
          <Button variant="link" onClick={onBack}>
            Back to rules
          </Button>
        }
        primary={<Button onClick={onUpdate}>Update portfolio</Button>}
      />
    </div>
  );
}

function strategyBadge(model: InvestmentProposalModel) {
  return model.strategy === "rebalance" ? "warning" : "success";
}
