import { defineConfig } from "astro/config";
import { fileURLToPath } from "node:url";
import { boardFile } from "./src/lib/board-file.ts";

// Static site: board.json is read and validated at build time, no client-side JS.
export default defineConfig({
  // Stylesheets as files, never inlined: the Content Security Policy allows no inline style.
  build: { format: "file", inlineStylesheets: "never" },
  devToolbar: { enabled: false },
  server: { port: 4321 },
  // The page reads the board's bytes from this plugin's module, as the CLI reads them.
  vite: { plugins: [boardFile(fileURLToPath(new URL("./board.json", import.meta.url)))] },
});
