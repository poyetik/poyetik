/** Any JSON file, so that the reads of manifest-reads.ts type-check: what each holds is unknown. */
declare module "*.json" {
  /** What the file holds. */
  const value: unknown;
  export default value;
}
