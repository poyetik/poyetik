//! Tests of the steps of the check: commands, actions, their verdicts, and the order they run in.

use core::num::NonZeroUsize;
use std::path::Path;

use crate::tests::{
    CHANGES_MODE, FAKE_JOBS, HISTORY_LINES, LICENSE_LINES, METADATA, PACKAGE, PINS_LISTED, cite,
    command_lines, elapsed, expected_checks, failed, fixture_metadata, one_mutant, passing,
    run_cli, scratch, targets_metadata, test_code_gate, test_data_gate, untested_targets_gate,
    unviable_names_gate, visual_binaries, visual_crates,
};
use crate::{
    Action, CARGO_TOML, CHANGELOG, Cmd, Coverage, Dir, EQUIVALENT_REVIEWED, Failure, MUTANTS_OUT,
    Mode, PACKAGES, Step, UNSAFE_FILES, UNVIABLE_REPORT, UNVIABLE_REVIEWED, check_steps,
    package_jsons, run_steps,
};

/// What each step of the default check does, in order, as `command_lines` says it.
const DEFAULT_PIPELINE: &[&str] = &[
    "preflight",
    "mutant left gate",
    "tree recorded",
    "Root: pnpm install --frozen-lockfile",
    "fresh tooling/config/coverage tooling/config/reports/mutation tooling/oracle/coverage tooling/oracle/reports/mutation tooling/wasm-build/coverage tooling/wasm-build/reports/mutation bindings/audio-wasm/coverage bindings/audio-wasm/reports/mutation bindings/visual-wasm/coverage bindings/visual-wasm/reports/mutation bindings/web-page/coverage bindings/web-page/reports/mutation apps/playground/coverage apps/playground/reports/mutation apps/roadmap/coverage apps/roadmap/reports/mutation",
    "fresh bindings/audio-wasm/dist bindings/visual-wasm/dist bindings/web-page/dist",
    "equivalent gate",
    "bypass gate",
    "unsafe gate",
    "library lints gate",
    "cargo config gate",
    "test code gate",
    "test data gate",
    "untested targets gate",
    "unviable names gate",
    "conformance cargo run --package audio-cli --locked --quiet -- check conformance --spent target/xtask/spent-algorithms.json",
    "Root: cargo run --release --package visual-cli --locked --quiet -- check conformance/visual",
    "Root: cargo deny --locked check",
    "Root: cargo deny --manifest-path crates/visual-gpu/Cargo.toml --locked check",
    "Root: cargo deny --manifest-path tooling/wgsl/Cargo.toml --locked check",
    "Root: cargo deny --manifest-path tooling/wgsl/fuzz/Cargo.toml --locked check",
    "vendored gate",
    "dependency gate",
    "pin gate",
    "build-time code gate",
    "library gate",
    "part license gate",
    "math layer gate",
    "supply chain gate",
    "CPU reference gate",
    "membership gate",
    "readme gate",
    "citation gate",
    "list counts gate",
    "vocabulary gate",
    "conflict marker gate",
    "source kinds gate",
    "retired patterns gate",
    "runnable hints gate",
    "hermetic git gate",
    "delegating new gate",
    "split boxes gate",
    "register names gate",
    "corpus sources gate",
    "version gate",
    "history gate",
    "workflow gate",
    "parts gate",
    "zero tests",
    "Root: pnpm audit --audit-level=low",
    "license gate",
    "stryker config gate",
    "package check gate",
    "Root: cargo fmt --all --check",
    "Root: cargo clippy --workspace --all-targets --locked",
    "float method gate",
    "Root: cargo doc --workspace --no-deps --document-private-items --locked",
    "Root: cargo test --workspace --locked -- --include-ignored",
    "Root: cargo fmt --manifest-path crates/visual-gpu/Cargo.toml --all --check",
    "Root: cargo clippy --manifest-path crates/visual-gpu/Cargo.toml --workspace --all-targets --locked",
    "Root: cargo clippy --manifest-path crates/visual-gpu/Cargo.toml --workspace --all-targets --locked --target x86_64-pc-windows-msvc",
    "Root: cargo doc --manifest-path crates/visual-gpu/Cargo.toml --workspace --no-deps --document-private-items --locked",
    "Root: cargo test --manifest-path crates/visual-gpu/Cargo.toml --workspace --locked -- --include-ignored",
    "Root: cargo fmt --manifest-path tooling/wgsl/Cargo.toml --all --check",
    "Root: cargo clippy --manifest-path tooling/wgsl/Cargo.toml --workspace --all-targets --locked",
    "Root: cargo clippy --manifest-path tooling/wgsl/Cargo.toml --workspace --all-targets --locked --target x86_64-pc-windows-msvc",
    "Root: cargo doc --manifest-path tooling/wgsl/Cargo.toml --workspace --no-deps --document-private-items --locked",
    "Root: cargo test --manifest-path tooling/wgsl/Cargo.toml --workspace --locked -- --include-ignored",
    "Root: cargo test --manifest-path crates/visual-gpu/Cargo.toml --package wgpu-hal --lib --locked",
    "Root: cargo fmt --manifest-path tooling/wgsl/fuzz/Cargo.toml --all --check",
    "Root: cargo clippy --manifest-path tooling/wgsl/fuzz/Cargo.toml --workspace --all-targets --locked",
    "wgsl gate",
    "wgsl copies gate",
    "Root: cargo run --manifest-path crates/visual-gpu/Cargo.toml --locked --quiet -- check",
    "doc tests",
    "loaded files gate",
    "fused build",
    "optimized build",
    "Root: cargo build --package audio-core --package audio-boxes --package audio-patch --package audio-hash --package audio-host --package visual-core --package visual-boxes --package visual-hash --package visual-host --package coordinator --locked --target aarch64-apple-darwin",
    "Root: cargo build --package audio-core --package audio-boxes --package audio-patch --package audio-hash --package audio-host --package visual-core --package visual-boxes --package visual-hash --package visual-host --package coordinator --locked --target x86_64-unknown-linux-gnu",
    "Root: cargo build --package audio-core --package audio-boxes --package audio-patch --package audio-hash --package audio-host --package visual-core --package visual-boxes --package visual-hash --package visual-host --package coordinator --locked --target wasm32-unknown-unknown",
    "Root: cargo build --package audio-core --package audio-boxes --package audio-patch --package audio-hash --package audio-host --package visual-core --package visual-boxes --package visual-hash --package visual-host --package coordinator --locked --target thumbv7em-none-eabihf",
    "Root: cargo clippy --package fpenv --package audio-cli --package audio-boxes --package audio-core --package visual-cli --all-targets --locked --target aarch64-apple-darwin",
    "Root: cargo clippy --package fpenv --package audio-cli --package audio-boxes --package audio-core --package visual-cli --all-targets --locked --target x86_64-unknown-linux-gnu",
    "Root: cargo build --lib --package fpenv --package audio-cli --locked --target aarch64-apple-darwin",
    "Root: cargo build --lib --package fpenv --package audio-cli --locked --target x86_64-unknown-linux-gnu",
    "fresh target/coverage",
    "coverage locality",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/audio-core/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/audio-core.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/audio-boxes/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/audio-boxes.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/audio-patch/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/audio-patch.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/audio-hash/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/audio-hash.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/audio-host/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/audio-host.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/visual-core/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/visual-core.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/visual-boxes/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/visual-boxes.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/visual-hash/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/visual-hash.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/visual-testkit/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/visual-testkit.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/visual-cli/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/visual-cli.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/visual-host/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/visual-host.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/visual-gpu/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/visual-gpu.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path bindings/visual-wasm/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/visual-wasm.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/alloc-counter/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/alloc-counter.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/fpenv/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/fpenv.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/audio-battery/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/audio-battery.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/audio-testkit/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/audio-testkit.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/audio-cli/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/audio-cli.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path bindings/audio-wasm/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/audio-wasm.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/coordinator/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/coordinator.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path bindings/web-page/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/web-page.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path tooling/wgsl/wgsl-test/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/wgsl-test.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/xtask/Cargo.toml --lib --locked --branch --json --summary-only --output-path target/coverage/xtask.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/visual-cli/Cargo.toml --locked --branch --json --summary-only --output-path target/coverage/visual-cli-main.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/visual-gpu/Cargo.toml --locked --branch --json --summary-only --output-path target/coverage/visual-gpu-main.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/audio-cli/Cargo.toml --locked --branch --json --summary-only --output-path target/coverage/audio-cli-main.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path tooling/wgsl/wgsl-test/Cargo.toml --locked --branch --json --summary-only --output-path target/coverage/wgsl-test-main.json -- --include-ignored",
    "coverage cargo +nightly-2026-11-01 llvm-cov --manifest-path crates/xtask/Cargo.toml --locked --branch --json --summary-only --output-path target/coverage/xtask-main.json -- --include-ignored",
    concat!(
        "Root: cargo +nightly-2026-11-01 mi",
        "ri test --package visual-wasm --package alloc-counter --package audio-wasm --package web-page --locked -- --include-ignored"
    ),
    "fresh target/wgsl-fuzz/validate/corpus target/wgsl-fuzz/validate/crashes target/wgsl-fuzz/kernel/corpus target/wgsl-fuzz/kernel/crashes",
    "wgsl fuzz cargo +nightly-2026-11-01 fuzz run --fuzz-dir tooling/wgsl/fuzz validate target/wgsl-fuzz/validate/corpus -- -seed=1 -runs=100000 -artifact_prefix=target/wgsl-fuzz/validate/crashes/",
    "wgsl fuzz cargo +nightly-2026-11-01 fuzz run --fuzz-dir tooling/wgsl/fuzz kernel target/wgsl-fuzz/kernel/corpus -- -seed=1 -runs=100000 -artifact_prefix=target/wgsl-fuzz/kernel/crashes/",
    "Package(\"tooling/config\"): pnpm run typecheck",
    "Package(\"tooling/config\"): pnpm run lint",
    "Package(\"tooling/config\"): pnpm run test",
    "Package(\"tooling/config\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json",
    "typescript reports gate of tooling/config",
    "typescript scope gate of tooling/config",
    "fresh target/conformance target/visual-conformance",
    "Root: cargo run --package audio-cli --locked --quiet -- export conformance target/conformance",
    "Root: cargo run --release --package visual-cli --locked --quiet -- export conformance/visual target/visual-conformance",
    "Root: cargo build --package visual-cli --locked --quiet",
    "Package(\"tooling/oracle\"): pnpm run typecheck",
    "Package(\"tooling/oracle\"): pnpm run lint",
    "Package(\"tooling/oracle\"): pnpm run test",
    "Package(\"tooling/oracle\"): pnpm run oracle",
    "Package(\"tooling/oracle\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json",
    "typescript reports gate of tooling/oracle",
    "typescript scope gate of tooling/oracle",
    "Package(\"tooling/wasm-build\"): pnpm run typecheck",
    "Package(\"tooling/wasm-build\"): pnpm run lint",
    "Package(\"tooling/wasm-build\"): pnpm run test",
    "Package(\"tooling/wasm-build\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json",
    "typescript reports gate of tooling/wasm-build",
    "typescript scope gate of tooling/wasm-build",
    "Package(\"bindings/audio-wasm\"): pnpm run build",
    "Package(\"bindings/audio-wasm\"): pnpm run typecheck",
    "Package(\"bindings/audio-wasm\"): pnpm run lint",
    "Package(\"bindings/audio-wasm\"): pnpm run test",
    "Package(\"bindings/audio-wasm\"): pnpm run benchmarks:check",
    "Package(\"bindings/audio-wasm\"): pnpm run test:allocation",
    "Package(\"bindings/audio-wasm\"): pnpm run test:reproducible",
    "Package(\"bindings/audio-wasm\"): pnpm run test:e2e",
    "Package(\"bindings/audio-wasm\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json",
    "typescript reports gate of bindings/audio-wasm",
    "typescript scope gate of bindings/audio-wasm",
    "Package(\"bindings/visual-wasm\"): pnpm run build",
    "Package(\"bindings/visual-wasm\"): pnpm run typecheck",
    "Package(\"bindings/visual-wasm\"): pnpm run lint",
    "Package(\"bindings/visual-wasm\"): pnpm run test",
    "Package(\"bindings/visual-wasm\"): pnpm run test:reproducible",
    "Package(\"bindings/visual-wasm\"): pnpm run benchmarks:check",
    "Package(\"bindings/visual-wasm\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json",
    "typescript reports gate of bindings/visual-wasm",
    "typescript scope gate of bindings/visual-wasm",
    "Package(\"bindings/visual-wasm\"): pnpm run build",
    "Package(\"bindings/web-page\"): pnpm run build",
    "Package(\"bindings/web-page\"): pnpm run typecheck",
    "Package(\"bindings/web-page\"): pnpm run lint",
    "Package(\"bindings/web-page\"): pnpm run test",
    "Package(\"bindings/web-page\"): pnpm run test:reproducible",
    "Package(\"bindings/web-page\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json",
    "typescript reports gate of bindings/web-page",
    "typescript scope gate of bindings/web-page",
    "Package(\"bindings/audio-wasm\"): pnpm run build",
    "Package(\"bindings/web-page\"): pnpm run build",
    "Package(\"apps/playground\"): pnpm run typecheck",
    "Package(\"apps/playground\"): pnpm run lint",
    "Package(\"apps/playground\"): pnpm run test",
    "Package(\"apps/playground\"): pnpm run test:allocation",
    "Package(\"apps/playground\"): pnpm run build",
    "Package(\"apps/playground\"): pnpm run test:e2e",
    "Package(\"apps/playground\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json",
    "typescript reports gate of apps/playground",
    "typescript scope gate of apps/playground",
    "Package(\"apps/roadmap\"): pnpm run typecheck",
    "Package(\"apps/roadmap\"): pnpm run lint",
    "Package(\"apps/roadmap\"): pnpm run test",
    "Package(\"apps/roadmap\"): pnpm run build",
    "Package(\"apps/roadmap\"): pnpm run test:e2e",
    "Package(\"apps/roadmap\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json",
    "typescript reports gate of apps/roadmap",
    "typescript scope gate of apps/roadmap",
    "fresh mutants.out",
    "rust mutants of the changes (3 jobs)",
    "unviable gate (Partial)",
    "fresh mutants.out-corpus",
    "corpus mutants (Changes { jobs: 3 })",
    "unviable reviews current",
    "mutation proof recorded",
    "tree unchanged",
];

#[test]
fn lists_every_check_in_order() {
    assert_eq!(
        command_lines(&check_steps(CHANGES_MODE)),
        DEFAULT_PIPELINE,
        "the default check pipeline"
    );
}

/// The name of each step of the default check, in order.
const DEFAULT_CHECK_NAMES: &[&str] = &[
    "Tools and platform",
    "No mutant left in place in the GPU workspace",
    "Working tree recorded",
    "JavaScript dependencies",
    "Fresh TypeScript report directories",
    "Fresh TypeScript build outputs",
    "TypeScript equivalent mutants reviewed",
    "Every bypass of coverage or mutation testing reviewed",
    "Unsafe code confined to the audited files",
    "Every root of both libraries denies its lints; every `no_std` crate built for every portability target or listed",
    "Cargo configuration: no build flag, a locked alias, the workspaces apart sharing the root's settings, the WGSL tools on the GPU renderer's naga",
    "Test code only in tests/ and declared *_tests.rs files; a Rust test compares an error whole; a crate forcing a host mode runs its laws optimized; no equality over raw floats unless reviewed; no name two audio crates export",
    "The tests of each crate read only its declared test data; each Rust command-line tool's tests read the shared vectors; every decimal of the JSON files is read exactly",
    "Tests turned off only where no test can hide, doc tests kept, each compile_fail \
             naming its error code",
    "Every function a review or a specification names exists, each review naming its test; each reader of a file only a tool writes is named in the index",
    "Conformance (native)",
    "Visual conformance (native)",
    "Rust supply chain",
    "Rust supply chain (GPU workspace)",
    "Rust supply chain (WGSL tools workspace)",
    "Rust supply chain (WGSL fuzzing workspace)",
    "Every vendored crate is its published crate but its pinned patch",
    "Every direct dependency reviewed",
    "Bit-defining dependencies pinned to one exact version",
    "Every third-party build script and procedural macro reviewed; the crates each workspace apart shares with the root at one version",
    "Each library depends only on its own crates, its tests also on its test crates; every crate only tests use is shared test code; the WGSL tools on no other part",
    "Every part under the license of its folder, no open part depending on an app",
    "Box arithmetic only through the math layer: libm in audio-core and audio-testkit only, no raw float in box code, no iterator reduction outside the math layer",
    "Supply-chain configuration as xtask defines it",
    "The CPU reference built in the GPU workspace as at the root",
    "Packages and crates known to the checks, each module's crate of both kinds",
    "Every part described in a README",
    "Every roadmap step cited exists on the board, and the implementation order places each step of #12 once, in its review block's place",
    "No prose counts a typed list",
    "The words of the glossary, not their synonyms",
    "No conflict marker left in a tracked text file",
    "Every tracked text file of a known kind",
    "No pattern a fix retired, in the code it was retired from",
    "Every hint a message gives names a command a user can run",
    "Every place that starts a process is listed; every copy of git's variables is xtask's",
    "Every new of a crate is one call to a function mutation testing reaches",
    "Every box type of the audio library is written as its configuration and its state",
    "Every reason of the registers NAMED_REGISTERS lists names what exists",
    "Every source of the CPU reference mutated against the visual corpus or left out with its reason",
    "One version everywhere, changelog well formed, released sections as the integration branch holds them",
    "Commit messages, and a changelog entry for each change of behavior",
    "CI runs exactly the workflows xtask defines",
    "The parts of CI run every check of the full check once",
    "Comparisons of the shipped modules' floats with a zero, a subnormal or the smallest \
     normal, and their class tests of a zero or a subnormal, each reviewed (built with their \
     IR emitted, the same bytes)",
    "JavaScript vulnerabilities",
    "JavaScript licenses",
    "Stryker configurations hide no mutant",
    "Each package's check runs exactly the scripts the checks time",
    "Rust formatting",
    "Rust lints",
    "Float methods of the pinned toolchain banned or reviewed as deterministic",
    "Rust documentation",
    "Rust tests",
    "Rust formatting (GPU workspace)",
    "Rust lints (GPU workspace)",
    "Rust lints for Windows (x86_64-pc-windows-msvc) (GPU workspace)",
    "Rust documentation (GPU workspace)",
    "Rust tests (GPU workspace)",
    "Rust formatting (WGSL tools workspace)",
    "Rust lints (WGSL tools workspace)",
    "Rust lints for Windows (x86_64-pc-windows-msvc) (WGSL tools workspace)",
    "Rust documentation (WGSL tools workspace)",
    "Rust tests (WGSL tools workspace)",
    "Rust tests of the vendored crates' patches (GPU workspace)",
    "Rust formatting (WGSL fuzzing workspace)",
    "Rust lints (WGSL fuzzing workspace)",
    "Every WGSL shader valid, as wgpu's naga validates it",
    "The WGSL tools' copies of the project's files identical to them",
    "Visual GPU time benchmark, checked only on a GPU the baseline holds (GPU workspace)",
    "Rust doc tests, the error code of each compile_fail checked",
    "Files rustc loads: tracked, in their crate, those of tests alone named as test code",
    "Boxes unchanged under the math layer's fused multiply-add option (a test build)",
    "Host-mode laws unchanged on an optimized build (opt-level 2)",
    "Library portability (aarch64-apple-darwin)",
    "Library portability (x86_64-unknown-linux-gnu)",
    "Library portability (wasm32-unknown-unknown)",
    "Library portability (thumbv7em-none-eabihf)",
    "Native lints (aarch64-apple-darwin)",
    "Native lints (x86_64-unknown-linux-gnu)",
    "Native code of audio-cli and fpenv built, inline assembly included (aarch64-apple-darwin)",
    "Native code of audio-cli and fpenv built, inline assembly included (x86_64-unknown-linux-gnu)",
    "Fresh Rust coverage reports",
    "Rust coverage counts a crate's own unit tests only",
    "Rust coverage of audio-core: 100% by its own unit tests",
    "Rust coverage of audio-boxes: 100% by its own unit tests",
    "Rust coverage of audio-patch: 100% by its own unit tests",
    "Rust coverage of audio-hash: 100% by its own unit tests",
    "Rust coverage of audio-host: 100% by its own unit tests",
    "Rust coverage of visual-core: 100% by its own unit tests",
    "Rust coverage of visual-boxes: 100% by its own unit tests",
    "Rust coverage of visual-hash: 100% by its own unit tests",
    "Rust coverage of visual-testkit: 100% by its own unit tests",
    "Rust coverage of visual-cli: 100% by its own unit tests",
    "Rust coverage of visual-host: 100% by its own unit tests",
    "Rust coverage of visual-gpu: 100% by its own unit tests",
    "Rust coverage of visual-wasm: 100% by its own unit tests",
    "Rust coverage of alloc-counter: 100% by its own unit tests",
    "Rust coverage of fpenv: 100% by its own unit tests",
    "Rust coverage of audio-battery: 100% by its own unit tests",
    "Rust coverage of audio-testkit: 100% by its own unit tests",
    "Rust coverage of audio-cli: 100% by its own unit tests",
    "Rust coverage of audio-wasm: 100% by its own unit tests",
    "Rust coverage of coordinator: 100% by its own unit tests",
    "Rust coverage of web-page: 100% by its own unit tests",
    "Rust coverage of wgsl-test: 100% by its own unit tests",
    "Rust coverage of xtask: 100% by its own unit tests",
    "Rust coverage of the visual-cli binary: 100% by its tests",
    "Rust coverage of the visual-gpu binary: 100% by its tests",
    "Rust coverage of the audio-cli binary: 100% by its tests",
    "Rust coverage of the wgsl-test binary: 100% by its tests",
    "Rust coverage of the xtask binary: 100% by its tests",
    "Unsafe code under Miri",
    "Fresh WGSL fuzzing corpora",
    "WGSL fuzzing of validate: 100000 inputs from every tracked shader",
    "WGSL fuzzing of kernel: 100000 inputs from every tracked shader",
    "Shared TypeScript policy (each rule proven to reject what it forbids): typecheck",
    "Shared TypeScript policy (each rule proven to reject what it forbids): lint",
    "Shared TypeScript policy (each rule proven to reject what it forbids): test",
    "Mutation testing of tooling/config (what changed since the last run)",
    "TypeScript coverage and mutation reports of tooling/config",
    "Every TypeScript source of tooling/config measured and mutated, or reviewed",
    "Fresh conformance export directories",
    "Conformance export (native WAV files)",
    "Visual conformance export (the images of every visual case)",
    "Build of visual-cli unoptimized, for the oracle's differential test",
    "Conformance oracle (independent, TypeScript): typecheck",
    "Conformance oracle (independent, TypeScript): lint",
    "Conformance oracle (independent, TypeScript): test",
    "Conformance oracle (independent, TypeScript): oracle",
    "Mutation testing of tooling/oracle (what changed since the last run)",
    "TypeScript coverage and mutation reports of tooling/oracle",
    "Every TypeScript source of tooling/oracle measured and mutated, or reviewed",
    "The tool that builds the WebAssembly modules reproducibly (every WebAssembly package's): typecheck",
    "The tool that builds the WebAssembly modules reproducibly (every WebAssembly package's): lint",
    "The tool that builds the WebAssembly modules reproducibly (every WebAssembly package's): test",
    "Mutation testing of tooling/wasm-build (what changed since the last run)",
    "TypeScript coverage and mutation reports of tooling/wasm-build",
    "Every TypeScript source of tooling/wasm-build measured and mutated, or reviewed",
    "Engine WASM checks: build",
    "Engine WASM checks: typecheck",
    "Engine WASM checks: lint",
    "Engine WASM checks: test",
    "Engine WASM checks: benchmarks:check",
    "Engine WASM checks: test:allocation",
    "Engine WASM checks: test:reproducible",
    "Engine WASM checks: test:e2e",
    "Mutation testing of bindings/audio-wasm (what changed since the last run)",
    "TypeScript coverage and mutation reports of bindings/audio-wasm",
    "Every TypeScript source of bindings/audio-wasm measured and mutated, or reviewed",
    "Visual WASM checks (the same image hashes as the native renderer): build",
    "Visual WASM checks (the same image hashes as the native renderer): typecheck",
    "Visual WASM checks (the same image hashes as the native renderer): lint",
    "Visual WASM checks (the same image hashes as the native renderer): test",
    "Visual WASM checks (the same image hashes as the native renderer): test:reproducible",
    "Visual WASM checks (the same image hashes as the native renderer): benchmarks:check",
    "Mutation testing of bindings/visual-wasm (what changed since the last run)",
    "TypeScript coverage and mutation reports of bindings/visual-wasm",
    "Every TypeScript source of bindings/visual-wasm measured and mutated, or reviewed",
    "Build of bindings/visual-wasm, for the packages that use it",
    "Page module checks (the visual library and the coordinating layer in one module): build",
    "Page module checks (the visual library and the coordinating layer in one module): typecheck",
    "Page module checks (the visual library and the coordinating layer in one module): lint",
    "Page module checks (the visual library and the coordinating layer in one module): test",
    "Page module checks (the visual library and the coordinating layer in one module): test:reproducible",
    "Mutation testing of bindings/web-page (what changed since the last run)",
    "TypeScript coverage and mutation reports of bindings/web-page",
    "Every TypeScript source of bindings/web-page measured and mutated, or reviewed",
    "Build of bindings/audio-wasm, for the packages that use it",
    "Build of bindings/web-page, for the packages that use it",
    "Playground checks: typecheck",
    "Playground checks: lint",
    "Playground checks: test",
    "Playground checks: test:allocation",
    "Playground checks: build",
    "Playground checks: test:e2e",
    "Mutation testing of apps/playground (what changed since the last run)",
    "TypeScript coverage and mutation reports of apps/playground",
    "Every TypeScript source of apps/playground measured and mutated, or reviewed",
    "Roadmap checks: typecheck",
    "Roadmap checks: lint",
    "Roadmap checks: test",
    "Roadmap checks: build",
    "Roadmap checks: test:e2e",
    "Mutation testing of apps/roadmap (what changed since the last run)",
    "TypeScript coverage and mutation reports of apps/roadmap",
    "Every TypeScript source of apps/roadmap measured and mutated, or reviewed",
    "Fresh Rust mutation report",
    "Rust mutation testing of the changes",
    "Rust unviable mutants reviewed",
    "Fresh visual corpus mutation report",
    "Visual corpus kills every mutant of the CPU reference's code that writes image bytes",
    "Rust unviable mutant reviews all current",
    "Rust mutation proof recorded for the next default check",
    "Working tree unchanged by the checks",
];

