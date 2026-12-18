# tooling

Shared development tooling of the monorepo.

| Package | Contents |
|---|---|
| `config/` (`@poyetik/config`) | The TypeScript policy of every package: strict settings, the ESLint configuration (`eslint.ts`) with its own rules and gates, the modules packages share (listed in its README); each fixture refused by exactly the rules it breaks, near misses by none |
| `oracle/` (`@poyetik/oracle`) | The independent conformance oracle, sharing no code with the engine: rereads the WAV files and images the native renderers wrote, recomputes their hashes and checks each against its definition; reads the visual cases as `visual-cli` does, refusing the shared invalid corpus; writes the settling vectors |
| `wgsl/` | The WGSL proof suite, Rust crates in a Cargo workspace of their own (`tooling/wgsl/README.md`): `wgsl-test`, which validates WGSL shaders with naga (refusing sources too deep or too broad for it, and holding each to its file's proof tier), measures naga's tree of a valid one, runs compute kernels on wgpu, alone or chained on buffers that stay on the GPU, and compares their buffers with a reference, and its fuzz targets, in a workspace of their own (`fuzz/`) |
| `wasm-build/` (`@poyetik/wasm-build`) | Builds the WebAssembly modules of the engine, the visual library and the page reproducibly and proves it: each package names its modules and wires three entry points (build, reproducibility, the IR the zero tests gate reads); holds the instrumenter, the count by function and the benchmarks' command |

Each pnpm package is checked with `pnpm check` in its folder; `cargo xtask check` runs them all, each followed by its mutation testing (Stryker), which it runs itself; `cargo xtask mutants <package directory or source>` runs every mutant of one.
