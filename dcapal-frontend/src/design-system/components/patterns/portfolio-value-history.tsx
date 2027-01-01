import { useId, useMemo, useState } from "react";
import {
  CartesianGrid,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { SegmentedControl } from "../ui";

/** A dated portfolio value in the quote currency, expressed in major units. */
export interface PortfolioValueObservation {
  timestamp: number;
  value: number;
}

/** Presentation data for a portfolio's value over time. */
export interface PortfolioValueHistoryProps {
  /** Observations in Unix milliseconds. The last valid entry wins for duplicate timestamps. */
  observations: readonly PortfolioValueObservation[];
  /** Three-letter quote currency code. Other values display without a currency unit. */
  currency: string;
  /** A note identifying the source or nature of the history. */
  caption: string;
}

const historyRanges = [
  { months: 1, label: "1M" },
  { months: 3, label: "3M" },
  { months: 6, label: "6M" },
  { months: 12, label: "12M" },
] as const;

const historyRangeOptions = historyRanges.map(({ label }) => ({
  value: label,
  label,
}));

const tickDate = new Intl.DateTimeFormat("en", {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});

const fullDate = new Intl.DateTimeFormat("en", {
  month: "short",
  day: "numeric",
  year: "numeric",
  timeZone: "UTC",
});

/** Finds the cutoff date, clamping to the last day of the destination month. */
function computeHistoryCutoff(timestamp: number, months: number): number {
  const end = new Date(timestamp);
  const year = end.getUTCFullYear();
  const month = end.getUTCMonth() - months;
  const lastDay = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
  return Date.UTC(year, month, Math.min(end.getUTCDate(), lastDay));
}

/** Keeps the last valid value for each timestamp and returns them in date order. */
function normalizeObservations(
  observations: readonly PortfolioValueObservation[]
): PortfolioValueObservation[] {
  const valuesByTime = new Map<number, PortfolioValueObservation>();
  for (const observation of observations) {
    if (
      Number.isFinite(new Date(observation.timestamp).getTime()) &&
      Number.isFinite(observation.value)
    ) {
      valuesByTime.set(observation.timestamp, observation);
    }
  }
  return Array.from(valuesByTime.values()).sort(
    (first, second) => first.timestamp - second.timestamp
  );
}

/** Shows value history and lets the investor change the calendar-month window. */
export function PortfolioValueHistory({
  observations,
  currency,
  caption,
}: PortfolioValueHistoryProps) {
  const headingId = useId();
  const [range, setRange] = useState<(typeof historyRanges)[number]>(
    historyRanges[2]
  );
  const datedValues = useMemo(
    () => normalizeObservations(observations),
    [observations]
  );
  const latest = datedValues[datedValues.length - 1];
  const yearCutoff = latest
    ? computeHistoryCutoff(
        latest.timestamp,
        historyRanges[historyRanges.length - 1].months
      )
    : 0;
  const availableObservations = datedValues.filter(
    ({ timestamp }) => timestamp >= yearCutoff
  );
  const start = latest
    ? computeHistoryCutoff(latest.timestamp, range.months)
    : 0;
  const visibleObservations = availableObservations.filter(
    ({ timestamp }) => timestamp >= start
  );
  const first = visibleObservations[0];
  const quoteFormat: Intl.NumberFormatOptions = /^[a-z]{3}$/i.test(currency)
    ? { style: "currency", currency }
    : { maximumFractionDigits: 2 };
  const amount = new Intl.NumberFormat("en", quoteFormat);
  let minValue = first?.value ?? 0;
  let maxValue = minValue;
  for (const { value } of visibleObservations) {
    minValue = Math.min(minValue, value);
    maxValue = Math.max(maxValue, value);
  }
  const valueSpread = maxValue - minValue;
  const valueMagnitude = Math.max(Math.abs(minValue), Math.abs(maxValue));
  // Compact labels are useful only when they can distinguish adjacent ticks.
  const axisAmount = new Intl.NumberFormat("en", {
    ...quoteFormat,
    notation:
      valueSpread >= Math.max(500, valueMagnitude * 0.008)
        ? "compact"
        : "standard",
    minimumFractionDigits: 0,
    maximumFractionDigits: valueSpread < 1 ? 2 : 1,
  });

  const canPlot = visibleObservations.length > 1;
  let periodMessage = "No portfolio values are available yet.";
  if (latest) {
    const latestValue = `Latest value ${amount.format(latest.value)}`;
    const latestDate = fullDate.format(latest.timestamp);
    if (canPlot) {
      periodMessage = `${fullDate.format(first.timestamp)} to ${latestDate} · ${latestValue}`;
    } else {
      const nextStep =
        availableObservations.length > 1
          ? "Choose a longer range to see earlier values."
          : "A chart needs at least two recorded values in the past year.";
      periodMessage = `${latestValue} on ${latestDate}. ${nextStep}`;
    }
  }

  return (
    <section className="ds-value-history" aria-labelledby={headingId}>
      <div className="ds-value-history__header">
        <div>
          <h2 id={headingId}>Portfolio value over time</h2>
          <p>{caption}</p>
        </div>
        {availableObservations.length > 1 ? (
          <SegmentedControl
            className="ds-value-history__ranges"
            label="Portfolio value history range"
            size="sm"
            options={historyRangeOptions}
            value={range.label}
            onValueChange={(label) => {
              const nextRange = historyRanges.find(
                (option) => option.label === label
              );
              if (nextRange) setRange(nextRange);
            }}
          />
        ) : null}
      </div>
      {canPlot ? (
        <div className="ds-value-history__plot">
          <ResponsiveContainer width="100%" height="100%">
            <LineChart
              aria-label={`Portfolio value over ${range.months} ${range.months === 1 ? "month" : "months"}`}
              data={visibleObservations}
              margin={{ top: 8, right: 12, bottom: 0, left: 0 }}
            >
              <CartesianGrid vertical={false} stroke="var(--dcapal-border)" />
              <XAxis
                type="number"
                scale="time"
                dataKey="timestamp"
                domain={["dataMin", "dataMax"]}
                tickFormatter={(timestamp: number) =>
                  tickDate.format(timestamp)
                }
                minTickGap={30}
                tickLine={false}
                axisLine={false}
                tick={{ fill: "var(--dcapal-foreground-muted)" }}
              />
              <YAxis
                domain={["auto", "auto"]}
                tickCount={4}
                width="auto"
                tickFormatter={(value: number) => axisAmount.format(value)}
                tickLine={false}
                axisLine={false}
                tick={{ fill: "var(--dcapal-foreground-muted)" }}
              />
              <Tooltip
                labelFormatter={(timestamp) =>
                  fullDate.format(Number(timestamp))
                }
                formatter={(value) => amount.format(Number(value))}
              />
              <Line
                dataKey="value"
                name="Portfolio value"
                stroke="var(--dcapal-foreground)"
                strokeWidth={2}
                dot={false}
                isAnimationActive={false}
              />
            </LineChart>
          </ResponsiveContainer>
        </div>
      ) : null}
      <p className="ds-value-history__period" role="status">
        {periodMessage}
      </p>
    </section>
  );
}
