/** Doc. */
export function shown(text: string): Element {
  const element = document.createElement("div");
  const frame = document.createElement("iframe");
  element.innerHTML = text;
  element.outerHTML += text;
  frame.srcdoc = text;
  element.insertAdjacentHTML("beforeend", text);
  element.setHTMLUnsafe(text);
  element.append(document.createRange().createContextualFragment(text), frame);
  // Deprecated as well, which a second rule refuses.
  document.write(text);
  globalThis.document.writeln(text);
  return element;
}
