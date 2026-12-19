# config

`@poyetik/config`: the strict TypeScript policy of every package, in one place.

| Path | What |
|---|---|
| `tsconfig.base.json` | The strictest compiler settings, extended by every package |
| `eslint.ts` | `strict(directory, ignores, ...extra)`: the shared ESLint configuration (no casts, no `any`, no inline disabling, strict booleans, exhaustive switches, every item documented …) |
| `one-line.ts` | `oneLine(text, max)`: untrusted text escaped and bounded (to `MAX_LINE_CHARS` characters by default, `max` a positive integer) for one line of a command-line tool, as `audio_patch::safe_message` does in Rust (tested on `spec/safe-message-vectors.json`); `boundedLine(prefix, reason, remedy)`, a printed line bounded whole at `MAX_LINE_CHARS`, its prefix and remedy kept whole; `firstUnsafe(text)` for the readers that refuse such text; `shellWord(path)`, a path absolute as one word of a shell, for the hints that name it |
| `playwright.ts` | What the Playwright configurations of the packages compute and share, measured and mutated here: `projects(devices, timeZones, locales, extra)`, the browser projects of `BROWSERS` numbered over the test matrix, each emulating a time zone and a locale other than `unemulated()`'s (the machine's zone, Playwright's default locale) through `emulation(timeZones, locales, index)` and `inTurn(values, index)`; `freePort(variable, host, listen)`, a free port per run, read from its variable by `portIn(variable, text)` or found by a `ListenOnce` (`systemPort(host)` by default); and `SHARED`, the settings every configuration runs with |
| `checkout.ts` | `checkoutRoot(from)` and `inCheckout(relative, from)`: the root of the checkout a file belongs to (the nearest folder holding `CHECKOUT_MARKER`, pnpm's workspace) and a file of it, read there only: the one walk up the folders the packages' tests make to reach the shared files |
| `collections.ts` | `collections(action)` and `repeat(times, action)`: the garbage collections an action causes, counted from a fully collected heap, for every package's allocation tests (run with `--expose-gc` and a small young generation) |
| `matrix.ts` | `testMatrix(from)` and `parseTestMatrix(json)`: the shared test matrix (`MATRIX_FILE`), its one reader, every key checked and typed (`TestMatrix`): the values every package's tests iterate, never retyped |
| `manifest.ts` | `manifestScripts(directory)` and `manifestExports(directory)`: the scripts of a package's manifest (`MANIFEST`) and the names of its exports, read as strict UTF-8 from a directory URL ending with `/`, the one reader of a `package.json` in the TypeScript of the repository (`MANIFEST_READERS`), which hands out no version |
| `imports.ts` | `testCodeRule`, the policy's own rule `poyetik/test-code-imports`: code that is no test code (`TEST_FILES`, and the runners' configurations, `RUNNER_CONFIGS`) opens no test code, by any literal module reference a bundler or a runtime follows, read on the TypeScript compiler's syntax tree, a subpath import (`#…`) refused whatever it names |
| `inferred.ts` | `inferredRule`, the policy's own rule `poyetik/inferred-type-parameters`: a type parameter of an exported function, or of a public method of an exported class, is carried by a required argument, read on the TypeScript compiler's syntax tree, within the limits the header of `inferred.ts` states, each with its roadmap step |
| `gates.ts` | `citations`, `uncited` and `unmatched`: the rules of `CLAUDE.md` the lint messages cite, and the reviewed patterns a test still matches, measured and mutated here |
| `test/policy/` | The lint fixtures, linted by glob in every folder: one or more per lint rule, each refused by exactly the rules it breaks, and fixtures that break none (`clean.ts`, and the near misses each rule must let pass); `ts/` holds a module driver's code (`MODULE_DRIVERS`) |
| `test/compiler/` | One fixture per strict compiler setting, each breaking it |
| `test/linted.test.ts` | Every tracked TypeScript or JavaScript file of the repository is linted by its package's configuration, but for a reviewed list, each with what proves it instead |

The tests prove the policy: each fixture must be rejected by exactly the rules it breaks, as errors, and a fixture that breaks none by none. A rule turned off or weakened fails them, and so does a rule the policy sets (`RULES`) or a JSDoc context it requires (`JSDOC_CONTEXTS`) that no fixture breaks.

```sh
pnpm check   # types, lint (the policy lints itself), the policy tests at 100% coverage
```
