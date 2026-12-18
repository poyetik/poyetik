/** Any JSON file, so that the reads of manifest-reads.ts type-check: what each holds is unknown. */
declare module "*.json" {
  /** What the file holds. */
  const value: unknown;
  export default value;
}

/** A file's text through a bundler's query, as Vite declares it, so that manifest-reads.ts type-checks. */
declare module "*?raw" {
  /** The file's text. */
  const text: string;
  export default text;
}