#[test]
fn names_every_check_in_order() {
    let steps = check_steps(CHANGES_MODE);
    assert_eq!(
        steps
            .iter()
            .map(|step| step.name.as_str())
            .collect::<Vec<_>>(),
        DEFAULT_CHECK_NAMES,
        "step names"
    );
}

/// The steps of the default check in the order of the full check, without the two it adds
/// after its unviable gate and the visual corpus's mutation testing.
fn default_steps_as_full() -> Vec<Step> {
    let mut changes: Vec<Step> = crate::steps::full_order(CHANGES_MODE)
        .into_iter()
        .map(|(_, step)| step)
        .collect();
    let current = changes
        .iter()
        .position(|step| step.action == Action::UnviableReviewsCurrent)
        .expect("the default check refuses stale reviews");
    let before = changes
        .get(current.saturating_sub(1))
        .map(|step| step.action.clone());
    let added: Vec<Action> = before
        .into_iter()
        .chain(
            changes
                .drain(current..=current.saturating_add(1))
                .map(|step| step.action),
        )
        .collect();
    assert_eq!(
        added,
        [
            Action::CorpusMutants(CHANGES_MODE),
            Action::UnviableReviewsCurrent,
            Action::MutationProofRecorded(crate::Invocation::ByHand)
        ],
        "after the unviable gate and the visual corpus's mutation testing"
    );
    changes
}

#[test]
fn the_default_check_runs_the_steps_of_its_full_order_cheapest_first() {
    let sorted = |steps: &[Step]| {
        let mut lines = command_lines(steps);
        lines.sort();
        lines
    };
    let unordered: Vec<Step> = crate::steps::full_order(CHANGES_MODE)
        .into_iter()
        .map(|(_, step)| step)
        .collect();
    let default = check_steps(CHANGES_MODE);
    assert_ne!(
        command_lines(&default),
        command_lines(&unordered),
        "reordered"
    );
    assert_eq!(
        sorted(&default),
        sorted(&unordered),
        "the same steps, each once"
    );
    let jobs = NonZeroUsize::new(3).expect("three is not zero");
    let full: Vec<Step> = crate::steps::full_order(Mode::Full { jobs })
        .into_iter()
        .map(|(_, step)| step)
        .collect();
    assert_eq!(
        check_steps(Mode::Full { jobs }),
        full,
        "the full check keeps its order"
    );
}

#[test]
fn prepares_what_a_part_needs_before_its_first_step_in_the_default_check() {
    let roles = crate::steps::roles(CHANGES_MODE);
    let mut checked = 0_usize;
    for (at, (role, step)) in roles.iter().enumerate() {
        let crate::parts::Role::Proof(part) = role else {
            continue;
        };
        for setup in part.needs() {
            let preparing: Vec<usize> = roles
                .iter()
                .enumerate()
                .filter(|(_, (other, _))| *other == crate::parts::Role::Setup(setup))
                .map(|(index, _)| index)
                .collect();
            assert!(
                !preparing.is_empty() && preparing.iter().all(|index| *index < at),
                "{setup:?} prepared before {}",
                step.name
            );
            checked = checked.saturating_add(1);
        }
    }
    assert!(checked > 0, "some part needs a preparation");
}

/// The steps of a full check but its one test of every mutant of each workspace apart,
/// which the default check runs within its run of the changes, when they reach it.
fn without_apart_mutants(full: Vec<Step>) -> Vec<Step> {
    for workspace in crate::ApartWorkspace::ALL {
        let runs = full
            .iter()
            .filter(|step| step.action == Action::ApartMutants(workspace, Vec::new()))
            .count();
        assert_eq!(
            runs, 1,
            "the {workspace:?} workspace's mutants, once, every one"
        );
    }
    full.into_iter()
        .filter(|step| !matches!(step.action, Action::ApartMutants(..)))
        .collect()
}

#[test]
fn the_full_check_differs_only_by_its_mutation_testing() {
    let jobs = NonZeroUsize::new(3).expect("three is not zero");
    // The default check refuses the stale reviews its partial run cannot see, then
    // records the proof of its mutation testing, which the full check never reads nor
    // writes: two steps more, after the unviable gate.
    let changes = default_steps_as_full();
    let full = check_steps(Mode::Full { jobs });
    assert!(
        !full.iter().any(|step| matches!(
            step.action,
            Action::MutationProofRecorded(_) | Action::UnviableReviewsCurrent
        )),
        "the full check records nothing, and its complete run sees stale reviews"
    );
    let full = without_apart_mutants(full);
    assert_eq!(changes.len(), full.len(), "the same number of steps");
    let differences: Vec<(String, String)> = command_lines(&changes)
        .into_iter()
        .zip(command_lines(&full))
        .filter(|(default, every)| default != every)
        .collect();
    let stryker = |dir: &str, force: &str| {
        (
            format!(
                "Package(\"{dir}\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json"
            ),
            format!(
                "Package(\"{dir}\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json{force}"
            ),
        )
    };
    let mut expected = vec![
        (
            "rust mutants of the changes (3 jobs)".to_owned(),
            "Root: cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored".to_owned(),
        ),
        (
            "unviable gate (Partial)".to_owned(),
            "unviable gate (Complete)".to_owned(),
        ),
        (
            "corpus mutants (Changes { jobs: 3 })".to_owned(),
            "corpus mutants (Full { jobs: 3 })".to_owned(),
        ),
    ];
    expected.extend(
        PACKAGES
            .iter()
            .map(|package| stryker(package.dir, " --force")),
    );
    assert_eq!(differences, expected, "only the mutation testing differs");
    let names: Vec<(String, String)> = changes
        .iter()
        .zip(&full)
        .map(|(default, every)| (default.name.clone(), every.name.clone()))
        .filter(|(default, every)| default != every)
        .collect();
    let mut expected_names = vec![(
        "Rust mutation testing of the changes".to_owned(),
        "Rust mutation testing".to_owned(),
    )];
    expected_names.extend(PACKAGES.iter().map(|package| {
        (
            format!(
                "Mutation testing of {} (what changed since the last run)",
                package.dir
            ),
            format!("Mutation testing of {} (every mutant)", package.dir),
        )
    }));
    assert_eq!(
        names, expected_names,
        "the steps that differ say how much they mutate"
    );
    assert_eq!(
        MUTANTS_OUT, "mutants.out",
        "the directory cargo-mutants writes"
    );
    assert!(
        UNVIABLE_REPORT.starts_with(&format!("{MUTANTS_OUT}/")),
        "the unviable report is in it"
    );
}

/// The test timeout scales with the jobs that share the processors: five times the
/// unmutated tests' time and at least twenty seconds per job (cargo-mutants' defaults,
/// written here as literals), never cargo-mutants' own unscaled timeout.
#[test]
fn scales_the_mutant_timeout_with_the_jobs() {
    for (jobs, multiplier, floor) in [(1, "5", "20"), (2, "10", "40"), (8, "40", "160")] {
        assert_eq!(
            crate::mutant_timeout_args(NonZeroUsize::new(jobs).expect("not zero")),
            [
                "--jobs".to_owned(),
                jobs.to_string(),
                "--timeout-multiplier".to_owned(),
                multiplier.to_owned(),
                "--minimum-test-timeout".to_owned(),
                floor.to_owned(),
            ],
            "{jobs} jobs"
        );
    }
}

#[test]
fn resolves_directories() {
    let root = Path::new("/repo");
    assert_eq!(Dir::Root.under(root), Path::new("/repo"), "root");
    assert_eq!(
        Dir::Package("apps/roadmap").under(root),
        Path::new("/repo/apps/roadmap"),
        "a package"
    );
}

/// The reads the visual library adds to the default check: each crate's manifest by three
/// gates and its coverage report twice, each binary's coverage report twice, and each test
/// data reader and each audited unsafe file by nine gates.
fn visual_reads() -> usize {
    visual_crates()
        .saturating_mul(3 + 2)
        .saturating_add(visual_binaries().saturating_mul(2))
        .saturating_add(visual_crates_with_test_data().saturating_mul(9))
        .saturating_add(
            UNSAFE_FILES
                .iter()
                .filter(|file| file.contains("/visual-"))
                .count()
                .saturating_mul(9),
        )
}

/// What the packages beyond the five add to the default check's operations, as counted by
/// `runs_every_step_and_reports_success`: for each, one command per script of its checks and
/// 40 more (its Stryker run, its report directories emptied, the listing and the reads of
/// its manifest, sources, configurations and reports by the gates, its manifest read by the
/// part license and package check gates too); and 3 for the visual library in the browser
/// (its build output emptied, and its two entry points read in the bypass register).
fn added_package_operations() -> usize {
    crate::tests::packages_beyond_the_five()
        .map(|package| package.checks.len().saturating_add(40))
        .sum::<usize>()
        .saturating_add(3)
}

/// The reads of the shared constants gate in `fake`: each TypeScript source of a package, its
/// test code and the independent oracle apart, as the gate reads them.
fn shared_constants_reads(fake: &crate::tests::Fake) -> usize {
    PACKAGES
        .iter()
        .filter(|package| package.dir != "tooling/oracle")
        .map(|package| {
            fake.files
                .keys()
                .filter(|path| {
                    Path::new(path)
                        .extension()
                        .is_some_and(|extension| extension == "ts" || extension == "tsx")
                        && path
                            .strip_prefix(&format!("{}/", package.dir))
                            .is_some_and(|rel| !crate::reviews::is_test(rel))
                })
                .count()
        })
        .sum()
}

/// The visual crates whose tests read declared test data: the fake gives each a test data
/// reader, which nine gates read.
fn visual_crates_with_test_data() -> usize {
    crate::RUST_CRATES
        .iter()
        .filter(|krate| krate.name.starts_with("visual-") && !krate.test_data.is_empty())
        .count()
}

/// What the library lints gate, a gate of every Rust source read apart from the unsafe
/// gate, reads beyond the counts derived per gate in `runs_every_step_and_reports_success`:
/// each audited unsafe file of the audio library and each test data reader of a crate that
/// is not visual, the one counted there apart.
fn library_lints_reads() -> usize {
    let unsafe_files = UNSAFE_FILES
        .iter()
        .filter(|file| !file.contains("/visual-"))
        .count();
    let readers = crate::RUST_CRATES
        .iter()
        .filter(|krate| !krate.name.starts_with("visual-") && !krate.test_data.is_empty())
        .count();
    unsafe_files.saturating_add(readers).saturating_sub(1)
}

/// The files the conflict marker gate reads in a run of [`passing`]: the attributes file,
/// then every tracked text file, which is every file of the fake git would track
/// ([`crate::tests::listed_in_fake`]) but the new Rust files and those declared binary.
fn conflict_gate_reads() -> usize {
    let fake = passing();
    let binary = crate::binary_suffixes(
        fake.files
            .get(crate::GIT_ATTRIBUTES)
            .expect("the attributes file"),
    )
    .expect("binary suffixes");
    let new = fake
        .files
        .get(&format!("capture {}", crate::tests::NEW_RUST_FILES.0))
        .cloned()
        .unwrap_or_default();
    let listed = fake
        .files
        .keys()
        .filter(|path| crate::tests::listed_in_fake(path))
        .filter(|path| !new.split('\0').any(|file| file == path.as_str()))
        .filter(|path| !binary.iter().any(|suffix| path.ends_with(suffix.as_str())))
        .count();
    listed.checked_add(1).expect("a small count")
}

/// The operations of the retired patterns gate in a run of [`passing`]: its listing of the
/// tracked files, the reads the conflict marker gate makes of the attributes file and of
/// every tracked text file ([`conflict_gate_reads`]), the read of its list; and the read of
/// that list, a `.txt` file of the fake, by the citation gate, counted here.
fn retired_gate_operations() -> usize {
    conflict_gate_reads().checked_add(3).expect("a small count")
}

/// The operations of the commit hashes gate in a run of [`passing`], in the history step: its
/// listing of the tracked files, and the reads the conflict marker gate makes of the
/// attributes file and of every tracked text file ([`conflict_gate_reads`]).
fn commit_hashes_operations() -> usize {
    conflict_gate_reads().checked_add(1).expect("a small count")
}

/// The operations of the list counts gate in a run of [`passing`]: its listing of the files
/// a sentence can be written in ([`crate::citation_sources`]), and the read of every file
/// it gives, as the fake lists them (the new Rust files apart); and the source kinds gate's
/// listing of the tracked files and read of the attributes file.
fn list_counts_and_kinds_operations() -> usize {
    let fake = passing();
    let new = fake
        .files
        .get(&format!("capture {}", crate::tests::NEW_RUST_FILES.0))
        .cloned()
        .unwrap_or_default();
    let read = fake
        .files
        .keys()
        .filter(|path| crate::tests::listed_in_fake(path))
        .filter(|path| !new.split('\0').any(|file| file == path.as_str()))
        .filter(|path| {
            crate::citation_sources()
                .into_iter()
                .any(|pattern| crate::workspace::pathspec_matches(pattern, path))
        })
        .count();
    read.checked_add(3).expect("a small count")
}

/// The operations of the retired patterns, runnable hints, list counts, source kinds,
/// hermetic git, delegating constructor, split boxes and commit hashes gates in a run of
/// [`passing`]: the hermetic git, delegating constructor and split boxes gates list and read
/// the code files as the hints gate does, the READMEs apart.
fn text_gate_operations() -> usize {
    let code_files = hint_gate_operations()
        .checked_sub(readme_reads().saturating_add(1))
        .expect("more reads than READMEs");
    [
        retired_gate_operations(),
        commit_hashes_operations(),
        hint_gate_operations(),
        code_files,
        code_files,
        code_files,
        // The register names gate: the tracked files and the code files listed, the code
        // files read as the hermetic git gate reads them, and the two registers.
        hint_gate_operations()
            .checked_sub(readme_reads())
            .expect("more reads than READMEs")
            .saturating_add(2),
        list_counts_and_kinds_operations(),
    ]
    .into_iter()
    .sum()
}

/// The READMEs of the fake, which the runnable hints gate lists and reads.
fn readme_reads() -> usize {
    let fake = passing();
    fake.files
        .keys()
        .filter(|path| crate::tests::listed_in_fake(path) && path.ends_with("README.md"))
        .count()
}

/// The operations of the runnable hints gate in a run of [`passing`]: its listings of the
/// code files and of the READMEs, and the read of every file they give: every code file of
/// the fake ([`crate::code_sources`]) but the new Rust files, as the fake lists them, and
/// every README of the fake.
fn hint_gate_operations() -> usize {
    let fake = passing();
    let new = fake
        .files
        .get(&format!("capture {}", crate::tests::NEW_RUST_FILES.0))
        .cloned()
        .unwrap_or_default();
    let listed = fake
        .files
        .keys()
        .filter(|path| crate::tests::listed_in_fake(path))
        .filter(|path| !new.split('\0').any(|file| file == path.as_str()))
        .filter(|path| {
            crate::code_sources()
                .iter()
                .filter_map(|pattern| pattern.split_once('*'))
                .any(|(prefix, suffix)| path.starts_with(prefix) && path.ends_with(suffix))
                || path.ends_with("README.md")
        })
        .count();
    listed.checked_add(2).expect("a small count")
}

/// What a default run reads for the order of the tests in mutant runs: each workspace's
/// nextest configuration, read by the Cargo configuration gate (after its listing, the
/// thirtieth) and by the citation gate, and the baseline log of the root's mutation run.
fn nextest_reads() -> usize {
    crate::CargoWorkspace::ALL
        .len()
        .checked_mul(2)
        .and_then(|reads| reads.checked_add(1))
        .expect("a small count")
}

/// What the GPU workspace and its crate add to a default run: its formatting, lints,
/// documentation, tests, supply chain and time benchmark (six commands), its metadata
/// beside the root's for each of the six gates reading the crates, its manifest, its policy
/// and the root's manifest read by the gates that check them (17, counted on a run,
/// 2026-11-16); its two builds the loaded-files gate reads, the code's and the tests' (3,
/// counted on a run, 2026-11-19); and its shader test, read by the loaded-files gate for
/// the shaders it validates and by the nine gates of every Rust source (1 + 9); and its
/// report of unviable mutants, which the fake holds, read by the unviable gate beside the
/// root's and by the citation gate as every tracked text file (2, counted on a run,
/// 2026-11-29). Roadmap #24 step 107 derives each count from the registries.
const fn gpu_operations() -> usize {
    17 + 3 + 1 + 9 + 2
}

/// What the Windows lints add to a default run, for each workspace apart: its lints for
/// Windows, and its Windows build the loaded-files gate runs and reads (3 each, counted on a
/// run, 2026-11-26; roadmap #24 step 107 derives each count from the registries).
fn windows_operations() -> usize {
    crate::ApartWorkspace::ALL
        .len()
        .checked_mul(3)
        .expect("a small count")
}

/// The operations of a default run that the WGSL tools workspace adds, beyond what the
/// counts above derive from every crate and every workspace.
///
/// Its formatting, lints, documentation, tests, doc tests, supply chain, coverage (a clean
/// and two measurements) and the loaded-files build; its metadata, resolved metadata and
/// mutants listed; its virtual manifest, README, policy, nextest configuration, mutation
/// report, lock file (and the GPU renderer's, for the shared versions gate) read by the
/// gates that check them; the WGSL gate (the shaders listed, the valid one and the invalid
/// fixture validated, each read by the gates over tracked files); its copies of the vectors
/// of escaped messages and of the test matrix and their originals, with the index of the
/// specifications, read by the copies gate and the gates over tracked files; the test of the
/// fake reading the copy, its declared test data, read by the gates over sources and test
/// data (but the library lints gate's read, which [`library_lints_reads`] counts with every
/// test data reader's); the tools' configuration files listed. Counted on a run, 2026-11-25,
/// each operation of the run's list checked to be one of these, then 5 more with the copy
/// of the test matrix, 2026-11-26, then 2 more with a second invalid fixture (its
/// validation, and its read by the gates over tracked files), 2026-11-28, then 2 more with
/// its report of unviable mutants, which the fake holds as it holds the GPU workspace's,
/// read by the unviable gate beside the root's and by the citation gate as every tracked
/// text file, 2026-12-07 (roadmap #24 step 107 derives each count from the registries).
const WGSL_OPERATIONS: usize = 72;

