/** Doc. */
export function address(text: string): string {
  // Hides the global URL constructor: a local, unseen, takes its name.
  const URL = text.trim();
  return URL;
}

/** Doc. */
export function size(window: readonly number[]): number {
  // Hides the global window: a parameter takes its name.
  return window.length;
}
