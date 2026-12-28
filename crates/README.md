# crates

The **two libraries** (the audio library and the visual library) and the project tooling, as Rust crates of one Cargo workspace, but the GPU renderer, `visual-gpu`, in a workspace of its own.

| Crate | Contents |
|---|---|
| `audio-core` | Box contract across a module boundary, strong types, the math layer, the deterministic plan, its execution modes and event delivery, the output stage and its true-peak limiter, host settings, a store of loaded box types, parameter changes and ramps, split boxes, and a state's encoding and record (`no_std`, no `unsafe`) |
| `audio-boxes` | The boxes (`osc~`, `dac~`), each written once for both precisions, and their registry (`no_std`, no `unsafe`, no math function but the math layer's) |
| `audio-battery` | The fingerprint battery (`spec/engine-design.md`, decision 29): the shared test matrix, the parameter sets and special inputs every box is tried with, and the fingerprint of a box type's outputs over them, which `audio-cli` records and the box laws share (no `unsafe`) |
| `audio-testkit` | Test bench, for tests only: the laws every registered box must respect, and the objective measurements of a signal (`spec/measurements.md`), and a reference for the order of events (no `unsafe`) |
| `alloc-counter` | The global allocator counting heap operations (allocations and releases) and the bytes they ask and keep, in tests: with `fpenv`'s control register, the only `unsafe` of the library's test crates, audited and checked by Miri |
| `fpenv` | Runs native calls of either library in the CPU's default floating-point mode (no flush-to-zero, round to nearest), restoring the host's mode after, and forces a host's mode for their tests (`fpenv::host`): native only (`x86_64`, aarch64), the control register reached by audited inline assembly |
| `audio-patch` | Reads the JSON patch format (`spec/patch-format.md`), and a draft of its next version for tests (`no_std`, no `unsafe`) |
| `audio-hash` | Canonical SHA-256 hash of a render, `render-hash/2`: its render format and arithmetic mode, then its samples (`no_std`, no `unsafe`) |
| `audio-host` | The engine as a host drives it: a patch loaded from its bytes, rendered block by block in its render format through the output stage, its parameters changed at stamped frames, and the state a C interface forwards to; the WebAssembly module is a thin C interface over it (`no_std`, no `unsafe`) |
| `audio-cli` | Offline renderer: renders conformance cases and the live vector in every render format to render hashes, the cases to WAV files too, and checks or rewrites the reference hashes (commands: `cargo run -p audio-cli -- help`) |
| `visual-core` | The visual library's core, standalone (it depends on no other part): images, exact time, the visual box contract, the exact CPU reference renderer and the exact display encoding with its GPU shader (`DISPLAY_WGSL`) (`no_std`, no `unsafe`) |
| `visual-boxes` | The visual boxes (the square), each checked against the visual box laws (`no_std`, no `unsafe`) |
| `visual-hash` | Canonical SHA-256 hash of a sequence of images (`spec/image-hash.md`) (`no_std`, no `unsafe`) |
| `visual-host` | The square a host shows: set up from raw values, rendered, encoded for display, placed for a GPU or hashed, without the heap once set up; values encoded for display and a log of the images shown, for replay, on the heap, fallibly; WGSL shaders by kind; what a C interface forwards to, tested natively (`no_std`, no `unsafe`) |
| `visual-gpu` | The visual library on the GPU through wgpu (Metal, Vulkan, DirectX 12), a Cargo workspace of its own: the square by its WGSL shader, bit for bit the CPU reference's image, any image's display encoding byte for byte the CPU's, in bands past the GPU's buffers, no `unsafe`, and a time benchmark (commands: `cargo run --manifest-path crates/visual-gpu/Cargo.toml -- help`) |
| `visual-cli` | Visual offline renderer: renders the visual conformance cases to image hashes and to image files for the oracle (`export`), prints the values a case holds (`read`), and checks or rewrites their references and the display corpus's bytes (commands: `cargo run -p visual-cli -- help`) |
| `visual-testkit` | Visual test bench: the laws every visual box must respect, over the shared visual test matrix (no `unsafe`) |
| `coordinator` | The coordinating layer above the two libraries: what spans sound and image, which neither library may hold; first, the image a visual sequence shows at each frame of the audio clock, exact (`no_std`, no `unsafe`) |
| `xtask` | Project automation: `cargo xtask check` and the git hooks' commands (commands: `cargo xtask help`) |

The engine compiled to WebAssembly, `audio-wasm`, is in `bindings/audio-wasm`; the visual library compiled to WebAssembly, `visual-wasm`, in `bindings/visual-wasm`; the page module, `web-page` (the visual library and `coordinator` in one module), in `bindings/web-page`.