/// The operations of a default run that the WGSL fuzzing workspace adds, beyond what the
/// counts above derive from every crate and every workspace.
///
/// Its formatting, lints and supply chain; its metadata, read by every gate over the
/// metadata of every workspace, and its resolved metadata, by the build-time code gate; its
/// manifest, read by the manifest and membership gates; its policy, read by the supply-chain
/// gate; its lock file, with the root's, read by the fuzzing versions gate, which shares the
/// shared versions gate's read of the WGSL tools' lock; and the root's lock file the fake
/// then holds, read by the gates over tracked files. Counted on a run, 2026-11-26, each
/// operation naming the workspace or a lock file listed and checked to be one of these
/// (roadmap #24 step 107 derives each count from the registries).
const FUZZ_OPERATIONS: usize = 19;

/// What the fuzzing steps of a passing check do: the two directories of each target
/// emptied, then, for each target, the tracked shaders listed, its seeds, and its run.
const FUZZING_OPERATIONS: usize = 4 * crate::FUZZ_TARGETS.len();

/// What the WGSL tools workspace and the fuzzing workspace add to a default run, its
/// fuzzing included.
const APART_OPERATIONS: usize = WGSL_OPERATIONS + FUZZ_OPERATIONS + FUZZING_OPERATIONS;

/// What the page adds to a default run: the coordinating layer's crate and the page
/// module, each its coverage measured (a clean and a measurement) and its manifest and
/// report read, as every crate's (7 each); the page module's audited unsafe file read by
/// eight gates; and the page module's package, beyond what each added package adds, its
/// build output emptied and its sources read by the gates on TypeScript sources (5;
/// counted on a run, 2026-11-17; roadmap #24 step 107 derives each count from the
/// registries).
const fn page_operations() -> usize {
    7 + 7 + 8 + 5
}

/// The reads [`counted_reads`] holds of files git ignores, from when the fake listed every
/// file it holds as tracked: the citation gate's read of each coverage report a passing run
/// holds under `target/` (a `.json` file), and of the spent record the run writes there.
fn ignored_reads() -> usize {
    passing()
        .files
        .keys()
        .filter(|path| {
            path.starts_with("target/")
                && Path::new(path.as_str())
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        })
        .count()
        .checked_add(1)
        .expect("a small count")
}

/// The files a passing check reads, as first counted step by step, before the reads the
/// later counts name one by one; without the reads of files git ignores
/// ([`ignored_reads`]), which those first counts held.
fn counted_reads() -> usize {
    (9_usize + 2
        + 13
        + 7
        + 15
        + 3
        + 7
        + 21
        + 3
        + 1
        + 7
        + 3
        + 13
        + 10
        + 21
        + 8
        + 2
        + 13
        + 40
        + 20
        + 3
        + 3 * 9
        + 3 * 12
        + 1
        + 1
        + 6
        + 3
        + 93
        + 5
        // The corpus's exemptions, read by the names gate as the unviable reviews are.
        + 1
        // The pnpm lock file, read by the release-age exclusions gate and, as YAML, by the
        // citation gate.
        + 2)
    .checked_sub(ignored_reads())
    .expect("fewer reads ignored than counted")
}

/// The reads of the gates holding facts to their one source: the pnpm workspace
/// configuration, which the license step reads for the register of `pnpm audit`'s exceptions
/// it holds against what the apps ship; the root manifest, which the preflight reads for
/// pnpm's release; the files of the tied versions gate's three pins; and every part's
/// manifest, which the descriptions gate reads.
fn tied_reads() -> usize {
    [5, PACKAGES.len(), crate::RUST_CRATES.len()].iter().sum()
}

/// Asserts that a passing run of the default check numbered its progress over every step.
fn numbers_its_progress(text: &str) {
    let checks = expected_checks(false);
    assert!(
        text.starts_with(&format!("▶ [1/{checks}] Tools and platform\n")),
        "numbered progress: {text}"
    );
    assert!(
        text.contains(&format!(
            "▶ [{}/{checks}] Roadmap checks: test:e2e\n  done in 1.5 s\n",
            // The last package: then its Stryker run and its two gates, the Rust mutation
            // testing's five steps, the visual corpus's two and the tree checked unchanged.
            checks.saturating_sub(11)
        )),
        "the roadmap's step announced: {text}"
    );
    assert!(
        text.ends_with(&format!(
            "  done in 1.5 s\n✔ all {checks} checks passed in {}\n",
            elapsed(checks)
        )),
        "summary: {text}"
    );
}

/// The reads of the sources the fake gives a split package beyond one
/// ([`crate::tests::extra_fake_sources`]): twelve each, by each package's reports gate, which
/// reads every source for its disable comments, and by the gates of every TypeScript file
/// (counted on a run, 2026-11-30).
fn split_source_reads() -> usize {
    crate::tests::extra_fake_sources().saturating_mul(12)
}

/// What the gates read of each other root of the audio library, which the fake holds for
/// the lints its roots deny: each is read by the nine gates of every Rust source but the
/// math layer's.
fn audio_roots_reads() -> usize {
    crate::RUST_CRATES
        .iter()
        .filter(|krate| krate.roles.contains(&crate::CrateRole::Library))
        .filter(|krate| {
            !crate::MATH_LAYER_NAMED.contains(&format!("{}/src/lib.rs", krate.dir).as_str())
        })
        .count()
        .checked_mul(9)
        .expect("a small count")
}

/// The operations of the vendored gate: it reads the root manifest; for each copy, it reads
/// its lock, walks it and hashes each pinned file; and for each release the copies hold,
/// once, it empties its unpacked tree, writes its package's manifest, library and
/// cargo-deny configuration, captures cargo's metadata, hashes the published crate, runs tar
/// and cargo-deny, and walks the unpacked tree.
fn vendored_operations() -> usize {
    let copies = crate::vendored::VENDORED_CRATES;
    let releases: alloc::collections::BTreeSet<_> = copies
        .iter()
        .map(|copy| (copy.name, copy.version))
        .collect();
    let per_release = 1 + 3 + 1 + 1 + 2 + 1;
    copies
        .iter()
        .try_fold(1_usize, |count, copy| {
            count.checked_add(2)?.checked_add(copy.pinned.len())
        })
        .and_then(|count| count.checked_add(releases.len().checked_mul(per_release)?))
        .expect("a small count")
}

#[test]
fn runs_every_step_and_reports_success() {
    let mut fake = passing();
    let sources = shared_constants_reads(&fake).saturating_add(split_source_reads());
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut out),
        Ok(()),
        "all green"
    );
    let ran = fake.ran.len();
    // The fifty-sixth to fifty-eighth captures are the breaking, citation and released sections
    // rules' listings of the history, the fifty-ninth the GPU workspace's list of mutants, beside
    // the root's, the sixtieth the proof record's version of the mutants' test runner, the last two
    // the trees of the CPU reference in each workspace, then each workspace's resolved metadata for
    // the build-time code gate. The refusal of a mutant left in place captures its search. The
    // validated shaders gate lists the sources of the crates holding a shader, the README gate the
    // specifications, and so does the gate of the names reviews and specifications cite, which also
    // lists the TypeScript files, whose tests the index of the specifications names; the linked conformance gate lists the
    // packages' crates and TypeScript files, and the shared constants gate the TypeScript files,
    // and so does the module table gate. The visual corpus's mutation step empties its report, then
    // captures the sources of the rendering code's crates, the merge base, the files changed since
    // and the untracked files (those no ignore names, then the code and the test data and
    // settings, each in the batches of `listing_batches`), which reach none of its inputs. The
    // mutation step and the proof record each capture the index for the bytes git shows, and
    // the proof record the untracked code, then its test data and settings, in the same
    // batches. Each of the three readings of the tree's state (before the checks, after them,
    // and the proof record's) captures the tracked files with their tags. The corpus sources
    // gate, among the static gates, captures those sources once more.
    // The zero tests step captures the IR build of each package that builds a module.
    // The conformance export empties the visual corpus's export directory too. The math layer
    // step captures the root's resolved metadata, for the walk of its graph.
    // Each reading of the integration base (the history gate, the released sections and the
    // conformance's spent record) lists its branches and asks whether the integration branch
    // holds main, two captures each (counted on a run, 2026-12-27).
    let (tools, emptied, listed, captured, written) = (crate::TOOLS.len(), 17, 37, 88 + 6, 4);
    let vendored = vendored_operations();
    // Three of the commands are the doc tests' with their error codes checked: the
    // fixture's, then each workspace's; one per package another uses is its build, prepared
    // for them; one is the visual corpus's export; one is the loaded-files gate's optimized
    // build.
    // One more command than the 84: the unoptimized build of visual-cli for the oracle's
    // differential test.
    // And one more: the unit tests of the vendored crates' patches; and one more: the
    // playground's allocation tests.
    let commands =
        84 + 1 + 1 + 1 + 2 * (visual_crates() + visual_binaries()) + crate::needed_builds().len();
    let read = counted_reads()
        + tied_reads()
        // It reads the two license statements, README.md and CLAUDE.md, and CLAUDE.md, a
        // tracked Markdown file of the fake, is read by two gates of every text file too;
        // so are the corpus step's review file and report, held by the fake, whose reads its
        // files do not count already (counted on a run, 2026-11-20).
        + 2
        + 4
        // fpenv, beside the libraries, reads no test data and audio-host does, as does
        // audio-wasm: one test data reader more than these counts were written for, which
        // nine gates read (roadmap #24 step 107 derives each count from the registries).
        + 9
        + library_lints_reads()
        + conflict_gate_reads()
        + text_gate_operations()
        // The decimals gate's listing of the JSON files and its read of each.
        + crate::tests::decimals_gate_operations()
        // The register of float equality, read by the test code step, and by one gate reading
        // every tracked text file that the count of the fake's files above does not follow
        // (counted on a run, 2026-12-09).
        + 2
        + visual_reads()
        + added_package_operations()
        // Each package's TypeScript sources, read by the shared constants gate, and those a
        // split package holds beyond one, read by the gates of every source.
        + sources
        // The dependency information of the loaded-files gate's optimized build.
        + 1
        // The zero tests step: the module each package's IR build prints, then its register,
        // which one gate reading every tracked text file reads too, the count of the fake's
        // files above following the others (counted on a run, 2026-11-30), and the names gate
        // of the registers' reasons.
        + 3
        + 1
        + 1
        + 1
        // Each file the math layer gate names, held by the fake as the gate requires it,
        // read by ten gates of Rust sources besides the conflict marker gate's read above.
        + 10 * crate::MATH_LAYER_NAMED.len()
        + audio_roots_reads()
        + nextest_reads()
        + gpu_operations()
        + windows_operations()
        // Each root of the visual library in the root workspace, which the fake holds for
        // the lints its roots deny, read by the nine gates of every Rust source (the GPU
        // renderer's root the fake holds already, among its workspace's sources).
        + 9 * crate::RUST_CRATES
            .iter()
            .filter(|krate| {
                krate.roles.contains(&crate::CrateRole::VisualLibrary)
                    && krate.workspace == crate::CargoWorkspace::Root
            })
            .count()
        // The test of visual-core that the corpus's exemption names, the killer of its own
        // crate the names gate of the reviews requires, read by the nine gates of every Rust
        // source.
        + 9
        // The root of each `no_std` crate not built for every portability target, which the
        // fake holds for the portability gate, read by the nine gates of every Rust source.
        + 9 * crate::NO_STD_NOT_PORTABLE.len()
        // Each source of the library the fake holds for the split boxes gate alone, which
        // the gates reading the Rust sources and the tracked files read ten times (counted
        // on a run, 2026-12-24).
        + 10 * crate::tests::dispatch_sources_added()
        // The fake's `.gitattributes`, read by the citation gate, as every kind of file a
        // sentence can be written in (`citation_sources`).
        + 1
        // The build-time code register, read by its gate and by two gates reading every
        // tracked text file, one of which the count of the fake's files above already
        // follows (counted on a run, 2026-11-19).
        + 2
        // The Windows workflow, read by the workflow step, and by one gate reading every
        // tracked text file that the count of the fake's files above does not follow
        // (counted on a run, 2026-12-23: six reads, as of the check's workflow).
        + 2
        // The rest's figures gate's reads of the two texts and of the rest's record, and those
        // three files of the fake, read by gates of every tracked text file that the count of
        // the fake's files above does not follow (counted on a run, 2026-12-25).
        + 11
        + page_operations()
        // The crate of each TypeScript package that has one, read by the linked conformance
        // gate (the fake holds no test of theirs).
        + PACKAGES
            .iter()
            .filter(|package| crate::RUST_CRATES.iter().any(|krate| krate.dir == package.dir))
            .count()
        // The root of each crate holding a validated shader, the one source of it the fake
        // holds, read by the validated shaders gate for the shader's constant.
        + crate::RUST_CRATES
            .iter()
            .filter(|krate| {
                crate::loaded_files::VALIDATED_SHADERS
                    .iter()
                    .any(|shader| krate.holds(shader).is_some())
            })
            .count();
    assert_eq!(
        ran,
        tools
            + commands
            + emptied
            + listed
            + captured
            + written
            + read
            + vendored
            + APART_OPERATIONS,
        "every operation of a default run, by kind: the tools the preflight asks, the \
         commands run, the directories emptied, what git lists, what is captured, the files \
         written and the files read, each count derived above from the registries it \
         follows (the crates, the packages, the unsafe files, the steps), so that no number \
         written here can go stale"
    );
    for path in [CARGO_TOML.to_owned(), CHANGELOG.to_owned()]
        .into_iter()
        .chain(package_jsons())
    {
        assert!(fake.ran.contains(&format!("read {path}")), "{path} read");
    }
    assert!(
        fake.ran.contains(&format!("read {UNVIABLE_REVIEWED}")),
        "reviews read"
    );
    assert!(
        fake.ran
            .contains(&"read target/coverage/xtask-main.json".to_owned()),
        "coverage reports read"
    );
    numbers_its_progress(&String::from_utf8(out).expect("utf-8 output"));
}

#[test]
fn stops_at_the_first_failing_command() {
    let mut fake = passing();
    fake.fail = Some("cargo test --workspace --locked -- --include-ignored".to_owned());
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut out),
        failed(
            "Rust tests: `cargo test --workspace --locked -- --include-ignored` exited with code 3"
        ),
        "failure is named"
    );
    assert_eq!(
        fake.ran.last().map(String::as_str),
        Some("cargo test --workspace --locked -- --include-ignored"),
        "nothing runs after the failure"
    );
    assert!(
        !fake.ran.iter().any(|line| line.starts_with("cargo mutants")
            || line.starts_with("cargo +nightly-2026-11-01 llvm-cov")),
        "the longer steps never start"
    );
}

#[test]
fn reports_commands_that_cannot_start() {
    let mut fake = passing();
    fake.broken = Some("cargo fmt --all --check".to_owned());
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed("Rust formatting: cannot run `cargo fmt --all --check`: not found"),
        "start failure is named"
    );
}

#[test]
fn shows_command_lines() {
    let cmd = Cmd {
        program: "cargo",
        args: vec!["fmt".to_owned(), "--check".to_owned()],
        dir: Dir::Root,
        env: Vec::new(),
        sizing: crate::Sizing::Plain,
    };
    assert_eq!(cmd.line(), "cargo fmt --check", "program and arguments");
    let bare = Cmd {
        program: "pnpm",
        args: vec![],
        dir: Dir::Root,
        env: Vec::new(),
        sizing: crate::Sizing::Plain,
    };
    assert_eq!(bare.line(), "pnpm", "no trailing space");
}

#[test]
fn reports_a_directory_that_cannot_be_emptied() {
    let mut fake = passing();
    fake.broken = Some("fresh target/conformance".to_owned());
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed("Fresh conformance export directories: cannot empty target/conformance: busy"),
        "named and explained"
    );
}

#[test]
fn fails_when_unviable_files_are_missing_or_unreviewed() {
    let mut no_report = passing();
    let removed_report = no_report.files.remove(UNVIABLE_REPORT);
    assert!(removed_report.is_some(), "report removed");
    let full = Mode::Full {
        jobs: NonZeroUsize::MIN,
    };
    assert_eq!(
        run_steps(&check_steps(full), &mut no_report, &mut Vec::new()),
        // Refused by the unviable gate, which reads it after a complete run.
        failed(format!(
            "Rust unviable mutants reviewed: cannot read {UNVIABLE_REPORT}: missing"
        )),
        "a full run always writes its report"
    );
    let mut no_reviews = passing();
    let removed_reviews = no_reviews.files.remove(UNVIABLE_REVIEWED);
    assert!(removed_reviews.is_some(), "reviews removed");
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut no_reviews, &mut Vec::new()),
        failed(format!(
            "Every function a review or a specification names exists, each review naming its test; each reader of a file only a tool writes is named in the index: cannot read \
             {UNVIABLE_REVIEWED}: missing"
        )),
        "missing reviews"
    );
    let mut unreviewed = passing();
    let _previous = unreviewed
        .files
        .insert(UNVIABLE_REVIEWED.to_owned(), String::new());
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut unreviewed, &mut Vec::new())
            .map_err(|failure| failure.summary),
        Err("Rust unviable mutants reviewed: unviable mutants must be reviewed in mutants-unviable.txt: not reviewed: crates/visual-core/src/image.rs: replace f -> T with Default::default()".to_owned()),
        "unreviewed mutant"
    );
}

#[test]
fn fails_when_equivalent_files_cannot_be_read() {
    let mut no_list = passing();
    no_list.broken = Some(format!("list {}", crate::stryker_sources().join(" ")));
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut no_list, &mut Vec::new()),
        failed(format!(
            "TypeScript equivalent mutants reviewed: cannot list the TypeScript files: `git \
             ls-files -- {}` exited with code 128: fatal: not a git repository",
            crate::stryker_sources().join(" ")
        )),
        "no listing"
    );
    let mut no_reviews = passing();
    let removed = no_reviews.files.remove(EQUIVALENT_REVIEWED);
    assert!(removed.is_some(), "reviews removed");
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut no_reviews, &mut Vec::new()),
        failed(format!(
            "TypeScript equivalent mutants reviewed: cannot read {EQUIVALENT_REVIEWED}: missing"
        )),
        "missing reviews"
    );
}

#[test]
fn reads_a_disable_comment_in_every_kind_stryker_mutates() {
    // Findings H7-3, H12-1 and H17-2 of the fifth deep review of visual block 2 (#34): the
    // equivalent gate read `.ts` and `.tsx` files only, so a disable comment in a `.mts` or
    // a `.cjs` source, which Stryker mutates, needed no review.
    let step = [Step {
        name: "Equivalent".to_owned(),
        action: Action::EquivalentGate,
    }];
    for path in ["tooling/config/x.mts", "tooling/config/x.cjs"] {
        let mut fake = passing();
        let added = fake
            .files
            .insert(path.to_owned(), crate::tests::DISABLED_SOURCE.1.to_owned());
        assert!(added.is_none(), "fresh fake");
        assert_eq!(
            run_steps(&step, &mut fake, &mut Vec::new()),
            failed(format!(
                "Equivalent: disabled mutants must be reviewed in mutants-equivalent.txt: not \
                 reviewed: {path}: EqualityOperator at while (a < 2) {{}}"
            ))
        );
    }
}

#[test]
fn release_gate_runs_on_the_real_files() {
    let mut fake = passing();
    let replaced = fake.files.insert(CHANGELOG.to_owned(), "nope".to_owned());
    assert!(replaced.is_some(), "changelog replaced");
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new())
            .map_err(|failure| failure.summary),
        Err("One version everywhere, changelog well formed, released sections as the integration branch holds them: the versions and the changelog: 2 problems, listed above".to_owned()),
        "release gate failure is named"
    );
    for path in [CARGO_TOML.to_owned(), CHANGELOG.to_owned()]
        .into_iter()
        .chain(package_jsons())
    {
        let mut without = passing();
        let removed = without.files.remove(&path);
        assert!(removed.is_some(), "{path} removed");
        // The release step alone: the membership gate before it also notices a removal.
        let release: Vec<Step> = check_steps(CHANGES_MODE)
            .into_iter()
            .filter(|step| step.action == Action::VersionGate)
            .collect();
        assert_eq!(
            run_steps(&release, &mut without, &mut Vec::new()),
            failed(format!(
                "One version everywhere, changelog well formed, released sections as the integration branch holds them: \
                 cannot read {path}: missing"
            )),
            "missing {path}"
        );
    }
}

#[test]
fn fails_on_a_missing_or_failing_typescript_report() {
    let mut no_summary = passing();
    let removed = no_summary
        .files
        .remove("apps/playground/coverage/coverage-summary.json");
    assert!(removed.is_some(), "summary removed");
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut no_summary, &mut Vec::new()),
        failed(
            "TypeScript coverage and mutation reports of apps/playground: cannot read apps/playground/coverage/coverage-summary.json: missing"
        ),
        "missing summary"
    );
    let mut survivor = passing();
    let replaced = survivor.files.insert(
        "apps/roadmap/reports/mutation/mutation.json".to_owned(),
        one_mutant("Survived", "M", 4),
    );
    assert!(replaced.is_some(), "report replaced");
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut survivor, &mut Vec::new()),
        failed(
            "TypeScript coverage and mutation reports of apps/roadmap: apps/roadmap: mutants not killed: \
             apps/roadmap/x.ts:4 M Survived"
        ),
        "survivor"
    );
    let mut busy = passing();
    busy.broken = Some("fresh apps/playground/coverage".to_owned());
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut busy, &mut Vec::new()),
        failed("Fresh TypeScript report directories: cannot empty apps/playground/coverage: busy"),
        "a report directory that cannot be emptied"
    );
}

#[test]
fn reports_manifests_it_cannot_list() {
    let mut broken = passing();
    broken.broken = Some("list *Cargo.toml".to_owned());
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut broken, &mut Vec::new()),
        failed(
            "Packages and crates known to the checks, each module's crate of both kinds: cannot list the *Cargo.toml files: `git ls-files -- *Cargo.toml` exited with code 128: fatal: not a git repository"
        ),
        "named"
    );
    let mut unlisted = passing();
    unlisted.broken = Some("list *package.json".to_owned());
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut unlisted, &mut Vec::new())
            .map_err(|failure| failure.summary),
        Err("Packages and crates known to the checks, each module's crate of both kinds: cannot list the *package.json files: `git ls-files -- *package.json` exited with code 128: fatal: not a git repository".to_owned()),
        "named"
    );
}

