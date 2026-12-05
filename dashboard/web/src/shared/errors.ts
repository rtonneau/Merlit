// How the views show a caught error. A caught value is `unknown` in TypeScript; these keep the
// coercions the views always used, so the text shown stays the same.

/** `String(e.message || e)`: the error's message, else the value itself. */
export function errorText(e: unknown): string {
  return String((e as { message?: unknown }).message || e);
}

/** `String(e.message ?? e)`: the error's message (even an empty one), else the value itself. */
export function errorMessage(e: unknown): string {
  return String((e as { message?: unknown }).message ?? e);
}

/** `String(e?.message ?? e)`: as `errorMessage`, but a null or undefined value is safe (the Mobile Dashboard's form). */
export function errorMessageSafe(e: unknown): string {
  return String((e as { message?: unknown } | null | undefined)?.message ?? e);
}
