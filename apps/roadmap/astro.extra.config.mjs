import { fileURLToPath } from "node:url";
import fixture from "./astro.fixture.config.mjs";
import { boardFile, extraBoardFile } from "./src/lib/board-file.ts";

// The fixture page with a second board (e2e/fixture-extra-board.json), into its own directory:
// the page of two boards, each card with its origin, audited by e2e/extra.spec.ts whatever the
// environment names. The production configuration and page are unchanged.
export default {
  ...fixture,
  outDir: "./dist-extra",
  vite: {
    plugins: [
      boardFile(fileURLToPath(new URL("./e2e/fixture-board.json", import.meta.url))),
      extraBoardFile(fileURLToPath(new URL("./e2e/fixture-extra-board.json", import.meta.url))),
    ],
  },
};