#[test]
fn reports_license_lists_it_cannot_get() {
    let mut fake = passing();
    let removed = fake.files.remove(&format!("capture {}", LICENSE_LINES[0]));
    assert!(removed.is_some(), "report removed");
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed(format!(
            "JavaScript licenses: cannot list licenses: `{}` exited with code 1: failed",
            LICENSE_LINES[0]
        )),
        "named"
    );
}

#[test]
fn stops_at_a_missing_tool() {
    let mut fake = passing();
    fake.broken = Some("cargo mutants --version".to_owned());
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed(
            "Tools and platform: the checks cannot run here: cannot run `cargo mutants --version`: not found; to install: cargo install --locked cargo-mutants@27.1.0"
        ),
        "named, with how to install it"
    );
}

#[test]
fn names_every_check_alike() {
    for step in check_steps(CHANGES_MODE) {
        assert!(
            step.name
                .starts_with(|first: char| first.is_ascii_uppercase()),
            "{} starts with a capital letter",
            step.name
        );
        assert!(
            !step.name.ends_with('.'),
            "{} has no final period",
            step.name
        );
    }
}

/// Whether the verdict of a gate doing `action` carries its problems alone, the step's name
/// being their one source (`crate::steps::step_verdict`): every action is classed here, with no
/// wildcard, so that a new one does not compile before it is. `false` for a step that is
/// no gate, or for a gate whose verdict opens with a context of its own: the file or the
/// register it reads, or what it found, never a copy of its step's name.
const fn carries_its_problems_alone(action: &Action) -> bool {
    match action {
        Action::TestCodeGate
        | Action::TestDataGate
        | Action::UntestedTargetsGate
        | Action::UnviableNamesGate
        | Action::PinGate
        | Action::LibraryGate
        | Action::PartLicenseGate
        | Action::CitationGate
        | Action::ListCountsGate
        | Action::ConflictMarkerGate
        | Action::SourceKindsGate
        | Action::RetiredPatternsGate
        | Action::RunnableHintsGate
        | Action::HermeticGitGate
        | Action::DelegatingNewGate
        | Action::SplitBoxesGate
        | Action::RegisterNamesGate
        | Action::LoadedFilesGate => true,
        Action::BypassGate
        | Action::CargoConfigGate
        | Action::DependencyGate
        | Action::EquivalentGate
        | Action::FloatMethodGate
        | Action::HistoryGate
        | Action::LicenseGate
        | Action::MathLayerGate
        | Action::MembershipGate
        | Action::PartsGate
        | Action::ReadmeGate
        | Action::StrykerConfigGate
        | Action::PackageCheckGate
        | Action::SupplyChainGate
        | Action::CpuReferenceGate
        | Action::BuildTimeGate
        | Action::WgslGate
        | Action::WgslCopiesGate
        | Action::TypeScriptMutationGate { .. }
        | Action::TypeScriptReportsGate(_)
        | Action::TypeScriptCoverageGate(_)
        | Action::TypeScriptScopeGate(_)
        | Action::SplitReportsGate(..)
        | Action::SplitScopeGate(..)
        | Action::UnsafeGate
        | Action::LibraryLintsGate
        | Action::UnviableGate(_)
        | Action::UnviableReviewsCurrent
        | Action::UnviableOfChangedLines
        | Action::ShardsUnviableGate(..)
        | Action::VersionGate
        | Action::VocabularyGate
        | Action::WorkflowGate
        | Action::Run(_)
        | Action::ToolGate(_)
        | Action::RustMutants(_)
        | Action::Coverage(_)
        | Action::CoverageLocality
        | Action::ApartMutants(..)
        | Action::CorpusMutants(_)
        | Action::RustMutantsOfChanges { .. }
        | Action::RustMutantsOfChangedLines { .. }
        | Action::Bless(_)
        | Action::Conformance
        | Action::WgslFuzz(_)
        | Action::MutationProofRecorded(_)
        | Action::FreshDirs(_)
        | Action::FusedBuild
        | Action::OptimizedBuild
        | Action::ZeroTests
        | Action::DocTests
        | Action::DocCodesChecked
        | Action::TreeRecorded
        | Action::TreeUnchanged
        | Action::MutantLeftGate
        | Action::VendoredGate
        | Action::CorpusSourcesGate
        | Action::Preflight(..) => false,
    }
}

/// How many times `text` names `step`, or one of its clauses (`; `), its first letter in
/// either case.
fn times_named(step: &str, text: &str) -> usize {
    let lowered = text.to_lowercase();
    step.split("; ")
        .map(|clause| lowered.matches(&clause.to_lowercase()).count())
        .sum()
}

/// The summary of a refusal of the list counts gate: a sentence counting a typed list.
fn list_counts_refusals() -> Vec<String> {
    let counted = [(
        "a.rs".to_owned(),
        "const PAIR: [&str; 2] = [\"a\", \"b\"];\n/// PAIR holds 2 names.\n".to_owned(),
    )];
    vec![
        crate::list_counts_gate(&counted)
            .expect_err("a count")
            .summary,
    ]
}

/// The summary of a refusal of the hermetic git gate: a process no row lists.
fn hermetic_git_refusals() -> Vec<String> {
    let bare = [(
        "a_tests.rs".to_owned(),
        "fn f() { Command::new(\"git\"); }".to_owned(),
    )];
    vec![
        crate::hermetic_git_gate(&bare)
            .expect_err("an unlisted start")
            .summary,
    ]
}

/// The summary of a refusal of the loaded files gate: a build that loads a file outside its
/// crate's sources.
fn loaded_files_refusals() -> Vec<String> {
    vec![
        crate::loaded_files_gate(
            &[crate::Loaded {
                krate: crate::RUST_CRATES[0],
                target: "audio_core".to_owned(),
                configuration: None,
                of_tests: false,
                files: vec!["spec/x.json".to_owned()],
                variables: Vec::new(),
            }],
            &[],
        )
        .expect_err("refused")
        .summary,
    ]
}

/// The summary of a refusal of the delegating constructor gate: a `new` building its value.
fn delegating_new_refusals() -> Vec<String> {
    let built = [(
        "crates/a/src/lib.rs".to_owned(),
        "impl A {\n    fn new(a: u8) -> Self {\n        Self(a)\n    }\n}\n".to_owned(),
    )];
    vec![
        crate::constructors::delegating_new_gate(&built)
            .expect_err("a new holding more")
            .summary,
    ]
}

/// The summary of a refusal of the split boxes gate: a box type implementing `Object` on
/// itself, the reviewed dispatch impls absent too, each of their rows refused as stale.
fn split_boxes_refusals() -> Vec<String> {
    let built = [(
        "crates/audio-boxes/src/osc.rs".to_owned(),
        "impl Object<f32, 4> for Osc {}\n".to_owned(),
    )];
    vec![
        crate::split_boxes::split_boxes_gate(&built)
            .expect_err("a box on the box traits")
            .summary,
    ]
}

/// The summary of a refusal of the register names gate: a reason citing a file gone.
fn register_names_refusals() -> Vec<String> {
    let register = [(
        "r.txt",
        "a.ts: x -- see gone/b.ts\n",
        crate::EntryForm::Path,
    )];
    vec![
        crate::register_names_gate(
            &register,
            &alloc::collections::BTreeSet::new(),
            &alloc::collections::BTreeSet::new(),
        )
        .expect_err("a file gone")
        .summary,
    ]
}

/// The summary of a refusal of the source kinds gate.
fn source_kinds_refusals() -> Vec<String> {
    vec![
        crate::source_kinds_gate(&["Makefile".to_owned()])
            .expect_err("no kind")
            .summary,
    ]
}

/// The retired patterns gate refusing each kind of problem it reports: a pattern held, a
/// line not of the list's form, a path that holds no source.
fn retired_refusals() -> Vec<String> {
    let held = [("a.rs".to_owned(), "weak\n".to_owned())];
    [
        crate::retired_patterns_gate(&held, "retire `weak` -- r\n"),
        crate::retired_patterns_gate(&[], "retire\n"),
        crate::retired_patterns_gate(&held, "retire `x` in b/ -- r; kept elsewhere: w\n"),
    ]
    .into_iter()
    .map(|result| result.expect_err("refused").summary)
    .collect()
}

/// The runnable hints gate refusing each kind of problem it reports: a hint naming no
/// command, a hint opened in another form, a README's command not runnable and a README's
/// hint naming none.
fn hint_refusals() -> Vec<String> {
    let (see, commands) = (crate::HINT_OPENING, crate::README_HINT_OPENING);
    [
        ("a.rs", format!("\"{see}x help)\"")),
        ("a.rs", format!("\"{commands}`x`)\"")),
        ("README.md", format!("{commands}`x`)")),
        ("README.md", format!("{commands}x)")),
        ("a.rs", format!("\"{see}cargo xtask <name>)\"")),
        ("a.rs", format!("\"{see}git restore --staged -- :/a.rs)\"")),
        ("a.rs", format!("\"{see}git checkout HEAD -- a.rs)\"")),
        ("a.rs", "\"run `cargo xtask help`\"".to_owned()),
    ]
    .into_iter()
    .map(|(path, text)| {
        crate::runnable_hints_gate(&[(path.to_owned(), text)])
            .expect_err("refused")
            .summary
    })
    .collect()
}

#[test]
fn names_each_failed_step_once() {
    let refused = |result: Result<(), Failure>| result.expect_err("refused").summary;
    let rust = |text: &str| vec![("crates/audio-core/src/a.rs".to_owned(), text.to_owned())];
    let (real, _) = fixture_metadata();
    let shared = r#"{"workspace_root":"/r","packages":[{"name":"x","dependencies":[{"name":"audio-core","kind":"dev","path":"/r/crates/audio-core"}]}]}"#;
    let alone = [
        (Action::LoadedFilesGate, loaded_files_refusals()),
        (
            Action::TestCodeGate,
            vec![refused(test_code_gate(&rust(
                "#[cfg(test)]\nmod tests {}\n",
            )))],
        ),
        (
            Action::TestDataGate,
            vec![refused(test_data_gate(&rust(
                "const A: &str = include_str!(\"../../../spec/x.json\");\n",
            )))],
        ),
        (
            Action::UntestedTargetsGate,
            vec![refused(untested_targets_gate(
                &targets_metadata(&[("lib", "crates/x/src/lib.rs", true, false)]),
                &[],
            ))],
        ),
        (
            Action::UnviableNamesGate,
            vec![refused(unviable_names_gate(
                "a: b -- killed by no_such_test\n",
                &[],
            ))],
        ),
        (Action::PinGate, vec![refused(crate::pin_gate(&real, ""))]),
        (
            Action::LibraryGate,
            vec![
                refused(crate::library_gate(&real)),
                refused(crate::shared_tests_gate(shared)),
            ],
        ),
        (
            Action::PartLicenseGate,
            vec![refused(crate::part_license_gate(METADATA, &[], &[]))],
        ),
        (Action::CitationGate, vec![refused(cite("\u{23}12 step 4"))]),
        (Action::ListCountsGate, list_counts_refusals()),
        (
            Action::ConflictMarkerGate,
            vec![
                refused(crate::conflict_marker_gate(&[(
                    "a.md".to_owned(),
                    "<<<<<<< x\n".to_owned(),
                )])),
                refused(crate::binary_suffixes("a binary\n").map(|_| ())),
            ],
        ),
        (Action::SourceKindsGate, source_kinds_refusals()),
        (Action::RetiredPatternsGate, retired_refusals()),
        (Action::RunnableHintsGate, hint_refusals()),
        (Action::HermeticGitGate, hermetic_git_refusals()),
        (Action::DelegatingNewGate, delegating_new_refusals()),
        (Action::SplitBoxesGate, split_boxes_refusals()),
        (Action::RegisterNamesGate, register_names_refusals()),
    ];
    let steps = check_steps(Mode::Full { jobs: FAKE_JOBS });
    let classed: Vec<&Action> = steps
        .iter()
        .map(|step| &step.action)
        .filter(|action| carries_its_problems_alone(action))
        .collect();
    assert_eq!(
        classed,
        alone.iter().map(|(action, _)| action).collect::<Vec<_>>(),
        "every gate whose verdict carries its problems alone is refused below, in the order of \
         the steps"
    );
    for (action, summaries) in alone {
        let step = steps
            .iter()
            .find(|step| step.action == action)
            .unwrap_or_else(|| panic!("{action:?} is a step"));
        for summary in summaries {
            assert_eq!(
                times_named(&step.name, &summary),
                0,
                "{}: {summary}",
                step.name
            );
        }
    }
}

#[test]
fn names_a_failed_step_once_as_the_user_reads_it() {
    let steps = check_steps(Mode::Full { jobs: FAKE_JOBS });
    let step = steps
        .iter()
        .find(|step| step.action == Action::TestCodeGate)
        .expect("the test code gate is a step")
        .clone();
    let mut fake = passing();
    drop(fake.files.insert(
        "crates/audio-core/src/a.rs".to_owned(),
        "#[cfg(test)]\nmod tests {}\n".to_owned(),
    ));
    let summary = run_steps(core::slice::from_ref(&step), &mut fake, &mut Vec::new())
        .expect_err("refused")
        .summary;
    assert_eq!(
        times_named(&step.name, &summary),
        step.name.split("; ").count(),
        "each clause once: {summary}"
    );
    assert_eq!(
        summary,
        format!(
            "{}: crates/audio-core/src/a.rs:1: names `test` outside test code: tests live in tests/ or in a *_tests.rs file declared `#[cfg(test)] #[path = \"<name>_tests.rs\"] mod <module>;`",
            step.name
        )
    );
    assert_eq!(
        times_named("A b; c d", "x a B, C d"),
        2,
        "each clause, in either case"
    );
}

#[test]
fn checks_the_pins_in_the_history_of_the_integration_branch() {
    let mut unpinned = passing();
    let listed = unpinned.files.insert(
        format!("capture {}", PINS_LISTED.0),
        "fed4560000000000000000000000000000000000\n\
             a6614dfa18a3b69634f7f581f711d3f509bb5115\n\
             431b8a141a99759fb5c2a5adefd4fc551c43276c\n\
             ee04972235e158a000f4eec8a317cd5323a38944\n\
             a176a87156db34f2e08faa3b116868286907dfcf\n\
             d05cf12df5b2bf72f466cf1a98076688377bba25\n"
            .to_owned(),
    );
    assert!(listed.is_some(), "the passing fake lists the pins");
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut unpinned, &mut Vec::new()),
        Err(Failure {
            summary: "Commit messages, and a changelog entry for each change of behavior: the \
                      history gate is pinned to commits the integration branch does not hold: 2 problems, listed \
                      above"
                .to_owned(),
            details: ["SCOPES_SINCE", "BREAKING_SINCE"]
                .map(|name| {
                    format!(
                        "{name} names 8ff0722ec0273e176d23865891563e8bbe8a1c41, which is not in \
                         the history of fed4560000000000000000000000000000000000 (merge base \
                         with origin/dev): pin a commit the integration branch holds"
                    )
                })
                .to_vec(),
            usage: false,
        }),
        "a branch-only pin, refused before the merge rewrites it"
    );
    let mut unread = passing();
    let _removed = unread.files.remove(&format!("capture {}", PINS_LISTED.0));
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut unread, &mut Vec::new()),
        failed(
            "Commit messages, and a changelog entry for each change of behavior: cannot read \
             the history of origin/dev: `git log --format=%H \
             fed4560000000000000000000000000000000000` exited with code 1: failed"
        ),
        "a history git cannot list"
    );
}

#[test]
fn reads_the_history_or_says_why_it_cannot() {
    let mut fake = passing();
    let _removed = fake.files.remove(&format!("capture {}", HISTORY_LINES[0]));
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed(
            "Commit messages, and a changelog entry for each change of behavior: cannot read the history: `git log --format=%x1e%H%x1f%B HEAD` exited with code 1: failed"
        ),
        "a shallow clone, or no git"
    );
}

#[test]
fn shows_one_problem_inline_and_lists_several() {
    assert_eq!(
        crate::steps::verdict("context", vec![]),
        Ok(()),
        "no problem"
    );
    assert_eq!(
        crate::steps::verdict("context", vec!["a".to_owned()]),
        Err(Failure {
            summary: "context: a".to_owned(),
            details: vec![],
            usage: false,
        }),
        "one problem, in the summary line"
    );
    assert_eq!(
        crate::steps::verdict("context", vec!["a".to_owned(), "b".to_owned()]),
        Err(Failure {
            summary: "context: 2 problems, listed above".to_owned(),
            details: vec!["a".to_owned(), "b".to_owned()],
            usage: false,
        }),
        "several problems, counted, then listed"
    );
}

#[test]
fn wires_every_package_into_the_checks() {
    let steps = check_steps(CHANGES_MODE);
    let fresh: Vec<String> = steps
        .iter()
        .filter_map(|step| {
            if let Action::FreshDirs(paths) = &step.action {
                Some(paths.clone())
            } else {
                None
            }
        })
        .flatten()
        .collect();
    let [shipped, _] = crate::licenses::license_commands();
    for package in PACKAGES {
        let checked: Vec<Option<usize>> = package
            .checks
            .iter()
            .map(|script| {
                steps.iter().position(|step| {
                    step.name == format!("{}: {script}", package.step)
                        && step.action
                            == Action::Run(Cmd {
                                program: "pnpm",
                                args: vec!["run".to_owned(), (*script).to_owned()],
                                dir: Dir::Package(package.dir),
                                env: Vec::new(),
                                sizing: crate::Sizing::Plain,
                            })
                })
            })
            .collect();
        let gated = steps
            .iter()
            .position(|step| step.action == Action::TypeScriptReportsGate(package));
        assert!(
            !checked.is_empty()
                && checked.iter().all(Option::is_some)
                && checked.windows(2).all(|pair| pair[0] < pair[1])
                && checked.last().copied().flatten() < gated,
            "{}: each of its checks runs, in order, before the reports gate: {checked:?}",
            package.dir
        );
        for report in package.reports() {
            assert!(fresh.contains(&report), "{report} is emptied first");
        }
        assert!(
            package_jsons().contains(&format!("{}/package.json", package.dir)),
            "{}: its manifest is versioned",
            package.dir
        );
        assert_eq!(
            shipped.args.contains(&format!("./{}", package.dir)),
            package.shipped,
            "{}: its production licenses are held to the shipped list if it ships",
            package.dir
        );
    }
}

#[test]
fn reports_readme_problems_whatever_the_membership() {
    let mut fake = passing();
    let extra = fake
        .files
        .insert("apps/editor/package.json".to_owned(), PACKAGE.to_owned());
    let removed = fake.files.remove("apps/README.md");
    assert!(extra.is_none() && removed.is_some(), "both problems set");
    let step = |action: &Action| -> Vec<Step> {
        check_steps(CHANGES_MODE)
            .into_iter()
            .filter(|step| step.action == *action)
            .collect()
    };
    assert_eq!(
        run_steps(&step(&Action::MembershipGate), &mut fake, &mut Vec::new()),
        failed(
            "Packages and crates known to the checks, each module's crate of both kinds: the manifests differ from what xtask \
             knows: apps/editor/package.json is not a package of PACKAGES: its checks and \
             reports would not run"
        ),
        "the membership problem, under its own step"
    );
    assert_eq!(
        run_steps(&step(&Action::ReadmeGate), &mut fake, &mut Vec::new()),
        failed("Every part described in a README: parts not described: apps has no README.md"),
        "the README problems, not hidden by the membership one"
    );
}

/// What a cargo command builds: the subcommand, the target (none for the host's), the
/// `--config` and `--target-dir` given, and the packages (`--workspace` as `*`).
type Built = (String, [Option<String>; 3], Vec<String>);

/// What a cargo command builds ([`Built`]), if it builds.
fn built_configuration(cmd: &Cmd) -> Option<Built> {
    let subcommand = cmd.args.first()?;
    if cmd.program != "cargo"
        || !["build", "check", "clippy", "test"].contains(&subcommand.as_str())
    {
        return None;
    }
    let value = |flag: &str| {
        cmd.args
            .iter()
            .skip_while(|arg| *arg != flag)
            .nth(1)
            .cloned()
    };
    let mut packages: Vec<String> = cmd
        .args
        .windows(2)
        .filter(|pair| pair[0] == "--package")
        .map(|pair| pair[1].clone())
        .collect();
    if cmd.args.iter().any(|arg| arg == "--workspace") {
        packages.push("*".to_owned());
    }
    Some((
        subcommand.clone(),
        [value("--target"), value("--config"), value("--target-dir")],
        packages,
    ))
}

#[test]
fn reads_every_configuration_the_check_builds() {
    let gate: Vec<_> = crate::loaded_files_commands()
        .iter()
        .map(|command| built_configuration(&command.cmd).expect("a build"))
        .collect();
    let steps: Vec<_> = check_steps(Mode::Full { jobs: FAKE_JOBS })
        .into_iter()
        .filter_map(|step| {
            if let Action::Run(cmd) = &step.action {
                built_configuration(cmd)
            } else if step.action == Action::FusedBuild {
                built_configuration(&crate::fused_command())
            } else if step.action == Action::OptimizedBuild {
                built_configuration(&crate::optimized_command())
            } else {
                None
            }
        })
        .collect();
    let configurations = |builds: &[Built]| {
        let mut found: Vec<[Option<String>; 3]> = builds
            .iter()
            .map(|(_, configuration, _)| configuration.clone())
            .collect();
        found.sort();
        found.dedup();
        found
    };
    assert_eq!(
        configurations(&gate),
        configurations(&steps),
        "the gate reads every configuration the check builds, and no other"
    );
    for (subcommand, configuration, packages) in &steps {
        assert!(
            gate.iter()
                .any(|(_, read, read_packages)| read == configuration
                    && (read_packages.contains(&"*".to_owned())
                        || packages
                            .iter()
                            .all(|package| read_packages.contains(package)))),
            "every package of `cargo {subcommand}` in {configuration:?} read: {packages:?}"
        );
    }
    for (_, [target, _, _], packages) in &gate {
        assert_eq!(
            packages.contains(&"audio-wasm".to_owned()),
            target.as_deref() == Some("wasm32-unknown-unknown"),
            "the engine's crate for WebAssembly, checked for WebAssembly alone: {target:?}"
        );
    }
    let fused = crate::fused_command();
    let before_harness: Vec<&str> = fused
        .args
        .iter()
        .map(String::as_str)
        .take_while(|&arg| arg != "--")
        .collect();
    assert_eq!(
        crate::loaded_files_commands()[2].cmd.args,
        [
            before_harness,
            vec!["--no-run", "--message-format=json-render-diagnostics"]
        ]
        .concat(),
        "the fused build's own units, not run"
    );
    let optimized = &crate::loaded_files_commands()[3];
    assert_eq!(
        (
            optimized
                .cmd
                .args
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            optimized.tests_only
        ),
        (
            [
                crate::steps::optimized_args(),
                vec!["--no-run", "--message-format=json-render-diagnostics"]
            ]
            .concat(),
            true
        ),
        "the optimized build's own units, not run, its builds of tests alone read: an \
         optimization level sets no cfg, so its libraries and binaries are the first build's"
    );
}

