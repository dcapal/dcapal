import { readHoldingInput } from "./holdings";
import { parseDecimal } from "./number-input";
import { WEIGHT_INPUT_ERROR } from "./strategic-allocation";

/** A fee setting the investor types as a number. */
export type TransactionFeeField =
  "maximumImpact" | "amount" | "feeRate" | "minFee" | "maxFee";

/** Message shown when the smallest fee is larger than the largest. */
export const FEE_RANGE_ERROR = "Minimum fee must not exceed maximum fee.";

/** The fields each fee policy shows; fields of other policies are not checked. */
const policyFields = {
  portfolio: [],
  zero: [],
  fixed: ["maximumImpact", "amount"],
  variable: ["maximumImpact", "feeRate", "minFee", "maxFee"],
} satisfies Record<string, TransactionFeeField[]>;

/** Checks a percentage from 0 to 100; blank text is allowed. */
function checkPercent(raw: string): string | null {
  if (raw.trim() === "") return null;
  const value = parseDecimal(raw);
  return value !== null && value <= 100 ? null : `${WEIGHT_INPUT_ERROR}.`;
}

/**
 * The messages for the unusable fields of the selected fee policy. An empty
 * result means the fees can be saved.
 */
export function checkTransactionFees(
  policy: keyof typeof policyFields,
  values: Readonly<Record<TransactionFeeField, string>>
): Partial<Record<TransactionFeeField, string>> {
  const errors: Partial<Record<TransactionFeeField, string>> = {};
  const fields: readonly TransactionFeeField[] = policyFields[policy];
  for (const field of fields) {
    const isPercent = field === "maximumImpact" || field === "feeRate";
    const error = isPercent
      ? checkPercent(values[field])
      : readHoldingInput(values[field]).error;
    if (error) errors[field] = error;
  }
  if (policy === "variable" && !errors.minFee && !errors.maxFee) {
    const min = readHoldingInput(values.minFee).value;
    const max = readHoldingInput(values.maxFee).value;
    if (min !== undefined && max !== undefined && min > max) {
      errors.minFee = FEE_RANGE_ERROR;
    }
  }
  return errors;
}
