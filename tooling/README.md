# tooling

Shared development tooling of the monorepo.

| Package | Contents |
|---|---|
| `config/` (`@poyetik/config`) | The TypeScript policy of every package: strict settings (`tsconfig.base.json`), the ESLint configuration (`eslint.ts`), its rules (`imports.ts`, `inferred.ts`) and gates (`gates.ts`), and the modules packages share (`one-line.ts`, `playwright.ts`, `manifest.ts`); each fixture refused by exactly the rule it breaks (`pnpm check`: typecheck, lint, 100% coverage; mutation testing: no surviving mutant) |
| `oracle/` (`@poyetik/oracle`) | The independent conformance oracle, sharing no code with the engine: rereads the WAV files and images the native renderers wrote, recomputes their hashes and checks each against its definition; reads the visual cases as `visual-cli` does, refusing the shared invalid corpus; writes the settling vectors |
| `wasm-build/` (`@poyetik/wasm-build`) | Builds a WebAssembly module of the project reproducibly and proves it, for the engine's and the visual library's packages alike: each names its module and wires two entry points to it; holds the instrumenter and the command of the cost benchmarks |

Each package is checked with `pnpm check` in its folder; `cargo xtask check` runs them all, each followed by its mutation testing (Stryker), which it runs itself; `cargo xtask mutants <package directory or source>` runs every mutant of one.
