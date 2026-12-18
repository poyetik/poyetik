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
  // An attribute that parses its value as a document, or runs it as script, set by name in
  // either case and either method, in a string or a template.
  frame.setAttribute("srcdoc", text);
  frame.setAttributeNS(null, "SrcDoc", text);
  element.setAttribute("onclick", text);
  element.setAttributeNS(null, `onerror`, text);
  // Near misses no rule refuses: a name that only opens like a document's, and one no handler's opens.
  frame.setAttribute("srcdoc-note", text);
  element.setAttribute("title", text);
  // A property assigned through an object's keys, written as a name or a string.
  Object.assign(element, { innerHTML: text, "outerHTML": text });
  Object.assign(frame, { srcdoc: text });
  // Deprecated, which the second rule refuses: an editing command that inserts markup.
  document.execCommand("insertHTML", false, text);
  // Deprecated as well, which a second rule refuses.
  document.write(text);
  globalThis.document.writeln(text);
  return element;
}
