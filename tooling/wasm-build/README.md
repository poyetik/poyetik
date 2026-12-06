# wasm-build

Builds a WebAssembly module of the project, proves the build reproducible and counts what the module executes, for every package that ships one: the audio engine's (`bindings/audio-wasm`, `audio-wasm`), the visual library's (`bindings/visual-wasm`, `visual-wasm`) and the page module (`bindings/web-page`, `web-page`). Each package names its modules (`WasmModule`: its cargo package, what messages call it, the file it is copied to, other files it is copied to, the variables its build is given; the engine has one per engine block) and keeps two thin entry points calling these functions; the logic is written and tested once, here.

| Path | What |
|---|---|
| `src/wasm.ts` | The module descriptor, the cargo arguments, the rustc flags that remap every path of the building machine, reading cargo's messages and rustc's answers, what makes two builds not reproducible, and where a build that emits the IR of its crates writes it |
| `src/instrument.ts` | The instrumenter of the cost benchmarks (`spec/benchmarks.md`): rewrites a module so that it counts the WebAssembly instructions it executes, deterministically; used by every library's benchmarks |
| `src/bench.ts` | The cost benchmarks' harness (`@poyetik/wasm-build/bench`): counts compared with a baseline within a tolerance, the laws they obey, and the one command that checks or blesses them (`benchMain`), refusing a tolerance that is not a finite percentage and measurements that are not whole counts, each once; each library gives its own measurements and laws (`Benchmarks`): the visual library's so far, the engine's to come here at roadmap #24 step 165 |
| `src/testing/assemble.ts` | Hand-assembled modules for the instrumenter's tests, exported (`@poyetik/wasm-build/testing/assemble`) to the benchmarks' tests of each library; test code measured and mutated as the sources are |
| `src/testing/scripts.ts` | Runs a package's scripts as processes for the tests of their command-line contract, each bounded in time, exported (`@poyetik/wasm-build/testing/scripts`) to the script tests of the packages that build a module; test code measured and mutated as the sources are |
| `src/cli.ts` | The three commands, everything they touch injected (`Io`): `buildMain` (build each module in a target directory of its own, `wasm-build/<file>` of the one cargo would use, so that a module's variables never rebuild another's crates, and copy it to its files in `dist/`) and `reproducibleMain` (build every module in a fresh target directory, then again in a second one in the reverse order, the two directories shared by the modules; compare each module's two builds and look for paths of the machine; report every module, then one `error:` line counting those that are not reproducible) and `irMain` (build each module as `buildMain` does, then again with the IR of its crates emitted, in `ir/<file>` of the directory cargo would use, kept for `cargo xtask check`'s zero tests gate; check both builds are the same bytes, and print one JSON line per module: its file, its path and the paths of its IR) |
| `src/io.ts` | The real outside world of the commands: this process, its files and cargo |

```sh
pnpm check   # types, lint, unit tests at 100% coverage
```
