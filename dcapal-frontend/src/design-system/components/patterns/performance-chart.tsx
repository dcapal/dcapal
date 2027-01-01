import * as React from "react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip as ChartTooltip,
  XAxis,
  YAxis,
} from "recharts";
import {
  Button,
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  EmptyState,
  Skeleton,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  SegmentedControl,
} from "../ui";
import type { ChartPoint } from "../../fixtures/portfolio";
import { assetClassLabels, formatCurrency } from "./portfolio-format";
import { cn } from "../../lib/cn";
import { useDelayedAnnouncement } from "./use-delayed-announcement";

export type ChartRange = "1Y" | "3Y" | "5Y" | "Max";
export type PerformanceChartState = "ready" | "loading" | "empty" | "gated";
/** Asset classes stacked in the chart. */
export type ChartAssetClass = "equities" | "bonds" | "cash" | "crypto";

/** Stack order and colour of each class, shared by chart, legend and table. */
const chartSeries: ReadonlyArray<{ key: ChartAssetClass; color: string }> = [
  { key: "equities", color: "var(--dcapal-asset-equities)" },
  { key: "bonds", color: "var(--dcapal-asset-bonds)" },
  { key: "cash", color: "var(--dcapal-asset-cash)" },
  { key: "crypto", color: "var(--dcapal-asset-crypto)" },
];

/** Muted axis labels at the smallest step of the type scale. */
const axisTick = {
  fill: "var(--dcapal-foreground-muted)",
  fontSize: "var(--dcapal-text-xs)",
};

export interface PerformanceChartProps {
  state?: PerformanceChartState;
  /** Value history by asset class, in thousands of `currency`. */
  data: readonly ChartPoint[];
  initialRange?: ChartRange;
  onRangeChange?: (range: ChartRange) => void;
  /** Quote currency of the amounts in `data`. */
  currency?: "EUR" | "USD" | "GBP";
  /**
   * Called when the investor picks a quote currency; pass it back as `currency`
   * with converted `data`. Without it there is no currency selector.
   */
  onCurrencyChange?: (currency: "EUR" | "USD" | "GBP") => void;
  /** Visible sentence explaining what the chart shows. */
  caption?: string;
  /** Overrides class names in the legend and the data table. */
  classLabels?: Partial<Record<ChartAssetClass, string>>;
  /** Accessible name of the legend. */
  legendLabel?: string;
  /** Builds the accessible name of the chart graphic for the chosen range. */
  chartLabel?: (range: ChartRange) => string;
  /** Announced while the chart loads. */
  loadingLabel?: string;
  /** Names the sum of all classes in the tooltip and the data table. */
  totalLabel?: string;
  className?: string;
}

/**
 * Amounts of the hovered or keyboard-selected period, in dark ink with a swatch
 * per class. Reports that period so that it can be announced and dismissed.
 */
function ChartTooltipContent({
  point,
  isDismissed,
  onPeriodChange,
  series,
  currency,
  totalLabel,
}: {
  point: ChartPoint | undefined;
  isDismissed: boolean;
  onPeriodChange: (period: string | undefined) => void;
  series: ReadonlyArray<{
    key: ChartAssetClass;
    color: string;
    label: string;
  }>;
  currency: string;
  totalLabel: string;
}) {
  const period = point?.period;
  React.useEffect(() => onPeriodChange(period), [period, onPeriodChange]);
  if (!point || isDismissed) return null;

  return (
    // The pointer rests on the tooltip without moving it to another period.
    <div
      className="ds-chart__tooltip"
      onMouseMove={(event) => event.stopPropagation()}
    >
      <strong>{point.period}</strong>
      <dl>
        {series.map(({ key, label, color }) => (
          <div key={key}>
            <dt>
              <span
                aria-hidden
                className="ds-chart__swatch"
                style={{ background: color }}
              />
              {label}
            </dt>
            <dd>{formatCurrency(point[key] * 1000, currency)}</dd>
          </div>
        ))}
        <div className="ds-chart__tooltip-total">
          <dt>{totalLabel}</dt>
          <dd>{formatCurrency(point.total * 1000, currency)}</dd>
        </div>
      </dl>
    </div>
  );
}