#[test]
fn runs_miri_on_every_crate_of_the_audited_files() {
    assert_eq!(
        crate::unsafe_crates(),
        vec!["visual-wasm", "alloc-counter", "audio-wasm", "web-page"],
        "the crates of the audited files, in the order of RUST_CRATES, but the assembly one"
    );
    assert_eq!(
        crate::ASSEMBLY_FILES,
        ["crates/fpenv/src/word.rs"],
        "the one file Miri cannot run"
    );
    assert!(
        crate::ASSEMBLY_FILES
            .iter()
            .all(|file| UNSAFE_FILES.contains(file)),
        "an audited file"
    );
    assert_eq!(
        crate::miri_command().line(),
        format!(
            "cargo +nightly-2026-11-01 {} test --package visual-wasm --package \
             alloc-counter --package \
             audio-wasm --package web-page --locked -- --include-ignored",
            "miri"
        ),
        "Miri on each of them, ignored tests included"
    );
    assert!(
        check_steps(CHANGES_MODE)
            .iter()
            .any(|step| step.action == Action::Run(crate::miri_command())),
        "a step of the check"
    );
}

#[test]
fn empties_the_coverage_build_before_every_measurement() {
    let mut fake = passing();
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        Ok(()),
        "all green"
    );
    let clean = |line: &str| line.contains("llvm-cov clean --workspace");
    let measurements: Vec<usize> = fake
        .ran
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains("llvm-cov --manifest-path"))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        measurements.len(),
        // The coordinating layer's crate and the page module: two more; the WGSL tools'
        // crate and its binary: two more.
        14 + visual_crates() + visual_binaries() + 1 + 2 + 2,
        "every crate and binary measured, and the locality fixture"
    );
    for index in measurements {
        assert!(
            fake.ran
                .get(index.wrapping_sub(1))
                .is_some_and(|line| clean(line)),
            "a measurement right after a clean coverage build"
        );
    }
}

#[test]
fn stops_when_the_coverage_build_cannot_be_emptied() {
    let mut fake = passing();
    fake.broken = Some(
        Coverage {
            krate: crate::RUST_CRATES[0],
            measured: crate::Measured::Library,
        }
        .clean_command()
        .line(),
    );
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed(
            "Rust coverage counts a crate's own unit tests only: cannot run `cargo +nightly-2026-11-01 llvm-cov clean --workspace`: not found"
        ),
        "the reason the clean failed"
    );
    assert!(
        fake.ran
            .iter()
            .all(|line| !line.contains("llvm-cov --manifest-path")),
        "nothing is measured on a build that could not be emptied"
    );
}

#[test]
fn fails_when_a_supply_chain_file_cannot_be_read() {
    let steps: Vec<Step> = check_steps(CHANGES_MODE)
        .into_iter()
        .filter(|step| step.action == Action::SupplyChainGate)
        .collect();
    assert_eq!(steps.len(), 1, "one step");
    for path in crate::SUPPLY_CHAIN_FILES {
        let mut fake = passing();
        let _removed = fake.files.remove(path);
        assert_eq!(
            run_steps(&steps, &mut fake, &mut Vec::new()),
            failed(format!(
                "Supply-chain configuration as xtask defines it: cannot read {path}: missing"
            )),
            "names the file"
        );
    }
    let mut unlocked = passing();
    let _removed = unlocked.files.remove(crate::PNPM_LOCK);
    assert_eq!(
        run_steps(&steps, &mut unlocked, &mut Vec::new()),
        failed(
            "Supply-chain configuration as xtask defines it: cannot read pnpm-lock.yaml: missing"
        ),
        "the lock file, read for the release-age exclusions"
    );
    let mut excluding = passing();
    let workspace = format!(
        "{}# cross-spawn fixes GHSA-ghv9-86vm-4v8m.\nminimumReleaseAgeExclude:\n  - \
         cross-spawn\n",
        crate::tests::PNPM_TYPED
            .replace("overrides:\n", "overrides:\n  \"cross-spawn\": \"7.1.2\"\n")
    );
    let _workspace = excluding
        .files
        .insert(crate::PNPM_WORKSPACE.to_owned(), workspace);
    let _lock = excluding.files.insert(
        crate::PNPM_LOCK.to_owned(),
        "packages:\n\n  cross-spawn@7.1.2:\n    x: y\n".to_owned(),
    );
    assert_eq!(
        run_steps(&steps, &mut excluding, &mut Vec::new()),
        failed(
            "Supply-chain configuration as xtask defines it: the release-age exclusions: \
             pnpm-workspace.yaml:14: `# cross-spawn fixes GHSA-ghv9-86vm-4v8m.`, where xtask \
             reads the reason of an exclusion as `# <package> fixes GHSA-xxxx-xxxx-xxxx: \
             <reason>`, continued on lines opening with `#  `"
        ),
        "an exclusion without its reason after the advisory, refused through the step"
    );
    let mut fake = passing();
    let _npmrc = fake.files.insert("apps/x/.npmrc".to_owned(), String::new());
    assert_eq!(
        run_steps(&steps, &mut fake, &mut Vec::new()),
        failed(
            "Supply-chain configuration as xtask defines it: the supply-chain configuration: apps/x/.npmrc: an npm configuration file, from which pnpm reads settings (`minimum-release-age-exclude` …): they go in pnpm-workspace.yaml, whose keys xtask checks"
        ),
        "the tracked npm configuration files"
    );
    for hooks in [".pnpmfile.cjs", "apps/x/.pnpmfile.mjs"] {
        let mut hooked = passing();
        let _hooks = hooked.files.insert(hooks.to_owned(), String::new());
        assert_eq!(
            run_steps(&steps, &mut hooked, &mut Vec::new()),
            failed(format!(
                "Supply-chain configuration as xtask defines it: the supply-chain configuration: {hooks}: a pnpm hooks file, whose code pnpm runs at every install, rewriting the manifests it resolves (`readPackage`) and its settings (`updateConfig`): a setting goes in pnpm-workspace.yaml, whose keys xtask checks"
            )),
            "the tracked pnpm hooks files"
        );
    }
}

#[test]
fn requires_the_fused_build_to_have_run_with_its_option() {
    assert_eq!(
        crate::fused_gate(&format!("a\n{}\nb", crate::FUSED_PROOF)),
        Ok(()),
        "the proof line"
    );
    for output in [
        String::new(),
        "test result: ok. 81 passed".to_owned(),
        format!("{} extra", crate::FUSED_PROOF),
        crate::FUSED_PROOF.replace("... ok", "... FAILED"),
    ] {
        assert_eq!(
            crate::fused_gate(&output),
            failed(format!(
                "the fused test build ran without its option: `{}` is missing from its output",
                crate::FUSED_PROOF
            )),
            "{output:?}"
        );
    }
    let command = crate::fused_command().line();
    assert!(
        command.contains(r#"--config build.rustflags=["--cfg", "poyetik_math=\"fused\""]"#)
            && command.contains("--target-dir target/fused")
            && command.contains("--package audio-core --package audio-boxes"),
        "{command}"
    );
    let steps: Vec<Step> = check_steps(CHANGES_MODE)
        .into_iter()
        .filter(|step| step.action == Action::FusedBuild)
        .collect();
    assert_eq!(steps.len(), 1, "one fused build");
    let mut broken = passing();
    broken.fail = Some(crate::fused_command().line());
    // It failed writing nothing: what it writes is held by
    // `keeps_the_failing_tests_of_a_failed_test_build`.
    let _silent = broken
        .files
        .remove(&format!("stdout {}", crate::fused_command().line()));
    assert_eq!(
        run_steps(&steps, &mut broken, &mut Vec::new()),
        failed(format!(
            "Boxes unchanged under the math layer's fused multiply-add option (a test build): the fused test build failed: `{}` exited with code 3",
            crate::fused_command().line()
        )),
        "a build that failed"
    );
    let mut silent = passing();
    let _replaced = silent.files.insert(
        format!("stdout {}", crate::fused_command().line()),
        "test result: ok.\n".to_owned(),
    );
    assert_eq!(
        run_steps(&steps, &mut silent, &mut Vec::new()).map_err(|refused| refused.summary),
        Err("Boxes unchanged under the math layer's fused multiply-add option (a test build): the fused test build ran without its option: `test math::tests::is_built_with_the_fused_multiply_add_option ... ok` is missing from its output".to_owned()),
        "a build without the option fails"
    );
}

/// A message of cargo recording a test of `package` built at `level`.
fn built_test(package: &str, level: &str) -> String {
    format!(
        "{{\"reason\":\"compiler-artifact\",\"manifest_path\":\"/r/crates/{package}/Cargo.toml\",\"profile\":{{\"opt_level\":\"{level}\",\"test\":true}}}}"
    )
}

#[test]
fn requires_the_optimized_build_at_its_level_with_its_law() {
    let every = [
        "audio-boxes",
        "audio-cli",
        "audio-core",
        "fpenv",
        "visual-cli",
    ];
    let built = |level: &str, packages: &[&str]| -> String {
        packages
            .iter()
            .map(|package| built_test(package, level) + "\n")
            .collect()
    };
    let proof = "test object::tests::answers_alike_under_every_host_mode ... ok";
    // A library built for the tests' dependencies, not a test, at another level: not read.
    let dependency = "{\"reason\":\"compiler-artifact\",\"manifest_path\":\"/r/crates/audio-hash/Cargo.toml\",\"profile\":{\"opt_level\":\"0\",\"test\":false}}";
    assert_eq!(
        crate::optimized_gate(&format!(
            "{dependency}\n{}{{\"reason\":\"build-finished\"}}\nrunning 1 test\n{proof}\n",
            built("2", &every)
        )),
        Ok(()),
        "every test at opt-level 2, and the law"
    );
    for (output, message) in [
        (
            format!("{}{proof}\n", built("2", &every[1..])),
            "the optimized test build built no test of audio-boxes".to_owned(),
        ),
        (
            format!("{proof}\n"),
            "the optimized test build built no test of audio-boxes, audio-cli, audio-core, fpenv, \
             visual-cli"
                .to_owned(),
        ),
        (
            format!(
                "{}{}\n{proof}\n",
                built("2", &every),
                built_test("audio-core", "0")
            ),
            "the optimized test build built a test of audio-core at opt-level \"0\", not 2"
                .to_owned(),
        ),
        (
            format!("{}{proof}\n", built("3", &every)),
            "the optimized test build built a test of audio-boxes at opt-level \"3\", not 2"
                .to_owned(),
        ),
        (
            format!("{{not json\n{proof}\n"),
            "the optimized test build gave a message of cargo that is no JSON: key must be a \
             string at line 1 column 2"
                .to_owned(),
        ),
        (
            built("2", &every),
            format!(
                "the optimized test build ran without its law: `{proof}` is missing from its \
                 output"
            ),
        ),
        (
            format!(
                "{}{}\n",
                built("2", &every),
                proof.replace("... ok", "... FAILED")
            ),
            format!(
                "the optimized test build ran without its law: `{proof}` is missing from its \
                 output"
            ),
        ),
    ] {
        assert_eq!(
            crate::optimized_gate(&output),
            failed(message),
            "{output:?}"
        );
    }
    assert_eq!(
        crate::optimized_command().line(),
        "cargo test --locked --package audio-boxes --package audio-cli --package audio-core --package fpenv \
         --package visual-cli --target-dir target/optimized --config profile.dev.opt-level=2 \
         --message-format=json-render-diagnostics -- --include-ignored",
        "the command, written out"
    );
}

#[test]
fn keeps_the_failing_tests_of_a_failed_test_build() {
    // Finding B38 of the fifth catch-up review of xtask and CI: a failed optimized build kept
    // only the reason on stderr, so the law that failed and its message, which libtest writes
    // on stdout, were lost; the fused build lost them alike. Each keeps every line of its
    // stdout but cargo's JSON messages, then its error output, as details. A test's own line
    // opening with `{` was dropped as cargo's, and the error output, which names a test
    // program stopped by a signal, was lost.
    let stdout = "{\"reason\":\"compiler-artifact\",\"package_id\":\"audio-core\"}\n\
                  running 1 test\n\
                  test object::tests::answers_alike_under_every_host_mode ... FAILED\n\
                  \n\
                  failures:\n\
                  \n\
                  ---- object::tests::answers_alike_under_every_host_mode stdout ----\n\
                  thread 'object::tests::answers_alike_under_every_host_mode' panicked at \
                  crates/audio-core/src/object_tests.rs:12:5:\n\
                  the bits differ under flush-to-zero\n\
                  {left: 1, right: 2}\n";
    let stderr = "error: test failed, to rerun pass `-p audio-core --lib`\n\
                  \n\
                  Caused by:\n  process didn't exit successfully: (signal: 6, SIGABRT: process \
                  abort signal)\n";
    let kept = [
        "running 1 test",
        "test object::tests::answers_alike_under_every_host_mode ... FAILED",
        "",
        "failures:",
        "",
        "---- object::tests::answers_alike_under_every_host_mode stdout ----",
        "thread 'object::tests::answers_alike_under_every_host_mode' panicked at \
         crates/audio-core/src/object_tests.rs:12:5:",
        "the bits differ under flush-to-zero",
        "{left: 1, right: 2}",
        "error: test failed, to rerun pass `-p audio-core --lib`",
        "",
        "Caused by:",
        "  process didn't exit successfully: (signal: 6, SIGABRT: process abort signal)",
    ];
    for (action, command, what) in [
        (
            Action::OptimizedBuild,
            crate::optimized_command(),
            "Host-mode laws unchanged on an optimized build (opt-level 2): the optimized test build",
        ),
        (
            Action::FusedBuild,
            crate::fused_command(),
            "Boxes unchanged under the math layer's fused multiply-add option (a test build): the \
             fused test build",
        ),
    ] {
        let steps: Vec<Step> = check_steps(CHANGES_MODE)
            .into_iter()
            .filter(|step| step.action == action)
            .collect();
        let line = command.line();
        let mut fake = passing();
        fake.fail = Some(line.clone());
        let _said = fake
            .files
            .insert(format!("stdout {line}"), stdout.to_owned());
        let _error = fake
            .files
            .insert(format!("stderr {line}"), stderr.to_owned());
        assert_eq!(
            run_steps(&steps, &mut fake, &mut Vec::new()),
            Err(Failure {
                summary: format!(
                    "{what} failed: `{line}` exited with code 3: error: test failed, to rerun \
                     pass `-p audio-core --lib`"
                ),
                details: kept.map(str::to_owned).to_vec(),
                usage: false,
            }),
            "{line}"
        );
    }
}

#[test]
fn refuses_a_failed_or_unoptimized_build_through_its_step() {
    let built: String = [
        "audio-boxes",
        "audio-cli",
        "audio-core",
        "fpenv",
        "visual-cli",
    ]
    .map(|package| built_test(package, "0") + "\n")
    .concat();
    let proof = "test object::tests::answers_alike_under_every_host_mode ... ok";
    let steps: Vec<Step> = check_steps(CHANGES_MODE)
        .into_iter()
        .filter(|step| step.action == Action::OptimizedBuild)
        .collect();
    assert_eq!(steps.len(), 1, "one optimized build");
    let mut broken = passing();
    broken.fail = Some(crate::optimized_command().line());
    // It failed writing nothing: what it writes is held by
    // `keeps_the_failing_tests_of_a_failed_test_build`.
    let _silent = broken
        .files
        .remove(&format!("stdout {}", crate::optimized_command().line()));
    assert_eq!(
        run_steps(&steps, &mut broken, &mut Vec::new()),
        failed(format!(
            "Host-mode laws unchanged on an optimized build (opt-level 2): the optimized test build failed: `{}` exited with code 3",
            crate::optimized_command().line()
        )),
        "a build that failed"
    );
    let mut debug = passing();
    let _replaced = debug.files.insert(
        format!("stdout {}", crate::optimized_command().line()),
        format!("{built}{proof}\n"),
    );
    assert_eq!(
        run_steps(&steps, &mut debug, &mut Vec::new()).map_err(|refused| refused.summary),
        Err("Host-mode laws unchanged on an optimized build (opt-level 2): the optimized test build built a test of audio-boxes at opt-level \"0\", not 2".to_owned()),
        "a build without the option fails"
    );
}

#[test]
fn refuses_a_crate_forcing_a_host_mode_unlisted() {
    let source = |path: &str, text: &str| crate::RustSource::parse(path, text).expect("lexes");
    let calling = "fn run() {\n    fpenv::host::as_host(WORD, || ());\n}\n";
    assert_eq!(
        crate::host_mode_crates_gate(&[
            source("crates/audio-core/src/limiter_tests.rs", calling),
            source("crates/fpenv/src/host.rs", "pub fn as_host() {}\n"),
            // Never named in code: a doc, a comment, a string.
            source(
                "crates/audio-host/src/a.rs",
                "//! Calls `as_host(…)`.\n// as_host(x)\nconst A: &str = \"as_host(x)\";\n",
            ),
            // In no crate of the list of crates.
            source("tools/x.rs", calling),
        ]),
        Ok(()),
        "only the listed crates call it"
    );
    for (sources, unlisted) in [
        (
            vec![source("crates/audio-host/src/lib_tests.rs", calling)],
            "audio-host",
        ),
        (
            vec![
                source("crates/visual-core/src/a.rs", calling),
                source("crates/audio-host/src/b.rs", calling),
            ],
            "audio-host, visual-core",
        ),
        // Written as a raw identifier.
        (
            vec![source(
                "crates/audio-host/tests/c.rs",
                "fn c() { r#as_host(); }\n",
            )],
            "audio-host",
        ),
        // With its type arguments, imported under an alias, passed as a value.
        (
            vec![source(
                "crates/audio-host/src/lib_tests.rs",
                "fn run() {\n    fpenv::host::as_host::<()>(WORD, || ());\n}\n",
            )],
            "audio-host",
        ),
        (
            vec![source(
                "crates/visual-core/src/a_tests.rs",
                "use fpenv::host::as_host as forced;\nfn run() { forced(WORD, || ()); }\n",
            )],
            "visual-core",
        ),
        (
            vec![source(
                "crates/audio-testkit/src/b.rs",
                "fn run() { [WORD].map(|w| (w, fpenv::host::as_host)); }\n",
            )],
            "audio-testkit",
        ),
    ] {
        assert_eq!(
            crate::host_mode_crates_gate(&sources),
            failed(format!(
                "every crate whose code forces a host mode (names `as_host`) must be in \
                 HOST_MODE_PACKAGES, so that its laws run optimized too: {unlisted} is not"
            )),
            "{unlisted}"
        );
    }
    let steps: Vec<Step> = check_steps(CHANGES_MODE)
        .into_iter()
        .filter(|step| step.action == Action::TestCodeGate)
        .collect();
    let mut unlisted = passing();
    let _added = unlisted.files.insert(
        "crates/audio-host/src/forced.rs".to_owned(),
        calling.to_owned(),
    );
    assert_eq!(
        run_steps(&steps, &mut unlisted, &mut Vec::new()).map_err(|refused| refused.summary),
        Err(
            "Test code only in tests/ and declared *_tests.rs files; a Rust test compares an \
             error whole; a crate forcing a host mode runs its laws optimized; no equality over \
             raw floats unless reviewed; no name two audio crates export: every crate whose \
             code forces a host mode (names `as_host`) must be in HOST_MODE_PACKAGES, so that \
             its laws run optimized too: audio-host is not"
                .to_owned()
        ),
        "refused through the test code step"
    );
}

#[test]
fn the_math_layer_gate_fails_when_the_crates_cannot_be_listed() {
    let steps: Vec<Step> = check_steps(CHANGES_MODE)
        .into_iter()
        .filter(|step| step.action == Action::MathLayerGate)
        .collect();
    assert_eq!(steps.len(), 1, "one math layer gate");
    let mut fake = passing();
    let _removed = fake.files.remove(&format!(
        "capture {}",
        crate::metadata_command(crate::CargoWorkspace::Root).line()
    ));
    assert_eq!(
        run_steps(&steps, &mut fake, &mut Vec::new()),
        failed(
            "Box arithmetic only through the math layer: libm in audio-core and audio-testkit only, no raw float in box code, no iterator reduction outside the math layer: cannot list the crates: `cargo metadata --format-version 1 --no-deps --locked` exited with code 1: failed"
        ),
        "says what it could not do"
    );
    assert_eq!(
        run_steps(&steps, &mut passing(), &mut Vec::new()),
        Ok(()),
        "the fake's metadata has no libm"
    );
}

/// The shared known-answer vectors of the escaping of untrusted text.
const SAFE_VECTORS: &str = include_str!("../../../spec/safe-message-vectors.json");

/// The text of a list of `[piece, times]`.
fn vector_text(pieces: &serde_json::Value) -> String {
    pieces
        .as_array()
        .expect("a list of pieces")
        .iter()
        .map(|piece| {
            let times = usize::try_from(piece[1].as_u64().expect("a count")).expect("usize");
            piece[0].as_str().expect("a piece of text").repeat(times)
        })
        .collect()
}

#[test]
fn reproduces_the_shared_vectors_of_escaped_messages() {
    // Roadmap #24 step 55: xtask's copy was tied to the other tools' by no test.
    let json: serde_json::Value = serde_json::from_str(SAFE_VECTORS).expect("valid JSON");
    assert_eq!(
        json["max_chars"].as_u64(),
        Some(u64::try_from(crate::MAX_MESSAGE_CHARS).expect("u64")),
        "same limit"
    );
    let vectors = json["vectors"].as_array().expect("a list of vectors");
    assert_eq!(
        vectors.len(),
        9,
        "every vector is read: the nine of the file"
    );
    for vector in vectors {
        assert_eq!(
            crate::safe_message(&vector_text(&vector["input"])),
            vector_text(&vector["output"]),
            "{}",
            vector["name"]
        );
    }
}

#[test]
fn makes_a_message_safe_to_show() {
    use crate::{MAX_MESSAGE_CHARS, safe_message};
    assert_eq!(
        safe_message("commit abc: unknown type \"x\""),
        "commit abc: unknown type \"x\"",
        "plain text is unchanged, quotes included"
    );
    let hostile = "a\nb\rc\td\u{7f}e\u{85}f\u{202e}g\u{2066}h\u{200f}i\u{200e}i\u{61c}j\u{2028}k\u{2029}l\u{202a}m\u{2069}n\u{1b}";
    assert_eq!(
        safe_message(hostile),
        "a\\u{a}b\\u{d}c\\u{9}d\\u{7f}e\\u{85}f\\u{202e}g\\u{2066}h\\u{200f}i\\u{200e}i\\u{61c}j\\u{2028}k\\u{2029}l\\u{202a}m\\u{2069}n\\u{1b}",
        "control, bidi and line-separator characters are escaped"
    );
    assert_eq!(
        safe_message("é ü 音 \u{202f}\u{206a}\u{2065}"),
        "é ü 音 \u{202f}\u{206a}\u{2065}",
        "other text is kept, the neighbors of the escaped ranges included"
    );
    assert_eq!(safe_message(""), "", "nothing to show");
    let at_limit = "x".repeat(MAX_MESSAGE_CHARS);
    assert_eq!(safe_message(&at_limit), at_limit, "exactly at the limit");
    assert_eq!(
        safe_message(&format!("{at_limit}y")),
        format!("{}…", "x".repeat(MAX_MESSAGE_CHARS - 1)),
        "one character more: cut, and marked"
    );
    assert_eq!(
        safe_message(&"\n".repeat(MAX_MESSAGE_CHARS)),
        format!("{}…", "\\u{a}".repeat((MAX_MESSAGE_CHARS - 1) / 5)),
        "whole escapes only"
    );
    assert_eq!(
        MAX_MESSAGE_CHARS, 1_000,
        "the limit of audio_patch::safe_message"
    );
}

#[test]
fn bounds_a_reason_before_its_remedy() {
    // Finding MC-1 of the seventh deep review of visual block 2 (#34): a remedy added before
    // the line was bounded was the part a long reason cut.
    use crate::MAX_MESSAGE_CHARS;
    use crate::steps::{CONTEXT_ROOM, remedied};
    let room = |left: usize| "r".repeat(MAX_MESSAGE_CHARS - CONTEXT_ROOM - left);
    // Finding R-3 of the mini review of the eighth: a room of 0 emptied the reason, one of 1
    // left the mark alone; a reason is never said empty, so either keeps it whole.
    assert_eq!(
        remedied("ab", &room(0)),
        format!("ab{}", room(0)),
        "no room: the reason whole"
    );
    assert_eq!(
        remedied("abc", &room(1)),
        format!("abc{}", room(1)),
        "a room of the mark alone: the reason whole"
    );
    assert_eq!(
        remedied("ab", &room(2)),
        format!("ab{}", room(2)),
        "exactly its room"
    );
    assert_eq!(
        remedied("\n", &room(5)),
        format!("\\u{{a}}{}", room(5)),
        "an escape counted whole"
    );
    let over = format!("{}r", room(0));
    assert_eq!(
        remedied("ab", &over),
        format!("ab{over}"),
        "a remedy past its room"
    );
}

#[test]
fn keeps_every_remedy_of_the_tree_whole_in_its_longest_context() {
    // Finding MC-1 of the seventh deep review of visual block 2 (#34): each reason said of the
    // tree, in the pre-push hook or the mutation preflight, after the longest step's name.
    use crate::steps::CONTEXT_ROOM;
    use crate::{MAX_MESSAGE_CHARS, safe_message};
    let step = check_steps(Mode::Full { jobs: FAKE_JOBS })
        .into_iter()
        .map(|step| step.name)
        .max_by_key(|name| name.chars().count())
        .expect("a step");
    // Paths long enough to cut each reason: two of the remedies name theirs twice.
    let path = "d/".repeat(84) + "f";
    let long = "d/".repeat(150) + "f";
    let tree = |untracked: Vec<String>, listed: String, unshown: Option<String>| crate::TreeView {
        status: String::new(),
        untracked,
        listed,
        filtered: None,
        unshown,
    };
    let pushed =
        |view: crate::TreeView| crate::pre_push_gate("the push cannot be checked", "1", &view, &[]);
    let pre_push = "the push cannot be checked: the working tree may differ from what is \
                    committed, which the check would include: ";
    // Each reason whole, split where its remedy starts.
    let split = |whole: String, at: &str| {
        let (reason, remedy) = whole.split_once(at).expect("a remedy");
        (format!("{reason}{at}"), remedy.to_owned())
    };
    let clear = |flag: &str| crate::tests::cleared(flag, &path);
    for (failure, context, (reason, remedy)) in [
        (
            pushed(tree(vec![long.clone()], String::new(), None)),
            pre_push,
            split(crate::tests::untracked_reason(&long, &long), "would read: "),
        ),
        (
            pushed(tree(Vec::new(), format!("s {path}\0"), None)),
            pre_push,
            split(
                crate::tests::hidden_reason(
                    &path,
                    &format!(
                        "{} then {}",
                        clear("--no-assume-unchanged"),
                        clear("--no-skip-worktree")
                    ),
                ),
                "changes: ",
            ),
        ),
        (
            pushed(tree(
                Vec::new(),
                String::new(),
                crate::unshown(&crate::TreeBytes {
                    staged: format!("100644 1 0\t{path}\0"),
                    deleted: String::new(),
                    raw: "2\n".to_owned(),
                    converted: "2\n".to_owned(),
                    changed: String::new(),
                }),
            )),
            pre_push,
            split(crate::tests::unshown_reason(&path, &path), "committed: "),
        ),
        (
            crate::preflight::mutant_left_gate(&format!("{long}:1:x\n")),
            "a mutant left in place by a stopped mutation run (each file named restores from \
             the index, which keeps what you staged, by the hint after it): ",
            split(
                crate::tests::restore(&format!("{long}:1"), &long),
                "marker: ",
            ),
        ),
    ] {
        let room = MAX_MESSAGE_CHARS - CONTEXT_ROOM - remedy.chars().count();
        let cut = reason.chars().take(room - 1).collect::<String>();
        assert_eq!(
            failure.map_err(|failure| safe_message(&format!("{step}: {}", failure.summary))),
            Err(format!("{step}: {context}{cut}…{remedy}")),
            "{remedy}"
        );
    }
    // Finding PB-1 of the eighth deep review of visual block 2 (#34): from a path of 205
    // characters (R-3 of its mini review: 205 emptied the reason), the remedy of a file hidden
    // by both marks leaves its reason no room, so the reason stays whole and the line is cut
    // with its remedy (#24 step 109).
    for edge in ["d/".repeat(102) + "f", "d/".repeat(102) + "ff"] {
        let both = [
            crate::tests::cleared("--no-assume-unchanged", &edge),
            crate::tests::cleared("--no-skip-worktree", &edge),
        ];
        assert_eq!(
            pushed(tree(Vec::new(), format!("s {edge}\0"), None))
                .map_err(|failure| failure.summary),
            Err(format!(
                "{pre_push}{}",
                crate::tests::hidden_reason(&edge, &both.join(" then "))
            )),
            "the reason whole at the edge, its remedy after it"
        );
    }
}

/// Whether `text` is lines of at most `max` characters, none holding a control character.
fn safe_lines(text: &[u8], max: usize) -> bool {
    String::from_utf8(text.to_vec()).is_ok_and(|text| {
        text.lines()
            .all(|line| line.chars().count() <= max && !line.chars().any(char::is_control))
    })
}

#[test]
fn shows_untrusted_text_on_one_bounded_line() {
    let line_max = "error: ".len() + crate::MAX_MESSAGE_CHARS;
    let args = ["commit-msg".to_owned(), "COMMIT_EDITMSG".to_owned()];
    for (message, shown) in [
        (
            "\u{1b}]0;owned\u{7} feat: x\n".to_owned(),
            "error: invalid commit message: unknown type \"\\u{1b}]0;owned\\u{7} feat\"\n"
                .to_owned(),
        ),
        (
            format!("{}: y\n", "x".repeat(200_000)),
            format!(
                "error: {}…\n",
                format!(
                    "invalid commit message: unknown type \"{}",
                    "x".repeat(1_000)
                )
                .chars()
                .take(crate::MAX_MESSAGE_CHARS - 1)
                .collect::<String>()
            ),
        ),
    ] {
        let mut fake = passing();
        let _replaced = fake.files.insert("COMMIT_EDITMSG".to_owned(), message);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_cli(&args, &mut fake, &mut out, &mut err), 1, "refused");
        assert_eq!(String::from_utf8(err).expect("UTF-8"), shown, "one line");
        assert_eq!(
            String::from_utf8(out).expect("UTF-8"),
            "expected: <type>(<scope>)!: <summary>, type one of feat, fix, docs, test, refactor, \
             perf, build, ci, chore, style, revert\n",
            "the details"
        );
    }
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &["\u{1b}[2J\nerror: forged".to_owned()],
            &mut passing(),
            &mut out,
            &mut err
        ),
        2,
        "a usage error"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        "error: unknown command \"\\u{1b}[2J\\u{a}error: forged\" (see: cargo xtask help)\n",
        "one line, the argument escaped"
    );
    assert!(out.is_empty(), "nothing on stdout");

    let mut hostile = passing();
    let _replaced = hostile.files.insert(
        crate::CARGO_CONFIG_FILE.to_owned(),
        format!(
            "[build]\u{1b}[8m\nrustflags = [\"{}\"]\n",
            "x".repeat(5_000)
        ),
    );
    let (mut check_out, mut check_err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &["check".to_owned()],
            &mut hostile,
            &mut check_out,
            &mut check_err
        ),
        1,
        "a configuration refused"
    );
    let details = String::from_utf8(check_out.clone()).expect("UTF-8");
    assert!(
        details.contains("\nfound:\n[build]\\u{1b}[8m\nrustflags = [\"xxx"),
        "each line of a detail on its own line, escaped: {details}"
    );
    assert!(
        safe_lines(&check_out, crate::MAX_MESSAGE_CHARS),
        "bounded: {details}"
    );
    assert!(safe_lines(&check_err, line_max), "one bounded error line");
}

