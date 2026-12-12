// What makes a live region, shared by the unit tests and the end-to-end tests of the page.

/**
 * A selector matching every element that makes a live region (WAI-ARIA 1.2, section 6.3.4,
 * "Live Region Roles"; HTML-AAM maps `<output>` to `status`): an explicit `aria-live` other
 * than `off`, each live-region role (`alert`, `log`, `marquee`, `status`, `timer`, among the
 * roles an element lists) and `<output>`. `marquee` and `timer` default to `aria-live="off"`,
 * so a screen reader does not announce them, but ARIA calls them live regions, and so does
 * this selector. Given to `closest`, which reads the element and its ancestors, it refuses a
 * text inside any of them, an `off` nested under a live ancestor included: conservative. From
 * the specification only: no screen reader was observed.
 */
export const LIVE_REGIONS = [
  '[aria-live]:not([aria-live="off"])',
  ...["alert", "log", "marquee", "status", "timer"].map((role) => `[role~="${role}"]`),
  "output",
].join(", ");
