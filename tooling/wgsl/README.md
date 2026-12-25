# tooling/wgsl

The WGSL proof suite: tools that hold WebGPU shaders to the bar the rest of the code meets
(validated, run on wgpu and compared with a reference; then mutation, coverage, lint and
formatting, each a card of its own: #47, #48, #49, #50). Each tool is a crate of its
own, built on naga (the WGSL compiler and validator of wgpu, used as is, never reimplemented),
depending on no other part of the repository, so that each can be published and used alone.

These crates form a Cargo workspace of their own (`Cargo.toml` here, with its `Cargo.lock`
and its `deny.toml`): their tree turns on features of crates the engine shares, which one
workspace would unify into the engine's builds, and holds licenses the root's policy does not
allow. Its package fields and lints are exactly the root's, its supply-chain policy derived
from the root's, and its naga the very version the GPU renderer's wgpu uses (each checked by
`cargo xtask check`). What proves each of wgpu's APIs: Vulkan runs on lavapipe in CI, Metal on
the maintainer's Mac (`cargo xtask check --native`), and DirectX 12 on WARP, Microsoft's
software adapter, in CI's Windows job (`cargo xtask check --full --part windows`), whose
first green run is roadmap #53 step 2, and which holds a run once DirectX 12's limits are
measured (roadmap #53 step 5): until then DirectX 12 is only type-checked, by the Windows
lints of `cargo xtask check`. On DirectX 12, the harness compiles shaders with FXC,
chosen explicitly, never searching the DLL search path for DXC's library, as the GPU renderer
does (the choice tested on Windows is roadmap #53 step 3).

| Crate | Contents |
|---|---|
| `wgsl-test` | Test WGSL shaders from Rust: validate them with naga, refusing sources too deep or broad for it, hold each to its proof tier, measure naga's tree of a valid one, run compute kernels on wgpu, alone or chained on GPU buffers, and compare buffers to a reference, exactly or within a stated tolerance (the detail in its crate doc) |

## Fuzzing

`fuzz/` is a Cargo workspace of its own (its `Cargo.toml`, `Cargo.lock` and `deny.toml`),
so that libFuzzer's crate, its C++ build and its license (NCSA, allowed for that crate alone)
stay out of the tools' builds. Its targets, run by cargo-fuzz on the pinned nightly with
AddressSanitizer, are libFuzzer's programs over the tools' public interface:

| Target | What it holds |
|---|---|
| `validate` | `validate` over any source, and naga's measure within small limits derived from its length and bytes (`wgsl_test::fuzzing::validate_holds`): never a panic or an abort, a source accepted within limits at most the defaults accepted at them, and naga's own tree of it no taller than its depth promises |
| `kernel` | `Kernel::new` over any source, on one device: a kernel or an error, never a panic |

`cargo xtask check` checks its formatting, lints, supply chain and manifest, that it builds the
tools' wgsl-test with the very packages beneath it, and that the check fuzzes each of its
programs (`fuzz_targets_gate`); it has no tests of its own: each target decodes its input and
makes one call into wgsl-test, `validate`'s into its hidden `fuzzing` module, whose tests that
crate's coverage and mutants measure. Both modes of the check run each target of xtask's
`FUZZ_TARGETS` on its budget of inputs, from a fixed seed, every tracked shader a seed input,
the inputs it finds and its crashes kept below the root's build directory (`fuzz_command`;
cargo-fuzz still makes an empty `artifacts/` directory per target in `fuzz/`, which git does not
see); a crash fails the check, its input kept, and once fixed becomes a test of wgsl-test. In
the full check the fuzzing is a part of its own; to run it, from the root:

```sh
cargo xtask check --full --part fuzz
```

## Checks

`cargo xtask check` checks this workspace as it checks the root's: formatting, lints,
documentation, tests, 100% line and branch coverage of each crate by its own unit tests, no
surviving mutant, and the supply chain. To run its tests alone, from the root:

```sh
cargo test --manifest-path tooling/wgsl/Cargo.toml --workspace --locked -- --include-ignored
```

## Depth on each backend

A source's depth (`Depth`, at most `Depth::MOST` levels, `Depth::DEFAULT` by default) bounds naga's stack, not what
a backend's compiler takes, which may be less: the compiler then refuses the kernel in its own
words. Measured, each on one machine, the dates and runs in "Measurements" below:

| Compiler | Machine | Deepest compiled |
|---|---|---|
| Metal's | an Apple M2 Pro | named constants 127, expressions and `else if` chains about 254, structures 527 (brackets past 256 refused) |
| FXC, DirectX 12's | WARP, on GitHub's Windows runner | a chain of `* x`: 9,986 (9,987 refused); every other construct whose HLSL text stays within the budget, at the corpus's limit (the constants' text passes it, and never reached FXC) |
| lavapipe, Vulkan's | CI's Linux runner | every construct at 1,024 and 4,096, none refused |

So a kernel meant to compile on every compiler measured stays under about 127 levels: an
inference from these points, not a measurement at 127, since FXC was never given the constants
and lavapipe was measured at 1,024 and 4,096 only. Not measured: the drivers of real GPUs (NVIDIA, AMD, Intel), DXC and every FXC but the runner's,
browsers' compilers, OpenGL and GLES, other versions of macOS and other Apple GPUs. A limit to
read per compiler is #46 step 53.

## Measurements

Dated records the code points to, each with its conditions. All on an Apple M2 Pro (Metal, 16 GiB)
shared with other work, but the two on WARP below.

- **The largest uniform DirectX 12's compiler takes** (CI run 51337465983, 2026-12-23, GitHub's
  Windows runner, WARP, "Microsoft Basic Render Driver (dx12)", wgpu 30.0.2 compiling with FXC): a
  kernel declaring `var<uniform>` of `array<vec4<u32>, 4097>` was refused by FXC, "error X4601:
  the size of constant buffer table is 4097 16-byte entries, which exceeds maximum allowed size
  of 4096 entries", as was the same kernel with another name; 4,096 entries is 65,536 bytes,
  WebGPU's default uniform binding limit. So `Kernel::new` refuses a binding past the device's
  limit before any backend compiles it (`refuses_a_binding_the_device_cannot_bind_when_it_compiles_the_kernel`).