/// The memory of the runner the mutants' CI jobs run on, in bytes: GitHub's standard Linux
/// runner of a public repository, 16 GB (GitHub's documentation, "GitHub-hosted runners",
/// "Standard GitHub-hosted runners for public repositories").
const RUNNER_MEMORY: u64 = 16_000_000_000;

#[test]
fn holds_one_wgsl_test_program_at_its_limit_within_the_runner_and_not_two() {
    // Finding C4b-17 of the fourth deep review of the WGSL proof suite: the limit bounds each test
    // program, so the WGSL tools' mutants test one at a time, the one test thread a cap gives them;
    // one program at the limit fits the runner, two would not.
    let wgsl = crate::apart_mutants_command(crate::ApartWorkspace::Wgsl);
    for cap in 1..=256_usize {
        // The programs the command's own arguments run at once, its jobs and its threads
        // both, not the threads a model of them gives.
        let capped = crate::capped_args(&wgsl, NonZeroUsize::new(cap).expect("a cap"));
        let tests = crate::tests::programs_at_once(&capped).expect("its threads given");
        assert!(
            crate::WGSL_MUTANT_MEMORY_LIMIT * tests <= RUNNER_MEMORY
                && crate::WGSL_MUTANT_MEMORY_LIMIT * (tests + 1) > RUNNER_MEMORY,
            "{tests} test programs at once under a cap of {cap}"
        );
    }
}

#[test]
fn gives_the_wgsl_tools_mutants_the_memory_measured_for_them() {
    // The WGSL tools' test at the depth limit passes under lavapipe at 9,472 MiB of address
    // space and fails at 9,216 (CI runs 48163840126 and 48173936599): their mutants run under
    // the smallest whole GiB at least 5% above that edge, the GPU workspace's and the root's
    // under 4 GiB.
    assert_eq!(crate::WGSL_MUTANT_MEMORY_LIMIT, 10_737_418_240, "10 GiB");
    let (edge, gib) = (9_472_u64, 1_024_u64);
    let limit = crate::WGSL_MUTANT_MEMORY_LIMIT >> 20_u32;
    assert_eq!(
        (
            limit % gib,
            limit * 100 >= edge * 105,
            (limit - gib) * 100 < edge * 105
        ),
        (0, true, true),
        "whole GiB; at least 5% above the passing edge; the smallest such (9 GiB is not)"
    );
    assert_eq!(
        crate::WGSL_MUTANT_TEST_RUNNER,
        "--cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \
         \"--as=10737418240\"]",
        "prlimit's address-space limit, the test programs of Linux only"
    );
    assert!(
        crate::WGSL_MUTANT_TEST_RUNNER
            .ends_with(&format!("{}\"]", crate::WGSL_MUTANT_MEMORY_LIMIT)),
        "the runner holds the limit the constant names"
    );
    for (workspace, runner, other) in [
        (
            crate::ApartWorkspace::Wgsl,
            crate::WGSL_MUTANT_TEST_RUNNER,
            crate::MUTANT_TEST_RUNNER,
        ),
        (
            crate::ApartWorkspace::Gpu,
            crate::MUTANT_TEST_RUNNER,
            crate::WGSL_MUTANT_TEST_RUNNER,
        ),
    ] {
        for cmd in [
            crate::apart_mutants_command(workspace),
            crate::apart_mutants_list_command(workspace),
        ] {
            assert_eq!(
                (
                    cmd.args.iter().filter(|arg| *arg == runner).count(),
                    cmd.args.iter().filter(|arg| *arg == other).count()
                ),
                (1, 0),
                "{workspace:?}: its own runner alone: {}",
                cmd.line()
            );
        }
    }
}

#[test]
fn limits_the_memory_of_every_mutant_test_program_on_linux_only() {
    assert_eq!(crate::MUTANT_MEMORY_LIMIT, 4_294_967_296, "4 GiB");
    assert_eq!(
        crate::MUTANT_TEST_RUNNER,
        "--cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \
         \"--as=4294967296\"]",
        "prlimit's address-space limit, the test programs of Linux only"
    );
    assert!(
        crate::MUTANT_TEST_RUNNER.ends_with(&format!("{}\"]", crate::MUTANT_MEMORY_LIMIT)),
        "the runner holds the limit the constant names"
    );
    for cmd in [
        crate::changes_mutants_command(FAKE_JOBS),
        crate::workspace_mutants_command(FAKE_JOBS, None),
    ] {
        assert!(
            cmd.args.iter().any(|arg| arg == crate::MUTANT_TEST_RUNNER),
            "every cargo-mutants run: {}",
            cmd.line()
        );
    }
}

#[test]
fn runs_every_mutant_s_tests_under_nextest_stopping_at_the_first_failure() {
    assert_eq!(crate::MUTANT_TEST_TOOL, "--test-tool=nextest", "nextest");
    assert_eq!(
        crate::MUTANT_FAIL_FAST,
        "--cargo-test-arg=--max-fail=1:immediate",
        "the first failure stops the run and terminates the tests still running, given to \
         the test runs only (nextest refuses it with --no-run)"
    );
    assert_eq!(
        crate::MUTANT_NO_TESTS,
        "--cargo-test-arg=--no-tests=warn",
        "a run of no test missed, as under cargo test, not caught by nextest's exit code 4"
    );
    assert!(
        crate::PINNED_TOOLS.contains(&("cargo-nextest", "0.9.152")),
        "the runner pinned, past the advisory of 0.9.125 to 0.9.149"
    );
    for cmd in [
        crate::changes_mutants_command(FAKE_JOBS),
        crate::workspace_mutants_command(FAKE_JOBS, None),
        crate::apart_mutants_command(crate::ApartWorkspace::Gpu),
    ] {
        for arg in [
            crate::MUTANT_TEST_TOOL,
            crate::MUTANT_FAIL_FAST,
            crate::MUTANT_NO_TESTS,
        ] {
            assert!(
                cmd.args.iter().any(|given| given == arg),
                "{arg} in every cargo-mutants run: {}",
                cmd.line()
            );
        }
        assert!(
            cmd.args.ends_with(&[
                "--".to_owned(),
                "--".to_owned(),
                crate::INCLUDE_IGNORED.to_owned()
            ]),
            "the ignored tests still run, through nextest's own reading of the harness \
             argument: {}",
            cmd.line()
        );
    }
}

#[test]
fn matches_a_mutant_by_its_whole_name_every_regex_character_escaped() {
    assert_eq!(
        crate::steps::REGEX_META,
        "\\.+*?()|[]{}^$#&-~",
        "the meta characters of Rust's regex (regex_syntax::is_meta_character)"
    );
    assert_eq!(
        crate::steps::mutant_name_re(
            "crates/a/src/b.rs:61:5: replace engine_block with () in <impl Add for Sample>"
        ),
        "^crates/a/src/b\\.rs:61:5: replace engine_block with \\(\\) in <impl Add for Sample>$",
        "anchored; `<`, `>`, `/` and `:` left as they are (`\\<` is a word boundary)"
    );
    let every: String = crate::steps::REGEX_META.chars().collect();
    let escaped: String = every
        .chars()
        .flat_map(|character| ['\\', character])
        .collect();
    assert_eq!(
        crate::steps::mutant_name_re(&every),
        format!("^{escaped}$"),
        "each meta character escaped once"
    );
    assert_eq!(
        crate::steps::mutant_name_re(""),
        "^$",
        "nothing but the anchors"
    );
}

#[test]
fn gives_the_wgsl_tools_doc_tests_one_thread_as_their_harness_reads_it() {
    // The WGSL tools' mutants run their tests one at a time through nextest's option, which `cargo
    // test`, running the doc tests, refuses: their doc-test pass gives the harness its own, after
    // the separator, so that its baseline runs (the fix of finding C4b-17 of the fourth deep
    // review of the WGSL proof suite, whose doc-test pass failed its baseline on
    // `--test-threads`).
    let missed =
        ["wgsl-test/src/fuzzing.rs:80:5: replace validate_holds -> Result<(), Broken> with Ok(())"];
    let first = crate::apart_mutants_command(crate::ApartWorkspace::Wgsl);
    assert!(
        first
            .args
            .iter()
            .any(|arg| arg == "--cargo-test-arg=--test-threads=1"),
        "the first run, under nextest, one test at a time: {}",
        first.line()
    );
    let pass = crate::steps::doc_test_pass_command(
        &first,
        &format!("{}/mutants.out", crate::WGSL_MUTANTS_OUT),
        &missed,
    );
    assert_eq!(
        pass.line(),
        format!(
            "cargo mutants --no-config --output=mutants.out/wgsl/mutants.out/doc-tests \
             --cap-lints=true --gitignore=true --cargo-arg=--locked {} {} --timeout-multiplier 2 \
             --manifest-path tooling/wgsl/Cargo.toml --cargo-test-arg=--doc \
             --re=^wgsl\\-test/src/fuzzing\\.rs:80:5: replace validate_holds \\-> \
             Result<\\(\\), Broken> with Ok\\(\\(\\)\\)$ -- -- --include-ignored \
             --test-threads=1",
            crate::MUTANT_BUILD_CONFIG,
            crate::WGSL_MUTANT_TEST_RUNNER
        ),
        "nextest's thread option gone, the harness's after the separator"
    );
    assert_eq!(
        (pass.program, pass.dir, pass.sizing),
        (first.program, first.dir, first.sizing),
        "as the first, sized as it under a cap"
    );
}

#[test]
fn tests_again_with_the_doc_tests_exactly_the_mutants_a_run_missed() {
    let missed = [
        "crates/audio-core/src/block.rs:61:5: replace engine_block with ()",
        "src/lib.rs:3:9: replace a -> bool with true",
    ];
    let res = "--re=^crates/audio\\-core/src/block\\.rs:61:5: replace engine_block with \\(\\)$ \
               --re=^src/lib\\.rs:3:9: replace a \\-> bool with true$";
    let config = format!(
        "--cap-lints=true --gitignore=true --cargo-arg=--locked {} {}",
        crate::MUTANT_BUILD_CONFIG,
        crate::MUTANT_TEST_RUNNER
    );
    let timeouts = "--jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60";
    let cases = [
        (
            crate::workspace_mutants_command(FAKE_JOBS, None),
            MUTANTS_OUT.to_owned(),
            format!(
                "cargo mutants --no-config --output=mutants.out/doc-tests {config} --workspace \
                 {timeouts} --cargo-test-arg=--doc {res} -- -- --include-ignored"
            ),
        ),
        (
            crate::workspace_mutants_command(FAKE_JOBS, crate::Shard::all().nth(1)),
            MUTANTS_OUT.to_owned(),
            format!(
                "cargo mutants --no-config --output=mutants.out/doc-tests {config} --workspace \
                 {timeouts} --cargo-test-arg=--doc {res} -- -- --include-ignored"
            ),
        ),
        (
            crate::changes_mutants_command(FAKE_JOBS),
            MUTANTS_OUT.to_owned(),
            format!(
                "cargo mutants --no-config --output=mutants.out/doc-tests {config} --workspace \
                 --in-diff target/xtask/changes.diff {timeouts} --cargo-test-arg=--doc {res} -- -- --include-ignored"
            ),
        ),
        (
            crate::apart_mutants_command(crate::ApartWorkspace::Gpu),
            format!("{}/mutants.out", crate::GPU_MUTANTS_OUT),
            format!(
                "cargo mutants --no-config --output=mutants.out/gpu/mutants.out/doc-tests \
                 --cap-lints=true --cargo-arg=--locked {} {} --manifest-path \
                 crates/visual-gpu/Cargo.toml --in-place --cargo-test-arg=--doc {res} -- -- \
                 --include-ignored",
                crate::MUTANT_BUILD_CONFIG,
                crate::MUTANT_TEST_RUNNER
            ),
        ),
    ];
    for (first, report, expected) in cases {
        let pass = crate::steps::doc_test_pass_command(&first, &report, &missed);
        assert_eq!(
            pass.line(),
            expected,
            "cargo test (no nextest, no fail-fast, so the doc tests run and every test ends), \
             no shard, its own report below the first, the missed mutants alone, the rest of \
             {}",
            first.line()
        );
        assert!(
            matches!(first.sizing, crate::Sizing::Mutants(_)),
            "a mutation run: {}",
            first.line()
        );
        assert_eq!(
            (pass.program, pass.dir, pass.sizing),
            (first.program, first.dir, first.sizing),
            "as the first, sized as it under a cap"
        );
    }
    let no_separator = Cmd::new("cargo", &["mutants", "--output=x"], Dir::Root);
    assert_eq!(
        crate::steps::doc_test_pass_command(&no_separator, "x/mutants.out", &[]).line(),
        "cargo mutants --output=x/mutants.out/doc-tests --cargo-test-arg=--doc --",
        "a run with no harness arguments gains an empty list of them"
    );
}

