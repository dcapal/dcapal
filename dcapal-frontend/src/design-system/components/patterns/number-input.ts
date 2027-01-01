/**
 * Reads typed digits with at most one decimal point or comma. Any other text,
 * including blank text, signs and exponents, is not a number and gives null.
 */
export function parseDecimal(raw: string): number | null {
  const text = raw.trim();
  if (!/^(\d+([.,]\d*)?|[.,]\d+)$/.test(text)) return null;
  const value = Number(text.replace(",", "."));
  return Number.isFinite(value) ? value : null;
}