- **The HLSL text of a chain of named constants** (2026-12-23, an Apple M2 Pro, naga 30.0.2's
  HLSL writer with `wgsl-in` and `hlsl-out` at the WGSL tools' locked versions, naga's default
  HLSL options, nothing run on a GPU): a kernel declaring `const A0 = array(1u);` then
  `const A{i} = array(A{i-1});` was written in 15,975 bytes at 16 constants, 79,663 at 32,
  481,727 at 64, 3,302,139 at 128 and 24,348,091 at 256: each doubling multiplies the text by
  4.99, 6.05, 6.85 and 7.37, toward the cube of the count, since naga's constant evaluator puts
  each constant's initializer in place of its name and the writer writes every level whole,
  each wrapped constructor's name growing with the array's depth. At the corpus's 2,046
  constants that is about 11.6 GiB, extrapolated, not measured; in CI's Windows job (run
  51325403240) the test process aborted there on a failed allocation of 21,474,836,480 bytes,
  the `String` wgpu-hal's DirectX 12 backend writes the text into before FXC reads it. So
  `Kernel::new` writes that text once on every backend, into a sink that keeps none of it and
  stops past a budget, and refuses a source past it before any backend compiles it
  (`refuses_a_source_whose_translation_passes_the_budget_before_any_backend_compiles_it`).

