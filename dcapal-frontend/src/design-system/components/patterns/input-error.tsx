import * as React from "react";

/**
 * Accessibility props for a number field: marks the input invalid and points
 * it at the visible message rendered by {@link InputError}.
 */
export function inputErrorA11y(
  error: string | null,
  messageId: string
): { "aria-invalid"?: true; "aria-describedby"?: string } {
  return error ? { "aria-invalid": true, "aria-describedby": messageId } : {};
}

/** The visible inline message for a field that holds unusable text. */
export function InputError({
  id,
  error,
}: {
  id: string;
  error: string | null;
}) {
  if (!error) return null;
  return (
    <span id={id} className="ds-input-error">
      {error}
    </span>
  );
}
