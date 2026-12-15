import { defineConfig } from "astro/config";
import { env } from "node:process";
import { fileURLToPath } from "node:url";
import { boardFile, extraBoardFile, extraBoardPath } from "./src/lib/board-file.ts";

// Static site: board.json is read and validated at build time, no client-side JS.
export default defineConfig({
  // Stylesheets as files, never inlined: the Content Security Policy allows no inline style.
  build: { format: "file", inlineStylesheets: "never" },
  devToolbar: { enabled: false },
  server: { port: 4321 },
  // The page reads the board's bytes from this plugin's module, as the CLI reads them, and the
  // bytes of the second board the environment names, if any (`extraBoardPath`).
  vite: { plugins: [boardFile(fileURLToPath(new URL("./board.json", import.meta.url))), extraBoardFile(extraBoardPath(env))] },
});
