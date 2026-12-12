// The selector of live regions (`live-regions.ts`) against each form a live region takes.
import { expect, test } from "vitest";
import { LIVE_REGIONS } from "./live-regions.ts";

/** An element to build: its tag and its attributes. */
type Shape = readonly [tag: string, attributes: Readonly<Record<string, string>>];

/** Its opening tag, as `outerHTML` writes it. */
function opening([tag, attributes]: Shape): string {
  return `<${[tag, ...Object.entries(attributes).map(([name, value]) => `${name}="${value}"`)].join(" ")}>`;
}

/**
 * The opening tag of the live region around a paragraph built inside `around` (outermost
 * first), the paragraph's own `attributes` given to it, or null when none holds it.
 */
function regionAround(around: readonly Shape[], attributes: Readonly<Record<string, string>> = {}): string | null {
  const text = document.createElement("p");
  for (const [name, value] of Object.entries(attributes)) {
    text.setAttribute(name, value);
  }
  const outermost = around.reduceRight<Element>((inner, [tag, shape]) => {
    const element = document.createElement(tag);
    for (const [name, value] of Object.entries(shape)) {
      element.setAttribute(name, value);
    }
    element.append(inner);
    return element;
  }, text);
  document.body.replaceChildren(outermost);
  const region = text.closest(LIVE_REGIONS);
  return region === null ? null : opening([region.localName, Object.fromEntries([...region.attributes].map((attribute) => [attribute.name, attribute.value]))]);
}

test("finds a text inside each form of live region, and none outside them", () => {
  const forms: readonly Shape[] = [
    ["div", { "aria-live": "polite" }],
    ["div", { "aria-live": "assertive" }],
    ["div", { role: "alert" }],
    ["div", { role: "log" }],
    ["div", { role: "marquee" }],
    ["div", { role: "status" }],
    ["div", { role: "timer" }],
    ["div", { role: "region status" }],
    ["output", {}],
  ];
  expect(forms.map((form) => regionAround([form]))).toStrictEqual(forms.map(opening));
  // The region itself, the text being its own.
  expect(regionAround([], { role: "status" })).toBe('<p role="status">');
  // An `off` under a live ancestor: the ancestor's.
  expect(regionAround([["div", { role: "log" }], ["div", { "aria-live": "off" }]])).toBe('<div role="log">');
  const outside: readonly (readonly Shape[])[] = [[["div", { "aria-live": "off" }]], [["div", { role: "statusbar" }]], [["main", {}]], []];
  expect(outside.map((around) => regionAround(around))).toStrictEqual([null, null, null, null]);
});
