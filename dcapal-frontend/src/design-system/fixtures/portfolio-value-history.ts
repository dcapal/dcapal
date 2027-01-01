import type { PortfolioValueObservation } from "../components/patterns/portfolio-value-history";

const millisecondsPerDay = 86_400_000;
const latestQuoteDate = Date.UTC(2026, 7, 2);

/** Weekly changes relative to the final sample value, in percent. */
const coreValueOffsets = [
  -11.2, -11.4, -11.0, -10.6, -10.7, -9.9, -9.2, -8.7, -9.0, -9.6, -10.3, -9.9,
  -9.3, -9.1, -8.4, -8.9, -8.0, -7.3, -7.0, -6.6, -7.0, -7.8, -8.2, -7.4, -7.0,
  -6.4, -5.9, -5.0, -5.5, -4.7, -4.2, -4.6, -5.7, -5.0, -4.4, -4.2, -3.2, -3.7,
  -2.9, -2.8, -3.0, -4.3, -4.0, -3.1, -2.4, -2.8, -1.6, -1.7, -1.3, -0.5, -1.1,
  -0.7, 0,
];

/** Builds synthetic value history that ends at the selected demo portfolio's value. */
export function buildSamplePortfolioValueHistory(
  portfolioId: string,
  currentValue: number
): PortfolioValueObservation[] {
  return coreValueOffsets.map((offset, index) => {
    const daysBeforeLatest =
      index === 0 ? 365 : (coreValueOffsets.length - index - 1) * 7;
    const valueOffset =
      portfolioId === "emergency"
        ? -daysBeforeLatest / 170
        : portfolioId === "growth"
          ? offset * 1.28
          : offset;
    return {
      timestamp: latestQuoteDate - daysBeforeLatest * millisecondsPerDay,
      value: Math.round(currentValue * (100 + valueOffset)) / 100,
    };
  });
}