#[test]
fn every_rust_mutation_run_of_the_root_is_followed_by_its_doc_test_pass() {
    let jobs = FAKE_JOBS;
    let full = check_steps(Mode::Full { jobs });
    assert!(
        full.iter()
            .any(|step| step.action
                == Action::RustMutants(crate::workspace_mutants_command(jobs, None))),
        "the full check's"
    );
    for shard in crate::Shard::all() {
        assert!(
            crate::part_steps(crate::Part::Mutation(shard), Mode::Full { jobs })
                .iter()
                .any(|step| step.action
                    == Action::RustMutants(crate::workspace_mutants_command(jobs, Some(shard)))),
            "shard {}'s",
            shard.index()
        );
    }
    let krate = crate::RUST_CRATES
        .into_iter()
        .find(|krate| krate.name == "audio-core")
        .expect("the audio library's core");
    let tested = crate::steps::tested_mutants_command(&["--package", "audio-core"], jobs);
    assert!(
        crate::mutants_steps(&crate::Target::Crate(krate), jobs)
            .iter()
            .any(|step| step.action == Action::RustMutants(tested.clone())),
        "`cargo xtask mutants`'s"
    );
    let runs_mutants = |step: &Step| matches!(&step.action, Action::Run(cmd) if cmd.args.first().is_some_and(|arg| arg == "mutants"));
    assert!(
        !full.iter().any(runs_mutants),
        "no cargo-mutants run without it"
    );
}

/// The runner's own program, run as cargo would run a test program under it on Linux: the
/// limit is in force in what it starts (the shell's `ulimit -v`, in KiB).
#[cfg(target_os = "linux")]
#[test]
fn the_mutant_runner_limits_what_it_starts_on_linux() {
    let runner: Vec<String> = crate::MUTANT_TEST_RUNNER
        .split_once(".runner=[")
        .and_then(|(_, list)| list.strip_suffix(']'))
        .expect("a runner list")
        .split(", ")
        .map(|item| item.trim_matches('"').to_owned())
        .collect();
    let (program, args) = runner.split_first().expect("a program");
    let output = std::process::Command::new(program)
        .args(args)
        .args(["sh", "-c", "ulimit -v"])
        .output()
        .expect("prlimit runs");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "4194304\n",
        "4 GiB in KiB, in force in the program started"
    );
}

#[test]
fn reports_every_failure_of_independent_gates() {
    use crate::steps::all_of;
    let failure = |summary: &str, details: &[&str]| Failure {
        summary: summary.to_owned(),
        details: details.iter().map(|&detail| detail.to_owned()).collect(),
        usage: false,
    };
    assert_eq!(all_of([Ok(()), Ok(())]), Ok(()), "none failed");
    assert_eq!(all_of(Vec::new()), Ok(()), "no gate");
    assert_eq!(
        all_of([
            Ok(()),
            Err(failure("a: 2 problems", &["one", "two"])),
            Ok(())
        ]),
        Err(failure("a: 2 problems", &["one", "two"])),
        "one failure, as it is"
    );
    assert_eq!(
        all_of([
            Err(failure("a: the one", &[])),
            Ok(()),
            Err(failure("b: 2 problems", &["one", "two"]))
        ]),
        Err(failure(
            "2 gates failed, listed above",
            &["a: the one", "one", "two", "b: 2 problems"]
        )),
        "two: each one's details, then its summary, in order"
    );
}

#[test]
fn runs_the_review_of_the_changed_lines_unviable_mutants_last_of_the_gates() {
    assert_eq!(
        crate::gates_steps().last().map(|step| &step.action),
        Some(&Action::UnviableOfChangedLines),
        "the changed lines' unviable mutants last"
    );
}

#[test]
fn runs_the_static_gates_of_the_full_check_alone() {
    let full = check_steps(Mode::Full {
        jobs: NonZeroUsize::MIN,
    });
    let gates = crate::gates_steps();
    assert_eq!(
        gates
            .iter()
            .map(|step| step.name.as_str())
            .collect::<Vec<_>>(),
        [
            "Tools and platform",
            "No mutant left in place in the GPU workspace",
            "Float methods of the pinned toolchain banned or reviewed as deterministic",
            "Rust documentation",
            "Rust documentation (GPU workspace)",
            "Rust documentation (WGSL tools workspace)",
            "The WGSL tools' copies of the project's files identical to them",
            "Files rustc loads: tracked, in their crate, those of tests alone named as test code",
            "TypeScript equivalent mutants reviewed",
            "Every bypass of coverage or mutation testing reviewed",
            "Unsafe code confined to the audited files",
            "Every root of both libraries denies its lints; every `no_std` crate built for every portability target or listed",
            "Cargo configuration: no build flag, a locked alias, the workspaces apart sharing the root's settings, the WGSL tools on the GPU renderer's naga",
            "Test code only in tests/ and declared *_tests.rs files; a Rust test compares an error whole; a crate forcing a host mode runs its laws optimized; no equality over raw floats unless reviewed; no name two audio crates export",
            "The tests of each crate read only its declared test data; each Rust command-line tool's tests read the shared vectors; every decimal of the JSON files is read exactly",
            "Tests turned off only where no test can hide, doc tests kept, each compile_fail \
             naming its error code",
            "Every function a review or a specification names exists, each review naming its test; each reader of a file only a tool writes is named in the index",
            "Rust supply chain",
            "Rust supply chain (GPU workspace)",
            "Rust supply chain (WGSL tools workspace)",
            "Rust supply chain (WGSL fuzzing workspace)",
            "Every vendored crate is its published crate but its pinned patch",
            "Every direct dependency reviewed",
            "Bit-defining dependencies pinned to one exact version",
            "Every third-party build script and procedural macro reviewed; the crates each workspace apart shares with the root at one version",
            "Each library depends only on its own crates, its tests also on its test crates; \
             every crate only tests use is shared test code; the WGSL tools on no other part",
            "Every part under the license of its folder, no open part depending on an app",
            "Box arithmetic only through the math layer: libm in audio-core and audio-testkit \
             only, no raw float in box code, no iterator reduction outside the math layer",
            "Supply-chain configuration as xtask defines it",
            "The CPU reference built in the GPU workspace as at the root",
            "Packages and crates known to the checks, each module's crate of both kinds",
            "Every part described in a README",
            "Every roadmap step cited exists on the board, and the implementation order places each step of #12 once, in its review block's place",
            "No prose counts a typed list",
            "The words of the glossary, not their synonyms",
            "No conflict marker left in a tracked text file",
            "Every tracked text file of a known kind",
            "No pattern a fix retired, in the code it was retired from",
            "Every hint a message gives names a command a user can run",
            "Every place that starts a process is listed; every copy of git's variables is xtask's",
            "Every new of a crate is one call to a function mutation testing reaches",
            "Every box type of the audio library is written as its configuration and its state",
            "Every reason of the registers NAMED_REGISTERS lists names what exists",
            "Every source of the CPU reference mutated against the visual corpus or left out with its reason",
            "One version everywhere, changelog well formed, released sections as the integration branch holds them",
            "Commit messages, and a changelog entry for each change of behavior",
            "CI runs exactly the workflows xtask defines",
            "The parts of CI run every check of the full check once",
            "JavaScript dependencies",
            "JavaScript vulnerabilities",
            "JavaScript licenses",
            "Stryker configurations hide no mutant",
            "Each package's check runs exactly the scripts the checks time",
            "Rust unviable mutant reviews all current",
            "Rust unviable mutants of the changed lines reviewed, each built, none tested",
        ],
        "the preflight, the static gates in the order of the full check, then those only the \
         default check runs, then the review of the changed lines' unviable mutants, which \
         neither check runs as a step of its own"
    );
    let changes = check_steps(Mode::Changes {
        jobs: NonZeroUsize::MIN,
    });
    // The preflight first, the review of the changed lines' unviable mutants last.
    let rest: Vec<&Step> = gates
        .iter()
        .skip(1)
        .take(gates.len().saturating_sub(2))
        .collect();
    let only_changes = changes
        .iter()
        .filter(|step| step.action.is_static_gate() && !full.contains(step));
    assert_eq!(
        rest,
        full.iter()
            .filter(|step| step.action.is_static_gate())
            .chain(only_changes)
            .collect::<Vec<_>>(),
        "every static gate of either mode, each step as its check runs it"
    );
    assert_eq!(
        gates.first().map(|step| &step.action),
        Some(&Action::Preflight(
            crate::Preflight::every(),
            crate::MutationRun::Absent
        )),
        "the preflight first"
    );
}

#[test]
fn checks_the_error_codes_of_the_doc_tests_of_the_workspace_crates_alone() {
    assert_eq!(
        crate::bootstrapped(&["a-b-c", "d"]),
        "a_b_c,d",
        "each name as rustc reads it, comma-separated"
    );
    assert_eq!(
        crate::doc_tests_command(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu)).line(),
        "RUSTC_BOOTSTRAP=visual_gpu cargo test --manifest-path crates/visual-gpu/Cargo.toml \
         --workspace --doc --locked --target-dir target/doc-codes -- --include-ignored",
        "the GPU workspace's, alike"
    );
    assert_eq!(
        crate::doc_tests_command(crate::CargoWorkspace::Root).line(),
        "RUSTC_BOOTSTRAP=audio_core,audio_boxes,audio_patch,audio_hash,audio_host,visual_core,\
         visual_boxes,visual_hash,visual_testkit,visual_cli,visual_host,visual_wasm,\
         alloc_counter,fpenv,audio_battery,audio_testkit,audio_cli,audio_wasm,coordinator,web_page,xtask cargo test \
         --workspace --doc --locked --target-dir target/doc-codes -- --include-ignored",
        "the workspace's doc tests, a nightly compiler for its crates alone, in a target \
         directory of their own"
    );
    assert_eq!(
        crate::doc_codes_fixture_command().line(),
        "RUSTC_BOOTSTRAP=audio_core,audio_boxes,audio_patch,audio_hash,audio_host,visual_core,\
         visual_boxes,visual_hash,visual_testkit,visual_cli,visual_host,visual_wasm,\
         alloc_counter,fpenv,audio_battery,audio_testkit,audio_cli,audio_wasm,coordinator,web_page,xtask,doc_codes \
         cargo test --manifest-path crates/xtask/tests/fixtures/doc-codes/Cargo.toml --doc \
         --locked --target-dir target/doc-codes -- --include-ignored",
        "the fixture's, alike: the same list of crates, the fixture's after a comma, and the \
         same options"
    );
}

#[test]
fn proves_the_codes_are_checked_before_the_doc_tests_run() {
    let fixture = crate::doc_codes_fixture_command().line();
    let workspace = crate::doc_tests_command(crate::CargoWorkspace::Root).line();
    let gpu =
        crate::doc_tests_command(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu)).line();
    let wgsl =
        crate::doc_tests_command(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Wgsl)).line();
    assert_eq!(
        wgsl,
        "RUSTC_BOOTSTRAP=wgsl_test cargo test --manifest-path tooling/wgsl/Cargo.toml \
         --workspace --doc --locked --target-dir target/doc-codes -- --include-ignored",
        "the WGSL tools' crate, in its workspace"
    );
    let mut fake = passing();
    assert_eq!(
        crate::actions::doc_tests(&mut fake),
        Ok(()),
        "proven, then run"
    );
    assert_eq!(
        fake.ran,
        [fixture.clone(), workspace.clone(), gpu, wgsl],
        "the fixture first, then each workspace's"
    );
    let mut unchecked = passing();
    let _passes = unchecked.files.remove(&format!("fails {fixture}"));
    let _passed = unchecked.files.insert(
        format!("stdout {fixture}"),
        "test src/lib.rs - (line 4) - compile fail ... ok\n".to_owned(),
    );
    assert_eq!(
        crate::actions::doc_tests(&mut unchecked),
        Err(Failure {
            summary: "the doc tests of crates/xtask/tests/fixtures/doc-codes passed: rustdoc \
                      did not check the error code of a compile_fail doc test"
                .to_owned(),
            details: vec!["test src/lib.rs - (line 4) - compile fail ... ok".to_owned()],
            usage: false,
        }),
        "a code unchecked, what rustdoc said kept"
    );
    assert_eq!(
        unchecked.ran,
        core::slice::from_ref(&fixture),
        "nothing more runs"
    );
    for stream in ["stdout", "stderr"] {
        let mut said = passing();
        let _moved = said.files.remove(&format!("stdout {fixture}"));
        let _said = said.files.insert(
            format!("{stream} {fixture}"),
            "Some expected error codes were not found: [\"E0599\"]\n".to_owned(),
        );
        assert_eq!(
            crate::actions::doc_tests(&mut said),
            Ok(()),
            "said on {stream}"
        );
    }
    let mut other = passing();
    let _cause = other.files.insert(
        format!("stdout {fixture}"),
        "error[E0425]: cannot find value `missing` in this scope\n".to_owned(),
    );
    let _said = other.files.insert(
        format!("stderr {fixture}"),
        "error: doctest failed\nerror: could not compile `doc-codes`\n".to_owned(),
    );
    assert_eq!(
        crate::actions::doc_tests(&mut other),
        Err(Failure {
            summary: format!(
                "the doc tests of crates/xtask/tests/fixtures/doc-codes did not fail on its error \
                 code: `{fixture}` exited with code 3: error: doctest failed"
            ),
            details: [
                "error[E0425]: cannot find value `missing` in this scope",
                "error: doctest failed",
                "error: could not compile `doc-codes`",
            ]
            .map(str::to_owned)
            .to_vec(),
            usage: false,
        }),
        "another failure, rustdoc's cause kept: its output, then the error output"
    );
    let mut failing = passing();
    failing.fail = Some(workspace.clone());
    assert_eq!(
        crate::actions::doc_tests(&mut failing),
        Err(Failure::from(format!("`{workspace}` exited with code 3"))),
        "a doc test of the workspace fails"
    );
}

#[test]
fn rustdoc_checks_the_error_code_of_the_fixture_under_the_variable() {
    use crate::Runner as _;
    // The real tools: the fixture's doc test names E0599 and fails with E0425. Run as the
    // step runs it, it fails saying so; without the variable, the code is not checked.
    let target = scratch("doc-codes");
    let target_dir = target.path().to_str().expect("a UTF-8 path").to_owned();
    let mut runner = crate::tests::system(crate::tests::fixture("doc-codes"));
    let in_scratch = |cmd: Cmd| {
        let mut args: Vec<String> = cmd
            .args
            .iter()
            .filter(|arg| !arg.starts_with("--manifest-path") && !arg.ends_with("Cargo.toml"))
            .cloned()
            .collect();
        let at = args
            .iter()
            .position(|arg| arg == crate::DOC_TESTS_TARGET)
            .expect("its target directory");
        if let Some(arg) = args.get_mut(at) {
            arg.clone_from(&target_dir);
        }
        Cmd { args, ..cmd }
    };
    let checked = runner.run_for_stdout(&in_scratch(crate::doc_codes_fixture_command()));
    assert!(
        checked.ended.is_err() && checked.stdout.contains(crate::UNCHECKED_CODE),
        "refused for its code: {}{}",
        checked.stdout,
        checked.stderr
    );
    let mut bare = in_scratch(crate::doc_codes_fixture_command());
    bare.env.clear();
    let unchecked = runner.run_for_stdout(&bare);
    assert!(
        unchecked.ended.is_ok(),
        "without the variable, the stable compiler passes it: {}{}",
        unchecked.stdout,
        unchecked.stderr
    );
}

#[test]
fn writes_the_gpu_workspaces_unviable_mutants_to_a_report_of_their_own() {
    let command = crate::apart_mutants_command(crate::ApartWorkspace::Gpu);
    assert!(
        command
            .line()
            .starts_with("cargo mutants --no-config --output=mutants.out/gpu --cap-lints=true")
            && command.line().ends_with(
                "--manifest-path crates/visual-gpu/Cargo.toml --in-place -- -- --include-ignored"
            ),
        "every mutant, reported apart, tested in place: {}",
        command.line()
    );
    assert!(
        !command
            .args
            .iter()
            .any(|arg| arg.starts_with("--gitignore")),
        "no copy's option, which cargo-mutants refuses with --in-place: {}",
        command.line()
    );
    assert!(
        command
            .args
            .iter()
            .any(|arg| arg == crate::MUTANT_TEST_RUNNER),
        "under the memory limit of every cargo-mutants run"
    );
    let gpu: Vec<Step> = check_steps(Mode::Full {
        jobs: NonZeroUsize::MIN,
    })
    .into_iter()
    .filter(|step| {
        matches!(
            step.action,
            Action::ApartMutants(crate::ApartWorkspace::Gpu, ..)
        )
    })
    .collect();
    let report = format!("{}/mutants.out/unviable.txt", crate::GPU_MUTANTS_OUT);
    let mut fake = passing();
    let _root = fake.files.insert(
        UNVIABLE_REPORT.to_owned(),
        "crates/a/src/b.rs: r\n".to_owned(),
    );
    let _gpu = fake
        .files
        .insert(report.clone(), "src/lib.rs: s\nsrc/lib.rs: t\n".to_owned());
    assert_eq!(run_steps(&gpu, &mut fake, &mut Vec::new()), Ok(()));
    assert_eq!(
        fake.files
            .get(crate::GPU_UNVIABLE_REPORT)
            .map(String::as_str),
        Some("crates/visual-gpu/src/lib.rs: s\ncrates/visual-gpu/src/lib.rs: t\n"),
        "the GPU workspace's, from the root, in a report of their own"
    );
    assert_eq!(
        fake.files.get(UNVIABLE_REPORT).map(String::as_str),
        Some("crates/a/src/b.rs: r\n"),
        "the root's report untouched"
    );
    let name = "Rust mutation testing (GPU workspace)";
    for (broken, expected) in [
        (
            crate::apart_mutants_command(crate::ApartWorkspace::Gpu).line(),
            format!(
                "{name}: cannot run `{}`: not found",
                crate::apart_mutants_command(crate::ApartWorkspace::Gpu).line()
            ),
        ),
        (
            format!("write {}", crate::GPU_UNVIABLE_REPORT),
            format!(
                "{name}: cannot write {}: read-only",
                crate::GPU_UNVIABLE_REPORT
            ),
        ),
    ] {
        let mut broken_fake = passing();
        broken_fake.broken = Some(broken.clone());
        assert_eq!(
            run_steps(&gpu, &mut broken_fake, &mut Vec::new()),
            failed(expected),
            "{broken}"
        );
    }
    let mut unreported = passing();
    let _removed = unreported.files.remove(&report);
    assert_eq!(
        run_steps(&gpu, &mut unreported, &mut Vec::new()),
        failed(format!("{name}: cannot read {report}: missing")),
        "a complete run always writes its report"
    );
}

#[test]
fn writes_the_gpu_workspaces_unviable_mutants_without_a_run_of_the_roots() {
    let gpu: Vec<Step> = check_steps(Mode::Full {
        jobs: NonZeroUsize::MIN,
    })
    .into_iter()
    .filter(|step| {
        matches!(
            step.action,
            Action::ApartMutants(crate::ApartWorkspace::Gpu, _)
        )
    })
    .collect();
    let report = format!("{}/mutants.out/unviable.txt", crate::GPU_MUTANTS_OUT);
    let mut alone = passing();
    let _no_root = alone.files.remove(UNVIABLE_REPORT);
    let _gpu_alone = alone.files.insert(report, "src/lib.rs: s\n".to_owned());
    assert_eq!(
        run_steps(&gpu, &mut alone, &mut Vec::new()),
        Ok(()),
        "no run of the root's needed, as in CI's part of the mutants not split"
    );
    assert_eq!(
        alone
            .files
            .get(crate::GPU_UNVIABLE_REPORT)
            .map(String::as_str),
        Some("crates/visual-gpu/src/lib.rs: s\n"),
        "its report written all the same"
    );
}