- **What FXC compiles on WARP** (CI runs 51702603251 and 51688106048, 2026-12-25, GitHub's
  Windows runner, WARP, wgpu 30.0.2 compiling with FXC, a debug build; times from the job log's
  timestamps, one run each). The FXC probe, a test run in CI's Windows job only, wrote each
  construct of the corpus at its count through naga's HLSL writer with wgpu-hal's options, then
  compiled it:
  functions (4,092) in 268,143 bytes of HLSL, structures (4,091) in 137,193, swizzle (4,096) in
  20,791, binary (4,096) in 130,290, prefix (4,096) in 12,598 and `else if` (1,024 links) in
  12,701,444, each compiled in 0.11 to 6.81 s; FXC's time does not follow the bytes. A chain
  of `* x` compiled at 9,986 levels and was refused at 9,987 and at 12,000, "memory exhausted",
  FXC's parser stack, as its message reads (a Bison parser's, by its words, not confirmed):
  a dated record, since the probe is removed; a test holds only the refusal at 12,000
  (`compiles_a_kernel_past_the_default_depth_on_its_levels_as_its_backend_does`). Inferred
  types (4,092) write 369,116,934 bytes, which FXC compiled and ran in 13 min 58 s on main's run
  (51688106048); the constants (2,046) pass 2 GiB, where the probe stopped counting. So the HLSL
  budget is 512 MiB, the inferred types' text rounded up to a power of two, derived from memory
  and measured on WARP only (`HLSL_BUDGET`). The probe waited 400 s of its budget of 2,700 s in
  run 51702603251, all 2,700 s in run 51734453248 (a refusal for want of memory, `X3093`, taken
  for FXC's and bisected), and 370 s in run 51830143073, which found the same counts. It was a
  measuring tool, not a proof, and was removed on 2026-12-25 by the commit "test(wgsl-test):
  remove the FXC probe"; its code is that commit's parent's. A limit each compiler is measured
  to take, read on the user's device, is #46 step 53.

- **A callback taken as fired once the poll returned** (a debug build, 2026-11-24, load 2.5 to
  5.8): the stress test below, `Mapped`'s wait replaced by a `try_recv`, failed in 61 of 200,
  85 of 200, then 338 of 1,000 runs, each a process of its own: about 35% (484 of 1,400), a
  few of them the device's loss of the record below rather than the race.
- **Two threads on one queue** (a debug build, 2026-11-24 unless dated, load 2.5 to 5.8 where no other is stated). The stress test `reads_back_from_many_threads_sharing_the_device`
  (16 threads, 60 reads each), run in a process of its own each time: 10 of 2,200 runs lost the
  device for no reason when submissions and waits could overlap, the failure starting with wgpu's
  panic "Parent device is lost" in `Device::poll` in the run kept whole; 37 of 2,000 runs failed
  when only submissions were kept apart from waits that poll a millisecond at a time, the one
  examined with wgpu-core's panic "If the queue is empty, the current submission index should be
  at least the wait submission index". The causes are read in wgpu 30.0.2's source (`wgpu-hal`'s
  Metal fence, `wgpu-core`'s `Device::maintain`) and not confirmed by a log.
  With one thread at a time, in turns of a millisecond at most: 0 of 2,000 runs failed (load 2.0
  to 6.9). Each wait polling for its own submission's index instead of the last submission
  so far (2026-11-27, the same test, each run a process of its own): 0 of 2,000 runs failed (load
  1.7 to 12.2, median 4.3, four runs in five from 3.5 to 5.3). Each write taking a turn too (2026-11-27, the
  same test and runs): 0 of 2,000 runs failed (load 2.3 to 6.1, median 3.7, four runs in five
  from 2.8 to 4.7). The cost of the turns, on this
  test alone, which does nothing but contend: the process
  takes 0.223 s against 0.110 s (medians of 150 runs each, interleaved, load 6.9 to 8.6). How long
  a thread waits for its turn is not measured; each other thread holds at most one turn before
  it, a submission or a poll of a millisecond.
- **The memory of a comparison** (a debug build, 2026-11-24, load 2.5 to 5.8, 3 runs each,
  their spread under 2 MB). A 64 MiB buffer compared as bytes peaked at 1,284 MB of footprint
  when every pair of values was made before the first was looked at, and at 278 MB once they are
  paired one at a time (the commit "pair the values of a comparison one at a time"); the test
  took 1.9 s, then 2.3 s.
- **Stack a level** (2026-11-25, on the branch's commit "never use a device again after a wait timed
  out", load 4.6 to 7): the stack naga's walks take for each level of a construct, by bisection to
  1/64 of the depths that return on threads of 8 MiB and of 32 MiB, in a child process each. In a
  debug build, `Kernel::new` takes 25,785 bytes a level of an expression of operators (24,966 of
  prefixes, 25,471 of swizzles) and 40,590 a link of `else if`, which the depth counts as four
  levels; `validate` alone, 7,384 and 40,590. In release, about 600 bytes a level of an expression
  and 1,748 a link. Each of those levels is one expression of naga's tree; `+ - / %` and an
  assignment by an operator, which may hold two (a splat naga inserts under the operation), count
  two levels, so that no level counts more than one expression of its tree (every level the scan
  counts is listed in `Depth`'s doc). So the 64 KiB a level of
  `STACK_PER_LEVEL` is 2.5 times an expression's level and 6.4 times a link's four levels in a debug
  build (each rounded down to a tenth), declarations and braces not measured, and an expression at
  the depth's limit inside a chain at its own needs 1.82 times less than the depth's stack. Not
  measured: x86_64, Windows, the coverage build, the SPIR-V and HLSL back ends, `Kernel::new` on
  inferred types and constants (the run was cut by its time limit), the drop of a kernel's module by
  wgpu, and the stack a level of a chain of nested indices, which the MSL and HLSL writers recurse
  on as naga's tree, two levels an index (#46 step 36), on the deepest chain naga parses: naga
  30.0.2's parser stops at a recursion of 200 (`src/front/wgsl/parse/mod.rs`, line 348,
  `recursion_depth >= 200`), and parses at most 197 nested indices in the test's kernel
  (`compiles_the_deepest_index_chain_naga_parses_as_its_backend_does`), below the limit of the
  default depth, so that no chain of indices at that limit, or a deeper one's, exists. The tests at the limits, which the coverage
  step and CI's lavapipe run too, observe on each platform that the stack holds.
- **Stack of a source's base** (2026-12-08). CI's first run of the suite on its x86_64 Linux
  runner (run 48002960240) aborted the unit tests with a stack overflow of naga's thread, in
  the debug and the coverage builds, where a stack of 64 KiB a level and no base had held on
  the Mac. A first diagnosis blamed the depth: by the same bisection, on x86_64 under Rosetta
  standing in for Linux (the same code generation) and on aarch64, in debug and coverage
  builds, every stage of naga (parse, validation, the SPIR-V, MSL and HLSL writers, and the
  SPIR-V of wgpu-hal 30.0.2's Vulkan backend with and without wgpu's debug flags) takes at
  most 6.5 KB a level of an expression and 39.6 KB a link of `else if` on either, within
  `STACK_PER_LEVEL`; and on CI, lavapipe compiled every construct at its limit at depths of
  1,024 and 4,096 levels in the calling thread (run 48022898963). The overflow was the base:
  with the deep tests left out, the test at the smallest depths still overflowed (run
  48016745893), and the smallest raw thread stacks on which naga parses and validates
  ordinary sources are, on CI's Linux (run 48022898963), 59 KiB for a plain function, 70 KiB
  for a storage binding written once and 133 KiB for a function with two `else if` links,
  against 33, 49 and 113 KiB on an Apple M2 Pro: a depth of 1 gave 64 KiB. Naga's thread is
  sized from the levels a source reaches, at least `FLOOR`, 2 MiB, 15.3 times the most
  naga's parse and validation took on Linux, rounded down to tenths; `Kernel::new`'s own
  fixed cost there, wgpu's writer and lavapipe's compile on that thread included, is not
  measured (#46 step 48). Measured on lavapipe only among Linux's drivers; Windows is not
  measured.
- **Stack a level, by construct** (2026-11-30 18:47, Apple M2 Pro, macOS 26.5.2, rustc 1.99.1,
  load 1.8 to 2.4, naga and wgpu 30.0.2 at the tools' lock): the least stack each source
  returns on, by bisection to 16 KiB from 16 KiB to 512 MiB, a probe of its own process each
  run, only a stack overflow moving the bisection (any other end reported). The probe, not
  versioned, runs on that thread what `Kernel::new` runs on naga's: naga's parse and its
  validation (every rule, default capabilities), then wgpu's own parse of the source and its
  compute pipeline, with wgpu's default instance flags and wgpu-hal as published; it leaves
  out what `Kernel::new` also runs there, its check of loops with no way out, its reading of
  the bindings and naga's compaction of the module, and the flags `Kernel::new` gives its
  instance. In a debug build, what that path takes a level of an expression of operators, a
  link of `else if` (four levels), a brace and a declaration of constants, and the most at
  depth 0 (before a chain of `else if`), is the table `MEASURED` of wgsl-test's shared test
  module (`lib_tests.rs`), from which its depth tests derive each weight; beside it, a declaration of functions took 710 bytes, of
  structures 534 and of inferred types 33, and `validate` alone 7,345 an operator and the same
  for links and braces. This record and "Stack of a source's base" disagree: there, each stage
  of naga took at most 6.5 KB a level of an expression, run alone; here, the probe's path took
  25,693 bytes, about four times more, though the stages run one after the other. Which part
  of the path takes the rest, and what `Kernel::new` as it ships takes, is not measured (#46
  step 48). A brace, above half of the 64 KiB a level, counts two levels (`WEIGHT_BRACE`); the
  floor of 2 MiB is more than twice that fixed cost.
  Sized by the sum of their constructs' levels, the two mixes measured (braces around an
  expression and a chain of `else if`, the depth tests' table `MIXES`) keep a margin either
  way a brace is counted, where the stack of their largest construct alone keeps less, so
  the sum is kept: the margins are stated in `STACK_PER_LEVEL`'s doc, as the depth tests
  derive them from `MIXES`. In release, most sources return on 16 KiB, a link
  about 1.7 KB. Metal's shader compiler refuses a bracket nesting past 256, whatever the
  stack: `Kernel::new` compiled expressions and chains to about 254 levels, structures to 527,
  constants to 127. Not measured: x86_64, Windows, the coverage build, the driver's own
  compile on naga's thread (lavapipe's, on Linux, compiled each construct alone at its limit
  in CI, as "Stack of a source's base" says, and FXC on WARP, as "What FXC compiles on WARP"
  says; mixed sources on either, not), short-circuit `&&` and `||` chains, which naga lowers to nested `if` statements (#46 step
  49), prefix, postfix and index chains and templates (counted as expression levels), the declarations the scan counts
  beyond functions, structures, inferred types and constants, and a third size per construct to test linearity.
- **naga's parse time** (2026-11-26, load 1.6 to 3.4, medians of 3 runs a size, their spread
  within 5% above 5 ms). naga 30.0.2's `parse_str`, timed alone on sources of one shape, grows
  with the square of the functions of a source and of the expressions of one function or of the
  module's constants, in a debug build as in release, while lines of comments grow linearly.
  4,096 functions, the declarations of the default depth, take 0.96 s in a debug build and
  0.037 s in release; 16,384, those of `Depth::MOST`, take 15.1 s and 0.55 s. `let` statements,
  which the depth scan does not count: 32,768 in one function take 12.4 s in a debug build, and
  524,288 take 10.8 s in release. `Kernel::new` parses a source twice, once for its checks and
  once in wgpu. In one function, lines of a sum of a parameter (`s = s + p + … ;`, 17 tokens
  each) cost about 3.7 times what `let` statements do a token: 17,408 tokens take 0.77 s in a
  debug build, 34,816 take 3.1 s and 69,632 take 11.8 s (2026-11-26, load 3.5 to 3.9, medians of
  3 runs, their spread within 9%); not measured in release. `Breadth` bounds these times: at its
  default, 65,536 tokens of one function and 1,024 functions.
