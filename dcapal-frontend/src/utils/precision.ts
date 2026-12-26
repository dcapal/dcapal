/**
 * Numeric precision rules shared by the allocation flow and the design system.
 *
 * The optimizer accepts target weights down to 4 decimals of a percent and
 * prices down to 10 decimals; the helpers here keep the frontend within those
 * limits without losing small values.
 */

/** Decimals of a percent kept for a target weight (6 decimals as a fraction). */
export const WEIGHT_DECIMALS = 4;

/** Decimals kept for a unit price, matching the optimizer's price precision. */
export const PRICE_DECIMALS = 10;

/** Prices below this magnitude are shown with significant digits, not 2 to 4 decimals. */
const SMALL_PRICE_THRESHOLD = 0.01;

/** Significant digits shown for a small price. */
const SMALL_PRICE_SIGNIFICANT_DIGITS = 3;

/**
 * Rounds `value` to `decimals` decimal places, half up. The decimal point is
 * shifted through the exponent of the scientific notation, so values that
 * stringify with an exponent (below 1e-6) are rounded correctly, and decimal
 * ties such as 1.005 round the way a reader expects.
 *
 * Non-finite input is returned unchanged (NaN stays NaN).
 */
export function roundDecimals(value: number, decimals: number): number {
  const num = Number(value);
  if (!Number.isFinite(num) || num === 0) return num;
  const [mantissa, exponent] = num.toExponential().split("e");
  const shifted = Math.round(
    Number(`${mantissa}e${Number(exponent) + decimals}`)
  );
  if (shifted === 0) return 0;
  const [shiftedMantissa, shiftedExponent] = shifted.toExponential().split("e");
  return Number(`${shiftedMantissa}e${Number(shiftedExponent) - decimals}`);
}

/** Rounds a target weight, in percent, to the optimizer's weight precision. */
export function roundWeight(percent: number): number {
  return roundDecimals(percent, WEIGHT_DECIMALS);
}

/**
 * Chooses how many fraction digits show a unit price. Normal prices keep 2 to
 * 4 digits; prices below 0.01 get enough digits to show 3 significant ones,
 * capped at the 10 decimals the optimizer supports.
 */
export function priceFractionDigits(value: number): {
  minimumFractionDigits: number;
  maximumFractionDigits: number;
} {
  const abs = Math.abs(value);
  if (!Number.isFinite(abs) || abs === 0 || abs >= SMALL_PRICE_THRESHOLD) {
    return { minimumFractionDigits: 2, maximumFractionDigits: 4 };
  }
  const leadingZeros = -Math.floor(Math.log10(abs));
  const digits = Math.min(
    PRICE_DECIMALS,
    Math.max(4, leadingZeros + SMALL_PRICE_SIGNIFICANT_DIGITS - 1)
  );
  return { minimumFractionDigits: 2, maximumFractionDigits: digits };
}

/** Formats a unit price for display, showing small prices instead of 0.00. */
export function formatPrice(value: number, locale?: string): string {
  return Number(value).toLocaleString(locale, priceFractionDigits(value));
}

/**
 * Formats a unit price as the value of an editable field: no grouping and no
 * currency. Prices from 0.01 up keep 2 decimals; smaller ones keep their
 * significant digits so saving the field does not erase them.
 */
export function formatPriceForInput(value: number): string {
  const abs = Math.abs(value);
  if (!Number.isFinite(abs) || abs === 0 || abs >= SMALL_PRICE_THRESHOLD) {
    return Number(value).toFixed(2);
  }
  const { maximumFractionDigits } = priceFractionDigits(value);
  const trimmed = Number(value)
    .toFixed(maximumFractionDigits)
    .replace(/0+$/, "");
  const decimals = trimmed.split(".")[1]?.length ?? 0;
  return decimals >= 2 ? trimmed : Number(value).toFixed(2);
}