#[test]
fn tells_the_steps_that_run_code_on_a_gpu() {
    let cargo = |args: &[&str]| Action::Run(Cmd::new("cargo", args, Dir::Root));
    let gpu = ["--manifest-path", crate::GPU_MANIFEST];
    for subcommand in ["test", "run", "nextest", "llvm-cov", "mutants", "miri"] {
        assert!(
            cargo(&[subcommand, gpu[0], gpu[1]]).runs_gpu_code(),
            "{subcommand} runs what it builds"
        );
    }
    assert!(
        cargo(&["+nightly-2026-11-01", "llvm-cov", gpu[0], gpu[1]]).runs_gpu_code(),
        "a toolchain named before the subcommand"
    );
    assert!(
        cargo(&["test", "--manifest-path", crate::WGSL_MANIFEST]).runs_gpu_code(),
        "the WGSL tools' tests, which run kernels"
    );
    for (action, why) in [
        (cargo(&["clippy", gpu[0], gpu[1]]), "lints run nothing"),
        (cargo(&["fmt", gpu[0], gpu[1]]), "formatting runs nothing"),
        (cargo(&["test"]), "the root's tests"),
        (cargo(&["test", gpu[0], "Cargo.toml"]), "another manifest"),
        (cargo(&["test", gpu[1]]), "the manifest's path alone"),
        (cargo(&["+nightly-2026-11-01"]), "no subcommand"),
        (
            Action::Run(Cmd::new("pnpm", &["test", gpu[0], gpu[1]], Dir::Root)),
            "not cargo",
        ),
        (
            Action::ToolGate(Cmd::new("cargo", &["doc", gpu[0], gpu[1]], Dir::Root)),
            "a static gate's tool classed by its command: documentation runs nothing",
        ),
    ] {
        assert!(!action.runs_gpu_code(), "{why}");
    }
    // Finding F17-6 of the fourth deep review of visual block 2 (#34): every static gate's
    // tool was classed as running no GPU code, whatever its command ran.
    assert!(
        Action::ToolGate(Cmd::new("cargo", &["test", gpu[0], gpu[1]], Dir::Root)).runs_gpu_code(),
        "a static gate's tool that runs the GPU workspace's tests"
    );
    let coverages: Vec<&str> = check_steps(Mode::Full { jobs: FAKE_JOBS })
        .into_iter()
        .filter_map(|step| {
            let runs = step.action.runs_gpu_code();
            if let Action::Coverage(coverage) = step.action {
                runs.then_some(coverage.krate.name)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        coverages,
        ["visual-gpu", "wgsl-test", "visual-gpu", "wgsl-test"],
        "the coverage of each workspace apart's crates, their libraries and their binaries"
    );
    for action in [
        Action::ApartMutants(crate::ApartWorkspace::Gpu, Vec::new()),
        Action::ApartMutants(crate::ApartWorkspace::Wgsl, Vec::new()),
        Action::DocTests,
        Action::RustMutantsOfChanges {
            jobs: FAKE_JOBS,
            of: crate::Changed::Every,
        },
        Action::RustMutantsOfChanges {
            jobs: FAKE_JOBS,
            of: crate::Changed::Apart(crate::ApartWorkspace::Gpu, Vec::new()),
        },
        Action::RustMutantsOfChanges {
            jobs: FAKE_JOBS,
            of: crate::Changed::Apart(crate::ApartWorkspace::Wgsl, Vec::new()),
        },
    ] {
        assert!(action.runs_gpu_code(), "{action:?}");
    }
    for action in [
        Action::RustMutants(Cmd::new("cargo", &["mutants"], Dir::Root)),
        Action::Preflight(crate::Preflight::every(), crate::MutationRun::Absent),
        Action::CoverageLocality,
        Action::FusedBuild,
        Action::WgslGate,
        Action::WgslCopiesGate,
        Action::RustMutantsOfChanges {
            jobs: FAKE_JOBS,
            of: crate::Changed::RootShard(crate::Shard::all().next().expect("a first shard")),
        },
    ] {
        assert!(!action.runs_gpu_code(), "{action:?}");
    }
}

#[test]
fn runs_in_each_native_part_what_ci_cannot_prove() {
    let gpu = "cargo --manifest-path crates/visual-gpu/Cargo.toml";
    // The crates each part runs: the tests part every crate but those of the workspaces
    // apart, each its own; each corpus, the command checking it.
    let root: Vec<&str> = crate::RUST_CRATES
        .iter()
        .map(|krate| krate.name)
        .filter(|name| !["visual-gpu", "wgsl-test"].contains(name))
        .collect();
    let expected: [(crate::NativePart, &str, Vec<&str>, Vec<String>); 5] = [
        (
            crate::NativePart::Tests,
            "Rust tests",
            root,
            vec![
                "Root: cargo test --workspace --locked -- --include-ignored".to_owned(),
                "optimized build".to_owned(),
            ],
        ),
        (
            crate::NativePart::Audio,
            "audio",
            vec!["audio-cli"],
            vec![format!("conformance {}", crate::conformance_command().line())],
        ),
        (
            crate::NativePart::Visual,
            "visual",
            vec!["visual-cli"],
            vec![
                "Root: cargo run --release --package visual-cli --locked --quiet -- check conformance/visual"
                    .to_owned(),
            ],
        ),
        (
            crate::NativePart::Wgsl,
            "WGSL",
            vec!["wgsl-test"],
            vec![
                "Root: cargo test --manifest-path tooling/wgsl/Cargo.toml --workspace --locked -- --include-ignored"
                    .to_owned(),
            ],
        ),
        (
            crate::NativePart::Gpu,
            "GPU",
            vec!["visual-gpu"],
            vec![
                format!("Root: {} --workspace --locked -- --include-ignored", gpu.replacen("cargo", "cargo test", 1)),
                format!("Root: {} --package wgpu-hal --lib --locked", gpu.replacen("cargo", "cargo test", 1)),
                format!("Root: {} --locked --quiet -- check", gpu.replacen("cargo", "cargo run", 1)),
                "fresh mutants.out".to_owned(),
                format!("gpu mutants {}", crate::apart_mutants_command(crate::ApartWorkspace::Gpu).line()),
                "unviable gate (Partial)".to_owned(),
            ],
        ),
    ];
    assert_eq!(
        expected.iter().map(|(part, ..)| *part).collect::<Vec<_>>(),
        crate::NativePart::ALL,
        "every part, in order"
    );
    assert_eq!(
        crate::RUST_CRATES
            .iter()
            .filter(|krate| krate.workspace != crate::CargoWorkspace::Root)
            .map(|krate| krate.name)
            .collect::<Vec<_>>(),
        ["visual-gpu", "wgsl-test"],
        "the crates outside the root workspace"
    );
    for (part, name, crates, lines) in expected {
        assert_eq!(part.name(), name, "{part:?}");
        assert_eq!(
            crate::RUST_CRATES
                .iter()
                .filter(|krate| part.runs(krate))
                .map(|krate| krate.name)
                .collect::<Vec<_>>(),
            crates,
            "{part:?}"
        );
        assert_eq!(command_lines(&part.steps()), lines, "{part:?}");
    }
}

#[test]
fn types_each_native_step_once_as_the_checks_type_it() {
    // Each step of a native part is a step of the default or the full check, the same name
    // and the same action: every mutant of the GPU workspace is the full check's own step,
    // which needs no run of the root's, its unviable mutants in a report of their own.
    let jobs = FAKE_JOBS;
    let checks: Vec<Step> = [Mode::Full { jobs }, Mode::Changes { jobs }]
        .into_iter()
        .flat_map(check_steps)
        .collect();
    let own: Vec<String> = crate::NativePart::ALL
        .into_iter()
        .flat_map(crate::NativePart::steps)
        .filter(|step| !checks.contains(step))
        .map(|step| step.name)
        .collect();
    assert_eq!(
        own,
        Vec::<String>::new(),
        "no step of the native check's own"
    );
}

#[test]
fn frames_the_native_parts_with_the_tree_recorded_then_unchanged() {
    for parts in [
        &[][..],
        &[crate::NativePart::Audio, crate::NativePart::Gpu],
        &crate::NativePart::ALL,
    ] {
        let inner: Vec<String> = parts
            .iter()
            .flat_map(|part| part.steps())
            .map(|step| step.name)
            .collect();
        let actions: Vec<Action> = crate::native_steps(parts)
            .into_iter()
            .map(|step| step.action)
            .collect();
        assert_eq!(
            crate::native_steps(parts)
                .into_iter()
                .map(|step| step.name)
                .collect::<Vec<_>>(),
            [
                vec!["Working tree recorded".to_owned()],
                inner,
                vec!["Working tree unchanged by the checks".to_owned()]
            ]
            .concat(),
            "{parts:?}: the tree recorded, each part, then the tree unchanged"
        );
        assert_eq!(
            (actions.first(), actions.last()),
            (Some(&Action::TreeRecorded), Some(&Action::TreeUnchanged)),
            "{parts:?}"
        );
    }
}

#[test]
fn says_which_steps_of_the_full_check_start_cargo_mutants() {
    // Literal verdicts, a row per action that tests mutants, so that an action moved to the
    // arm that starts none fails here: the root's mutants (every one, in the full check),
    // the GPU workspace's, the WGSL tools workspace's and the corpus's; its listings and gates
    // start none.
    let jobs = NonZeroUsize::new(3).expect("3 is not zero");
    let starting: Vec<String> = check_steps(Mode::Full { jobs })
        .into_iter()
        .filter(|step| step.action.starts_cargo_mutants())
        .map(|step| step.name)
        .collect();
    assert_eq!(
        starting,
        [
            "Rust mutation testing",
            "Rust mutation testing (GPU workspace)",
            "Rust mutation testing (WGSL tools workspace)",
            "Visual corpus kills every mutant of the CPU reference's code that writes image bytes",
        ]
    );
    let mutants = |sizing| Cmd::new("cargo", &["mutants"], Dir::Root).sized(sizing);
    for (action, starts) in [
        (Action::Run(mutants(crate::Sizing::Mutants(jobs))), true),
        (
            Action::ToolGate(mutants(crate::Sizing::Mutants(jobs))),
            true,
        ),
        (Action::Run(mutants(crate::Sizing::Plain)), false),
        (Action::ToolGate(mutants(crate::Sizing::Stryker)), false),
    ] {
        assert_eq!(action.starts_cargo_mutants(), starts, "{action:?}");
    }
}

#[test]
fn tests_the_gpu_workspace_in_place_and_the_wgsl_tools_in_copies() {
    let gpu = crate::apart_mutants_command(crate::ApartWorkspace::Gpu);
    assert!(
        gpu.line()
            .starts_with("cargo mutants --no-config --output=mutants.out/gpu --cap-lints=true")
            && gpu.line().ends_with(
                "--manifest-path crates/visual-gpu/Cargo.toml --in-place -- -- --include-ignored"
            ),
        "every mutant, reported apart, tested in place: {}",
        gpu.line()
    );
    assert!(
        !gpu.args.iter().any(|arg| arg.starts_with("--gitignore")),
        "no copy's option, which cargo-mutants refuses with --in-place: {}",
        gpu.line()
    );
    let wgsl = crate::apart_mutants_command(crate::ApartWorkspace::Wgsl);
    assert!(
        wgsl.line()
            .starts_with("cargo mutants --no-config --output=mutants.out/wgsl --cap-lints=true")
            && wgsl
                .line()
                .ends_with("--manifest-path tooling/wgsl/Cargo.toml -- -- --include-ignored"),
        "every mutant, reported apart, tested in copies: {}",
        wgsl.line()
    );
    assert!(
        wgsl.args.iter().any(|arg| arg == "--gitignore=true")
            && !wgsl.args.iter().any(|arg| arg == "--in-place"),
        "copies leaving out what git ignores: {}",
        wgsl.line()
    );
    for (command, runner) in [
        (&gpu, crate::MUTANT_TEST_RUNNER),
        (&wgsl, crate::WGSL_MUTANT_TEST_RUNNER),
    ] {
        assert!(
            command.args.iter().any(|arg| arg == runner),
            "under its workspace's memory limit: {}",
            command.line()
        );
    }
}

#[test]
fn writes_each_workspace_aparts_unviable_mutants_to_a_report_of_its_own() {
    for (workspace, out, dir, written, name) in [
        (
            crate::ApartWorkspace::Gpu,
            crate::GPU_MUTANTS_OUT,
            "crates/visual-gpu",
            "mutants.out/unviable-gpu.txt",
            "Rust mutation testing (GPU workspace)",
        ),
        (
            crate::ApartWorkspace::Wgsl,
            crate::WGSL_MUTANTS_OUT,
            "tooling/wgsl",
            "mutants.out/unviable-wgsl.txt",
            "Rust mutation testing (WGSL tools workspace)",
        ),
    ] {
        let steps: Vec<Step> = check_steps(Mode::Full {
            jobs: NonZeroUsize::MIN,
        })
        .into_iter()
        .filter(|step| matches!(step.action, Action::ApartMutants(apart, ..) if apart == workspace))
        .collect();
        let report = format!("{out}/mutants.out/unviable.txt");
        let mut fake = passing();
        let _root = fake.files.insert(
            UNVIABLE_REPORT.to_owned(),
            "crates/a/src/b.rs: r\n".to_owned(),
        );
        let _apart = fake
            .files
            .insert(report.clone(), "src/lib.rs: s\nsrc/lib.rs: t\n".to_owned());
        assert_eq!(
            run_steps(&steps, &mut fake, &mut Vec::new()),
            Ok(()),
            "{name}"
        );
        assert_eq!(
            fake.files.get(written).map(String::as_str),
            Some(format!("{dir}/src/lib.rs: s\n{dir}/src/lib.rs: t\n").as_str()),
            "the workspace's, from the root, in a report of their own: {name}"
        );
        assert_eq!(
            fake.files.get(UNVIABLE_REPORT).map(String::as_str),
            Some("crates/a/src/b.rs: r\n"),
            "the root's report untouched: {name}"
        );
        let command = crate::apart_mutants_command(workspace).line();
        for (broken, expected) in [
            (
                command.clone(),
                format!("{name}: cannot run `{command}`: not found"),
            ),
            (
                format!("write {written}"),
                format!("{name}: cannot write {written}: read-only"),
            ),
        ] {
            let mut broken_fake = passing();
            broken_fake.broken = Some(broken.clone());
            assert_eq!(
                run_steps(&steps, &mut broken_fake, &mut Vec::new()),
                failed(expected),
                "{broken}"
            );
        }
        let mut unreported = passing();
        let _removed = unreported.files.remove(&report);
        assert_eq!(
            run_steps(&steps, &mut unreported, &mut Vec::new()),
            failed(format!("{name}: cannot read {report}: missing")),
            "a complete run always writes its report: {name}"
        );
    }
}

/// cargo-fuzz 0.13.2 puts its own `-artifact_prefix` first after `--`, before the flags
/// given there, and libFuzzer keeps a flag's last value (`fuzz_command`'s doc): each real
/// target's command gives one prefix, among libFuzzer's flags after `--`, below the root's
/// build directory, so that our side of the order cannot regress unseen.
#[test]
fn gives_each_fuzzing_run_its_crashes_directory_last() {
    for target in crate::FUZZ_TARGETS {
        let cmd = crate::fuzz_command(target, &["a.wgsl".to_owned()]);
        let after = cmd
            .args
            .iter()
            .position(|arg| arg == "--")
            .expect("libFuzzer's flags after `--`");
        let prefixes: Vec<(usize, &str)> = cmd
            .args
            .iter()
            .enumerate()
            .filter_map(|(at, arg)| Some((at, arg.strip_prefix("-artifact_prefix=")?)))
            .collect();
        let expected = format!("target/wgsl-fuzz/{}/crashes/", target.name);
        assert_eq!(
            prefixes.iter().map(|&(_, path)| path).collect::<Vec<_>>(),
            [expected.as_str()],
            "{}: one prefix, the target's crashes directory below target/wgsl-fuzz",
            target.name
        );
        assert!(
            prefixes.iter().all(|&(at, _)| at > after),
            "{}: a flag of libFuzzer, after `--`, so after the one cargo-fuzz puts first: {:?}",
            target.name,
            cmd.args
        );
    }
}

#[test]
fn fuzzes_each_wgsl_target_from_a_fixed_seed_on_its_budget() {
    use crate::{FUZZ_TARGETS, FuzzTarget, Part, fuzz_command, fuzz_dirs};
    let validate = FuzzTarget {
        name: "validate",
        runs: 7,
    };
    assert_eq!(
        fuzz_dirs(validate),
        [
            "target/wgsl-fuzz/validate/corpus",
            "target/wgsl-fuzz/validate/crashes"
        ],
        "below the root's build directory, the target's own"
    );
    let seeds = ["a.wgsl".to_owned(), "b/c.wgsl".to_owned()];
    assert_eq!(
        fuzz_command(validate, &seeds),
        Cmd::new(
            "cargo",
            &[
                "+nightly-2026-11-01",
                "fuzz",
                "run",
                "--fuzz-dir",
                "tooling/wgsl/fuzz",
                "validate",
                "target/wgsl-fuzz/validate/corpus",
                "--",
                "-seed=1",
                "-runs=7",
                "-artifact_prefix=target/wgsl-fuzz/validate/crashes/",
                "-seed_inputs=a.wgsl,b/c.wgsl",
            ],
            Dir::Root,
        ),
        "the target's budget, the seed inputs joined"
    );
    assert_eq!(
        fuzz_command(validate, &[]).args.last().map(String::as_str),
        Some("-artifact_prefix=target/wgsl-fuzz/validate/crashes/"),
        "no seed input given when no shader is tracked"
    );
    assert!(
        Action::WgslFuzz(validate).runs_gpu_code() && !Action::WgslFuzz(validate).is_static_gate(),
        "the fuzz part runs kernels on a GPU"
    );
    let jobs = NonZeroUsize::MIN;
    let full = crate::steps::full_order(Mode::Full { jobs });
    let fuzz: Vec<String> = full
        .iter()
        .filter(|(role, _)| *role == crate::parts::Role::Proof(Part::Fuzz))
        .map(|(_, step)| step.name.clone())
        .collect();
    assert_eq!(
        fuzz,
        [
            "Fresh WGSL fuzzing corpora",
            "WGSL fuzzing of validate: 100000 inputs from every tracked shader",
            "WGSL fuzzing of kernel: 100000 inputs from every tracked shader",
        ],
        "the directories emptied, then each target"
    );
    assert!(
        full.iter().any(|(_, step)| step.action
            == Action::FreshDirs(
                FUZZ_TARGETS
                    .iter()
                    .flat_map(|&target| fuzz_dirs(target))
                    .collect()
            )),
        "every directory a run writes emptied"
    );
    let fuzzing = |steps: Vec<Step>| -> Vec<Step> {
        steps
            .into_iter()
            .filter(|step| matches!(step.action, Action::WgslFuzz(_)))
            .collect()
    };
    assert_eq!(
        fuzzing(check_steps(CHANGES_MODE)),
        fuzzing(check_steps(Mode::Full { jobs })),
        "the default check fuzzes as the full check does"
    );
}

#[test]
fn requires_no_test_runner_for_the_changed_lines_unviable_mutants() {
    // The pass builds each mutant and tests none (cargo-mutants' `--check`): git for the
    // changes, cargo and cargo-mutants for the builds, and neither nextest nor prlimit, which
    // only a run testing mutants starts.
    use crate::ToolId::{Cargo, Git, Mutants};
    assert_eq!(
        Action::UnviableOfChangedLines.tools(),
        [Git, Cargo, Mutants]
    );
}

#[test]
fn names_the_tools_a_command_starts_by_its_program_toolchain_and_subcommand() {
    use crate::ToolId::{
        Cargo, Deny, Fuzz, Git, Grep, LlvmCov, Miri, Mutants, Nextest, Nightly, Node, Pnpm, Rustc,
        Tar,
    };
    for (program, args, tools) in [
        ("git", &["status"][..], &[Git][..]),
        ("grep", &["-rnF"], &[Grep]),
        ("rustc", &["-vV"], &[Rustc]),
        ("node", &["scripts/benchmarks.ts"], &[Node]),
        ("pnpm", &["audit"], &[Pnpm]),
        ("tar", &["-xf", "warp.tar"], &[Tar]),
        ("cargo", &["test"], &[Cargo]),
        (
            "cargo",
            &["+nightly-2026-11-01", "miri", "test"],
            &[Cargo, Nightly, Miri],
        ),
        ("cargo", &["+nightly-2026-11-01", "test"], &[Cargo, Nightly]),
        ("cargo", &["+1.91.0", "test"], &[Cargo]),
        ("cargo", &["miri"], &[Cargo, Miri]),
        ("cargo", &["llvm-cov", "report"], &[Cargo, LlvmCov]),
        ("cargo", &["mutants", "--list"], &[Cargo, Mutants]),
        ("cargo", &["deny", "check"], &[Cargo, Deny]),
        ("cargo", &["nextest", "run"], &[Cargo, Nextest]),
        ("cargo", &["fuzz", "build"], &[Cargo, Fuzz]),
        ("sh", &["-c", "true"], &[]),
    ] {
        assert_eq!(
            crate::steps::cmd_tools(&Cmd::new(program, args, Dir::Root)),
            tools,
            "{program} {args:?}"
        );
    }
}

#[test]
fn tests_the_copies_the_gpu_workspace_patches_in_and_no_other() {
    // Today both copies are the same crate, so the step's arguments cannot tell which it
    // selected: a copy of the WGSL tools' lock alone, of another name, must not be tested from
    // the GPU workspace (a mutation run of PR 83's CI found the filter's comparison inverted
    // undetected).
    let copy = |name, lock| crate::vendored::Vendored {
        lock,
        name,
        ..crate::vendored::VENDORED_CRATES[0]
    };
    let copies = [
        copy("gpu-only", crate::preflight::GPU_LOCK),
        copy("wgsl-only", crate::preflight::WGSL_LOCK),
    ];
    assert_eq!(super::gpu_copies(&copies), ["--package", "gpu-only"]);
    assert_eq!(
        super::gpu_copies(&crate::vendored::VENDORED_CRATES),
        ["--package", "wgpu-hal"],
        "the one copy of today's list the GPU workspace patches in"
    );
}

#[test]
fn tells_a_preflight_of_the_mutants_its_command_starts_and_keeps_it_told() {
    let preflight = |mutation| Step {
        name: "Tools and platform".to_owned(),
        action: Action::Preflight(crate::Preflight::every(), mutation),
    };
    let gate = Step {
        name: "No mutant left in place in the GPU workspace".to_owned(),
        action: Action::MutantLeftGate,
    };
    let built = Step {
        name: "Rust unviable mutants of the changed lines reviewed, each built, none tested"
            .to_owned(),
        action: Action::UnviableOfChangedLines,
    };
    for (steps, told, case) in [
        (
            vec![preflight(crate::MutationRun::Absent), gate.clone()],
            crate::MutationRun::Absent,
            "none started",
        ),
        (
            vec![preflight(crate::MutationRun::Absent), gate.clone(), built],
            crate::MutationRun::Starts,
            "one started",
        ),
        (
            vec![preflight(crate::MutationRun::Starts), gate],
            crate::MutationRun::Starts,
            "told by steps chosen later",
        ),
    ] {
        assert_eq!(
            crate::mutation_preflighted(&steps)
                .first()
                .map(|step| step.action.clone()),
            Some(Action::Preflight(crate::Preflight::every(), told)),
            "{case}"
        );
    }
}

/// The commands that build the changed lines' mutants, each its exact line, written out
/// (`--check`: built, none tested), so that a command building other mutants, testing them
/// or writing elsewhere fails here.
#[test]
fn builds_the_changed_lines_mutants_with_exactly_these_commands() {
    let shared = "--cap-lints=true --cargo-arg=--locked \
                  --cargo-arg=--config=profile.test.debug=false \
                  --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \
                  \"--as=4294967296\"] --test-tool=nextest \
                  --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn";
    assert_eq!(
        crate::steps::changes_check_command(FAKE_JOBS).line(),
        format!(
            "cargo mutants --no-config --output=mutants.out-check {} --workspace --in-diff \
             target/xtask/changes.diff --check --jobs 3",
            shared.replacen("--cap-lints=true", "--cap-lints=true --gitignore=true", 1)
        ),
        "the root's, in its jobs"
    );
    assert_eq!(
        crate::steps::gpu_changes_check_command().line(),
        format!(
            "cargo mutants --no-config --output=mutants.out-check/gpu {shared} --manifest-path \
             crates/visual-gpu/Cargo.toml --in-place --in-diff target/xtask/changes-gpu.diff \
             --check"
        ),
        "the GPU workspace's, in place"
    );
}
