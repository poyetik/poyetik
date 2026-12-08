/** Doc. */
export function shown(text: string): unknown {
  return [<div key="div" dangerouslySetInnerHTML={{ __html: text }} />, <iframe key="frame" title="frame" srcDoc={text} />];
}
