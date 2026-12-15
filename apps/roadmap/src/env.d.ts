/// <reference types="astro/client" />

/** The type of an `.astro` component import outside the Astro compiler (tsc, ESLint, tests). */
declare module "*.astro" {
  import type { experimental_AstroContainer } from "astro/container";

  /** The component the file defines, in the form the Astro container renders. */
  const component: Parameters<experimental_AstroContainer["renderToString"]>[0];
  export default component;
}

/** The bytes of the board file, served by the Astro configuration's `boardFile` plugin (`src/lib/board-file.ts`). */
declare module "virtual:roadmap-board" {
  /** The file's bytes, exactly as on the disk. */
  const bytes: Uint8Array;
  export default bytes;
}

/** The bytes of the second board file, or `null` without one, served by the Astro configuration's `extraBoardFile` plugin (`src/lib/board-file.ts`). */
declare module "virtual:roadmap-extra-board" {
  /** The file's bytes, exactly as on the disk, or `null` when no second board is given. */
  const bytes: Uint8Array | null;
  export default bytes;
}
