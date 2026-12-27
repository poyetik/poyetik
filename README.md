# Poyetik

A visual audio patching environment (boxes connected by cables), with a Rust engine (WebAssembly on the web, native elsewhere). The full patcher is a desktop application, without limits; a lighter version, with limits, runs in the browser. A finished patch exports to native apps and plugins, user interface included.

The core promise: **the engine produces exactly the same samples, bit for bit, on every target**, and a strict, public testing policy proves it.

> Status: early development. See the [roadmap](apps/roadmap/) for what is done and what comes next.

## Repository

A monorepo of separate parts:

| Path | Contents |
|---|---|
| `spec/` | Patch format, render hash and image hash specifications, the measurements, the [engine design decisions](spec/engine-design.md) and the [visual library's](spec/visual-design.md) |
| `crates/` | The two libraries and project automation: the engine (`audio-core`, `no_std`, no `unsafe`, the boxes, the patch reader, the render hash, the command-line renderer), the visual library (`visual-core`, the boxes, the image hash, the host's safe view, the test bench, the command-line renderer, the GPU renderer in a workspace of its own), the coordinating layer (`coordinator`), and `xtask`: every crate in [`crates/README.md`](crates/README.md) |
| `bindings/` | Developer SDKs around the libraries: `audio-wasm/`, the engine in browsers and Node; `visual-wasm/`, the visual library alone, tested in Node (in browsers, each thread of the product loads one module linking what it needs); `web-page/`, the page module |
| `apps/` | Applications: the playground and the public roadmap |
| `conformance/` | Reference cases and expected hashes, of sound and of images, checked on every target |
| `tooling/` | Shared development tooling: the strict TypeScript policy (`@poyetik/config`), the independent conformance oracle, the reproducible WebAssembly build (`@poyetik/wasm-build`) and the WGSL proof suite (`tooling/wgsl/`: `wgsl-test`) |
| `GLOSSARY.md` | The words of the project, and the name each takes in the patch format and the code |
| `CLAUDE.md` | Project rules: language, proof, typing, testing, documentation, versioning |
| `CHANGELOG.md` | Notable changes, per version |
| `CONTRIBUTING.md`, `CLA.md` | How to contribute, and the contributor license agreement |
| `LICENSE-MIT`, `LICENSE-APACHE`, `apps/LICENSE` | The license texts: see [License](#license) |

## Requirements

macOS or Linux (on Windows, use WSL2). `cargo xtask check` checks every tool first and says how to install what is missing; in short:

- A C toolchain, which Rust links through (`cc`): the Command Line Tools on macOS, `build-essential` or an equivalent on Linux.
- [rustup](https://rustup.rs): the pinned toolchain (`rust-toolchain.toml`) installs itself. The checks also need the nightly xtask pins (`NIGHTLY_TOOLCHAIN`, with the components of `NIGHTLY_COMPONENTS`) for branch coverage, Miri, and the float-method audit, which reads its `rust-src`; `cargo xtask check` names it and how to install it when it is missing.
- On Linux, a Vulkan driver, which the tests of the workspaces apart render on (on Ubuntu, `mesa-vulkan-drivers`); on macOS, Metal is built in.
- `cargo install --locked cargo-llvm-cov@0.9.1 cargo-mutants@27.1.0 cargo-deny@0.20.2 cargo-nextest@0.9.152 cargo-fuzz@0.13.2` (the exact versions the checks require: xtask's `PINNED_TOOLS`, which its tied versions gate holds this line to).
- Node.js, exactly the release in `.node-version` (the one CI installs; the preflight refuses any other, though the packages' `engines` accept every release from xtask's `NODE_FLOOR` on) and pnpm, exactly the release `packageManager` names in `package.json` (`corepack enable` gives it; CI installs it, and the preflight refuses any other), then `pnpm install` at the root, and `pnpm exec playwright install` in each package with end-to-end tests (`bindings/audio-wasm`, `apps/playground`, `apps/roadmap`).

## Checking

```sh
cargo xtask check          # every check, one after another, cheapest first; mutation testing of the changes only (see below)
cargo xtask check --full   # every check and every mutant
cargo xtask check --gates  # the preflight and the static gates of both modes only, their tool runs included, the changed lines' mutants built and none tested (needs the network)
cargo xtask check --light  # what the pre-push hook runs: the gates, then the builds, tests and coverage of what a change reaches, no mutant tested
cargo xtask list           # what they are (`list --full`: those of `check --full`)
cargo xtask mutants <target>  # every mutant of a crate, a Rust file, a TypeScript package or one of its sources
cargo xtask mutants --changed <revision>  # the Rust lines changed since the merge base of HEAD with <revision> only, the root's never widened
```

The pre-push hook runs `cargo xtask pre-push`, which refuses uncommitted changes and a pushed commit other than the one checked out, then runs `cargo xtask check --light` (`--full` when a tag is pushed), whose selection `cargo xtask help` states (xtask's `light_steps`), without mutation testing, which a pull request's CI run proves: a pull request into the integration branch, `dev`, runs the default check's parts (`cargo xtask check --part <part>` runs one), which mutate its changes only, and every other run, a pull request into `main` included, runs `cargo xtask check --full`, split into parallel jobs, one per part of `cargo xtask list --full --parts` (`cargo xtask check --full --part <part>` runs one), and, on a full run, a Windows job, which runs the one platform part, `windows`: the tests of the workspaces apart on Direct3D 12, on WARP, Microsoft's software rasterizer, on the CPU, never on a GPU. The default check mutation tests only what changed: Rust since the merge base (`MUTATION_BASES`), but the crates an earlier default check of the same base proved and left unchanged (its mutation proof record, which `--full` never reads), TypeScript since the last local Stryker run (its incremental file), so a green default check does not prove a green full check; `CLAUDE.md` (CI) says what each proves and when the full check is required.

### Optional machine settings

The checks build, link and start many test programs (mutation testing builds the workspace again for each mutant), so the machine's linker, file indexer and malware scanner weigh on how long they take. None of these settings is required, and the checks never depend on one; each may save time on its platform:

- macOS: keep the Command Line Tools up to date (their recent releases link with Apple's faster linker), and exclude the repository's `target/` folder from Spotlight (System Settings, Spotlight, Search Privacy).
- Linux: the pinned toolchain already links with its own fast linker on x86_64; exclude `target/` from any file indexer that runs.
- Windows (WSL2): keep the repository in the WSL2 file system rather than below `/mnt/c`.

A new build of the compiler, or of the C compiler driver `cc` every build links through, is an input of every test program, and xtask's tests run git: the mutation proof record of the default check names the three, so the first default check after an update of one mutates as if there were no record.

## License

Two licenses, by folder, each stated in the part's manifest (its SPDX identifier) and checked by `cargo xtask check` (xtask's `part_license_gate`):

- **`apps/`**, the applications: the [PolyForm Perimeter License 1.0.1](apps/LICENSE) with an additional permission for exports (`LicenseRef-PolyForm-Perimeter-1.0.1-Exports`, not on the SPDX list). Source-available: you may use, copy, modify and redistribute them for any purpose, commercial use included, but providing others a product that competes with them: another patching environment or builder of cross-media software made from their code.
- **Everything else** (the engine and its libraries, the bindings, the specifications, the conformance cases, the tooling): open source, under the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your choice (`MIT OR Apache-2.0`). No open part depends on an application.

**What you create is yours.** Patches, sounds, music, and the apps and plugins you export from them belong to you, and you may use and sell them as you wish. The parts of the applications (`apps/`) an export carries come with it free of their license's notices and noncompete: no notice to ship and no limit on use (`apps/LICENSE`, "Additional Permission: Exports"), unless the export is itself a patching environment or a builder of programs from patches. The open parts it carries (the engine and its libraries, under `MIT OR Apache-2.0`) and third-party libraries keep their own notices, which the export ships (roadmap #6 step 5).

Contributions are accepted under the [contributor license agreement](CONTRIBUTING.md).

## Versioning

[Semantic Versioning](https://semver.org); every notable change is recorded in [`CHANGELOG.md`](CHANGELOG.md). Commit messages follow [Conventional Commits](https://www.conventionalcommits.org).
