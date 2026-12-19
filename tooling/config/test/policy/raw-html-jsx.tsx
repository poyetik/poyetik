/** React's element factory, as React declares it in part. */
declare function createElement(type: string, props: object): unknown;

/** Doc. */
export function shown(text: string): unknown {
  return [
    <div key="div" dangerouslySetInnerHTML={{ __html: text }} />,
    <iframe key="frame" title="frame" srcDoc={text} />,
    // The same attribute in another case, which React passes on to the element.
    <iframe key="lower" title="lower" srcdoc={text} />,
    <iframe key="upper" title="upper" SrcDoc={text} />,
    // The attributes given to the factory as an object's keys.
    createElement("div", { dangerouslySetInnerHTML: { __html: text } }),
    createElement("iframe", { "srcDoc": text }),
    // A key in another case, as the attribute in JSX.
    createElement("iframe", { SrcDoc: text }),
    createElement("iframe", { "srcdoc": text }),
  ];
}
