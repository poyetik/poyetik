# roadmap

The public roadmap of the project: a kanban board whose data lives in `board.json` (versioned), edited only through its command-line tool, and shown by a static Astro page with no JavaScript.

| Path | What |
|---|---|
| `board.json` | The board: cards, their columns, milestones and ordered steps |
| `src/lib/board.ts` | The board model: parsing (every field proven at the boundary) and every edit, as pure functions |
| `src/lib/board-file.ts` | The Vite plugins that serve `board.json`'s bytes to the page's build, and those of a second board when one is named, which the page reads with the CLI's own reader (`parseBoardBytes`) |
| `src/lib/failure.ts` | Why an operation on a file failed, in words for a message that names the file, shared by the CLI and the page |
| `src/lib/view.ts` | The board prepared for display: cards grouped by column, step statuses, steps grouped by review block (the column order on screen is described there) |
| `src/cli/` | The command-line tool (`pnpm roadmap`), the only way to change `board.json` |
| `src/components/Board.astro`, `src/pages/index.astro` | The page, under a strict Content Security Policy (`src/lib/csp.ts`) |
| `e2e/` | End-to-end tests, with axe, on the browsers and devices of `playwright.config.ts` |

```sh
pnpm roadmap help   # every command: list, show, add, move, edit, rm, title, step …, validate
pnpm -w roadmap help  # the same, from any directory of the repository (the root's script)
pnpm dev            # http://localhost:4321
pnpm check          # types, lint, unit tests at 100% coverage, build, end-to-end tests
```

A local build may show a second board file beside `board.json`: the variable `ROADMAP_EXTRA_BOARD`, set to the path of a board the roadmap CLI writes, adds that board's cards after the board's in each column, each card of the page with a badge of its origin (Public or Extra), under `board.json`'s title (`extraBoardPath`, `pageView`). Set but empty, it fails the build; unset, the page is the board's alone, its built files byte for byte the same as without the feature. The published page is built without it. The end-to-end tests audit a page of two boards built from fixtures (`astro.extra.config.mjs`, `e2e/extra.spec.ts`).

In a card of the `doing` column, the first step not done of the lowest review block still open is shown "In progress", or, when every block is done, the first not done in no block (`currentStepIndex`); elsewhere no step is. A step may belong to a review block (`pnpm roadmap step block`): the page groups a card's steps by block, and a block, ended by a deep review, its decided fixes and a pull request whose full check is green, is done when all its steps are. `pnpm roadmap validate` reports the block numbers below a card's highest that no step uses, and every `pnpm roadmap step` command prints them after the card it changed, each with the command that shows that card.