/** A deterministic chart presentation. It never fetches data or calculates portfolio values. */
export function PerformanceChart({
  state = "ready",
  data,
  initialRange = "1Y",
  onRangeChange,
  currency = "EUR",
  onCurrencyChange,
  caption = "Historical portfolio value grouped by asset class.",
  classLabels,
  legendLabel = "Asset classes",
  chartLabel = (range) => `Portfolio performance chart for ${range}`,
  loadingLabel = "Loading chart",
  totalLabel = "Total value",
  className,
}: PerformanceChartProps) {
  const [range, setRange] = React.useState<ChartRange>(initialRange);
  const announcement = useDelayedAnnouncement(
    state === "loading" ? loadingLabel : ""
  );
  const ranges: ChartRange[] = ["1Y", "3Y", "5Y", "Max"];
  const rangePointCount: Record<ChartRange, number> = {
    "1Y": 12,
    "3Y": 36,
    "5Y": 60,
    Max: data.length,
  };
  const visibleData = data.slice(-rangePointCount[range]);
  const chartCurrencyPrefix =
    currency === "EUR" ? "€" : currency === "GBP" ? "£" : "$";
  const series = chartSeries.map((entry) => ({
    ...entry,
    label: classLabels?.[entry.key] ?? assetClassLabels[entry.key],
  }));
  // The period whose tooltip is shown, and whether Escape closed it.
  const [tooltip, setTooltip] = React.useState<{
    period?: string;
    isDismissed: boolean;
  }>({ isDismissed: false });
  const showPeriod = React.useCallback(
    (period: string | undefined) =>
      setTooltip((current) =>
        current.period === period ? current : { period, isDismissed: false }
      ),
    []
  );
  const isTooltipOpen = tooltip.period !== undefined && !tooltip.isDismissed;
  React.useEffect(() => {
    if (!isTooltipOpen) return;
    const dismiss = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setTooltip((current) => ({ ...current, isDismissed: true }));
    };
    document.addEventListener("keydown", dismiss);
    return () => document.removeEventListener("keydown", dismiss);
  }, [isTooltipOpen]);
  const activePoint = visibleData.find(
    (point) => point.period === tooltip.period
  );
  const periodAnnouncement = activePoint
    ? [
        activePoint.period,
        ...series.map(
          ({ key, label }) =>
            `${label} ${formatCurrency(activePoint[key] * 1000, currency)}`
        ),
        `${totalLabel} ${formatCurrency(activePoint.total * 1000, currency)}`,
      ].join(", ")
    : "";
  const changeRange = (next: ChartRange) => {
    setRange(next);
    onRangeChange?.(next);
  };
  return (
    <Card className={cn("ds-chart", className)}>
      <CardHeader>
        <div className="ds-chart__header">
          <div className="ds-chart__title-group">
            <CardTitle>Portfolio value over time</CardTitle>
          </div>
          {onCurrencyChange ? (
            <Select
              value={currency}
              onValueChange={(value) => {
                if (value === "EUR" || value === "USD" || value === "GBP") {
                  onCurrencyChange(value);
                }
              }}
            >
              <SelectTrigger
                className="ds-chart__currency"
                aria-label="Display currency"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent className="ds-chart__currency-popup">
                <SelectItem value="EUR">EUR</SelectItem>
                <SelectItem value="USD">USD</SelectItem>
                <SelectItem value="GBP">GBP</SelectItem>
              </SelectContent>
            </Select>
          ) : null}
        </div>
        <p className="ds-chart__caption">{caption}</p>
      </CardHeader>
      <CardContent>
        {/* Stays mounted so that loading is announced. */}
        <p className="ds-sr-only" role="status">
          {announcement}
        </p>
        {state === "loading" ? (
          <div>
            <Skeleton className="ds-chart__skeleton" />
            <Skeleton className="ds-chart__skeleton" />
          </div>
        ) : state === "empty" ? (
          <EmptyState
            title="No performance data yet"
            description="Add an asset to start tracking portfolio value."
          />
        ) : state === "gated" ? (
          <EmptyState
            title="Sign in to view history"
            description="Portfolio performance is available after registration."
            action={<Button variant="primary">Create account</Button>}
          />
        ) : (
          <div className="ds-chart__plot-wrap">
            <ResponsiveContainer width="100%" height="100%">
              <AreaChart data={visibleData} aria-label={chartLabel(range)}>
                <CartesianGrid stroke="var(--dcapal-border)" vertical={false} />
                <XAxis dataKey="period" tick={axisTick} />
                <YAxis
                  tick={axisTick}
                  width={52}
                  // Every step stays labelled, also in the short phone plot.
                  interval={0}
                  tickFormatter={(value) => `${chartCurrencyPrefix}${value}k`}
                />
                {/* Pinned to the top and beside the period, so the pointer can
                    reach it and it stays clear of the legend. */}
                <ChartTooltip
                  position={{ y: 0 }}
                  offset={0}
                  isAnimationActive={false}
                  wrapperStyle={{ pointerEvents: "auto" }}
                  content={({ active, payload }) => (
                    <ChartTooltipContent
                      point={
                        active
                          ? (payload?.[0]?.payload as ChartPoint | undefined)
                          : undefined
                      }
                      isDismissed={tooltip.isDismissed}
                      onPeriodChange={showPeriod}
                      series={series}
                      currency={currency}
                      totalLabel={totalLabel}
                    />
                  )}
                />
                {series.map(({ key, label, color }) => (
                  <Area
                    key={key}
                    type="monotone"
                    dataKey={key}
                    name={label}
                    stackId="1"
                    stroke={color}
                    fill={color}
                    fillOpacity={0.72}
                  />
                ))}
              </AreaChart>
            </ResponsiveContainer>
            {/* Stays mounted so that every period, the first too, is announced. */}
            <p className="ds-sr-only" role="status">
              {periodAnnouncement}
            </p>
            <ul className="ds-chart__legend" aria-label={legendLabel}>
              {series.map(({ key, label, color }) => (
                <li key={key}>
                  <span
                    aria-hidden
                    className="ds-chart__swatch"
                    style={{ background: color }}
                  />
                  {label}
                </li>
              ))}
            </ul>
            <p className="ds-chart__summary ds-sr-only">
              Showing {visibleData.length} months. Latest value:{" "}
              {formatCurrency(
                (visibleData[visibleData.length - 1]?.total ?? 0) * 1000,
                currency
              )}
              .
            </p>
            {/* The wrapper hides the table: tables ignore a 1px width. */}
            <div className="ds-sr-only">
              <table>
                <caption>Portfolio performance data for {range}</caption>
                <thead>
                  <tr>
                    <th scope="col">Period</th>
                    {series.map(({ key, label }) => (
                      <th key={key} scope="col">
                        {label}
                      </th>
                    ))}
                    <th scope="col">{totalLabel}</th>
                  </tr>
                </thead>
                <tbody>
                  {visibleData.map((point) => (
                    <tr key={point.period}>
                      <td>{point.period}</td>
                      {series.map(({ key }) => (
                        <td key={key}>
                          {formatCurrency(point[key] * 1000, currency)}
                        </td>
                      ))}
                      <td>{formatCurrency(point.total * 1000, currency)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        )}
        {state === "ready" ? (
          <SegmentedControl
            className="ds-chart__ranges"
            label="Chart range"
            size="sm"
            options={ranges.map((option) => ({ value: option, label: option }))}
            value={range}
            onValueChange={(value) => changeRange(value as ChartRange)}
          />
        ) : null}
      </CardContent>
    </Card>
  );
}
