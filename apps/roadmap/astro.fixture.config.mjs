import { fileURLToPath } from "node:url";
import base from "./astro.config.mjs";
import { boardFile, extraBoardFile } from "./src/lib/board-file.ts";

// The page built from the end-to-end fixture board (e2e/fixture-board.json) instead of
// board.json, into its own directory: every rendering branch of a column is reached whatever
// the published data holds. The production configuration and page are unchanged, so no
// setting can make the published page show the fixture.
export default {
  ...base,
  outDir: "./dist-fixture",
  // The page reads the board's bytes (`boardFile`): the fixture's bytes in their place, and no
  // second board, whatever the environment names.
  vite: { plugins: [boardFile(fileURLToPath(new URL("./e2e/fixture-board.json", import.meta.url))), extraBoardFile(undefined)] },
};
