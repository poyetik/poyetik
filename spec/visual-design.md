# Visual library design decisions

The decisions the visual library is built on. Sections 1 to 10 are those of its first version (roadmap #34 steps 1 to 9), the minimum the first image needed. Sections 11 to 18 are the visual engine's design decisions (roadmap #35 step 2), taken before any code that depends on them: they extend sections 1 to 10, and where one replaces part of an earlier section, that section says so. Each gives the decision, why, the alternatives rejected and its consequences; each of sections 11 to 18 also says the roadmap step that builds it (its **Status.**), until which the library does what sections 1 to 10 say.

The visual library mirrors the audio library's design principles (`engine-design.md`): a contract every box implements, exact and deterministic rendering, laws checked on every box, proof across targets. It shares no code with the audio library.

## Words

The words of the visual library are those of `GLOSSARY.md`, section Visuals, defined there once.

---

## 1. A standalone library

**Decision.** The visual library is usable on its own: it depends on no other part of the project, the audio library included (its tests use the workspace's counting allocator, a test-only crate), as `spec/engine-design.md` decision 32 requires of every library. xtask's library gate checks it: the crates holding `CrateRole::VisualLibrary` depend, within the project, only on each other, and their tests also on the crates holding `CrateRole::VisualLibraryTests` (the test kit, the counting allocator and the shared floating-point mode crate, `fpenv`), which depend only on the library and on each other, so that nothing it or its tests reach, however indirectly, is outside them; its command-line tool, `visual-cli`, is held to the same; its third-party dependencies are reviewed and, all being bit-defining, pinned exactly, as the audio library's are. Exact musical time will come from the shared time crate (#37), the one other crate it may depend on. What spans sound and image (a clock shared with the audio engine, a scene with sound sources) lives in the coordinating layer above both libraries, which uses each only through its public interface.

**Why.** Each library is released as open source, ready to use as is: its own WebAssembly module (`visual-wasm`, as `audio-wasm` for the audio library) is the artifact for those who use it alone. The coordinating layer costs nothing at run time: the product (the playground, the editor, the exports) links both libraries into one program, never one module per library side by side; in the browser each thread loads one module holding what it needs (the audio worklet never loads the drawing code, since it never draws), the page's built by `bindings/web-page` with the coordinating layer's crate, `coordinator` (`engine-design.md`, decision 33, which says who builds each when), and the compiler sees through the crates; benchmarks are to prove it (#35 step 3).

**Rejected.** One engine for sound and image: neither could be used alone.

## 2. Exact time

**Decision.** An image rate is an exact, reduced fraction `numerator / denominator` images per second, from 1 to 1000 images per second (`ImageRate`). Image `n` is at the exact instant `n × denominator / numerator` seconds. A visual box renders an image as a pure function of its instant (section 11; and of its parameters and output size, section 5): **random access**, any image can be rendered first, and rendering it twice gives the same bits.

**Why.** Broadcast rates are not whole numbers (`24000/1001`); a floating-point rate drifts and differs between targets. Random access is what cues, seeking and editing need; the audio library's seek law (`engine-design.md`) is the same property.

**Rejected.** Floating-point time; a per-image accumulator, which drifts and forbids random access.

Durations (a cycle, later a cue) are exact reduced fractions of seconds too (`Seconds`).

**Point sampling.** Image `n` samples what it shows at the instant `n × denominator / numerator` alone, as a shutter open for no time would: no motion blur, so a fast motion strobes and can alias in time (a wheel turning backwards; a motion whose cycle is one image never moves). A shutter that opens over part of the interval to the next image, configurable per output and closed (point sampling) by default for live work, is section 11's (#35 step 30); the square's images at the default shutter keep their bits.

A box renders an exact instant, its image rate in the render context, from section 11 on (#35 step 21).

**Consequences.** The square computes its position from the instant (section 11) in 128-bit integer arithmetic: exact for every instant, the image of every index up to 2⁶⁴ − 1 at every rate included. Boxes with state (feedback, particles) will need checkpoints to keep random access (#35 step 8).

## 3. Images

**Decision.** An image has a width and a height from 1 to 16 384 pixels, at most 2²⁵ pixels in all (8K UHD and 16 384 × 2048 fit), and its pixels row by row from the top, each row from the left, each pixel four 32-bit floats: red, green, blue, alpha. One color encoding for now: **linear light** (no transfer function), the primaries and white point of ITU-R BT.709 (those of sRGB), full range, alpha premultiplied. Every image carries its encoding. An image allocates all its memory when it is created, and its creation can fail: where the machine cannot hold it (up to 512 MiB at the largest size), it is refused with its size named (`Image::try_new`, `VisualError::OutOfMemory`), never an abort or a trap, the WebAssembly instance kept usable (proven by filling a module's memory from outside: `bindings/visual-wasm`, conformance tests); rendering into it never allocates. Every value of an image is finite, never subnormal and never -0 (a box writes 0 instead): a target that flushes subnormals to zero, as GPUs and some CPUs do for speed, or that signs zero differently, then cannot change an image's bits, nor its hash, and no visible value is lost, since a subnormal is below 2⁻¹²⁶ (about 1.18 × 10⁻³⁸), and the finest step of a 16-bit display above 10⁻⁶ (one code of 16-bit sRGB near black, 1 / (65 535 × 12.92), about 1.18 × 10⁻⁶: 32 orders of magnitude apart) (decided at #34 step 5; held by the finite-values law).

**Why.** The pixel limit makes every target accept the same sizes, a size every target can request: a 32-bit target, WebAssembly included, allocates at most 2³¹ − 1 bytes at once, and 2²⁵ pixels of four floats take 2²⁹ (whether a machine has that memory is another matter: a microcontroller does not), so that two images (one replacing the other) still fit in 4 GiB. Blending and filtering are only correct in linear light; floating point keeps headroom and high dynamic range open; carrying the encoding on every image makes later encodings (Display P3, BT.2020, PQ, HLG) additions to the data and hash formats, not breaking changes there (the Rust `ColorEncoding` enum stays exhaustive on purpose: a new variant breaks every match, the image hash's included, so that none can miss it).

**Rejected.** 8-bit sRGB images: blending in a non-linear encoding is wrong, and moving to linear later is costly.

Whether a color value may exceed its alpha (emission, high dynamic range) is decided with the color pipeline (#35 step 6): the laws check only that alpha is within [0, 1].

An image gains its pixel aspect, an exact rational, 1/1 by default, part of its hash (section 13; #35 step 22).

## 4. Subpixel geometry and exact coverage

**Decision.** Every coordinate is a whole number of subpixel units, 4096 per pixel side. Pixel `(i, j)` covers the half-open square `[4096 i, 4096 (i + 1)) × [4096 j, 4096 (j + 1))`. A pixel's value is the **exact** area of it a shape covers: an integer from 0 to 4096² = 2²⁴, converted to light intensity as exactly `coverage / 2²⁴`, which a 32-bit float represents without rounding.

**Why.** Antialiasing with no approximation: the reference renderer computes exactly what an ideal box filter would, in integers, so it gives the same bits on every target with no floating-point rounding at all. The one float step, `coverage / 2²⁴`, is exact and never subnormal (its smallest nonzero result, 2⁻²⁴, is a normal number), so no host floating-point mode (flushing subnormals, a rounding mode) can change a bit: `visual-cli` proves it, every visual conformance case rendering its reference hash under a flushing host, and the small ones under every host mode that lets float work run (the shared `fpenv` crate sets them). How far the rendered square is from the ideal, unrounded one is derived in `limitations.md` and measured by #35 step 7.

**Rejected.** Supersampling (an approximation of the area); floating-point edge functions (rounding differs between targets).

**Consequences.** A law every shape box will respect: the values of an image sum exactly to the area of what it draws (checked on the square).

## 5. The visual box contract

**Decision.** A visual box implements `VisualBox`:
- `render(at, context, output)`: renders the instant `at` (section 11) into `output`, overwriting every value; a pure function of the instant, the box's parameters and the output size, and of the context only as its temporal support declares (a `Point` box, the only kind so far, reads none of it); never allocates, frees, locks or blocks;
- `temporal_support()`: what of time the box reads (section 11), `Point` by default;
- `trace(at, context, point)`: optional, what produced a point of the output, reading of the context only what `render` may: nothing declared (the default), the background, or a shape numbered by the box. Exact, computed on the CPU only when a gesture asks, so it costs nothing otherwise, and needing no image: the point carries the size of its image, and is always inside it (`ImageSize::point` builds it, refusing a point outside), so no box has to answer for one.

This first version covers boxes with no image input (generators). Section 13 gives a box typed inputs and the trace through boxes that transform their input (mapping an output point back to input points, zero, one or several; #35 step 26).

**Why.** Interaction with the output (picking, touch screens, interactive pages as a build target) is decided from the first box, since adding it to every box later would be costly.

## 6. The square

**Decision.** `Square` draws a white square on opaque black. Its side is `side / 65 536` of the image height, rounded down to a subpixel unit; it is vertically centered (its top edge rounded down). Its left edge sweeps from the left edge of the image, at the start of each cycle, towards the position where its right edge meets the right edge of the image, then jumps back; a cycle lasts an exact fraction of a second. For image `n` at rate `p / q` and a cycle of `a / b` seconds, with `W` and `H` the image width and height and `s` the side, all in subpixel units:

- elapsed cycles: `n q b / (p a)`, of which only the remainder `r = n q b mod p a` matters;
- left edge: `⌊r × max(W − s, 0) / (p a)⌋`;
- top edge: `⌊(H − s) / 2⌋`.

At any instant `N / D` seconds (section 11), the same with `N b` in place of `n q b` and `D a` in place of `p a`: image `n` is the instant `n q / p`, and reducing it divides both by the same number, which leaves the left edge unchanged.

Within a cycle the left edge advances by `⌊max(W − s, 0) × q b / (p a)⌋` subpixel units or one more from one image to the next; it never reaches `W − s`, since `r < p a`: the last image of a cycle stops short of it, and the next cycle starts again at the left edge. A square wider than the image does not move and is clipped on the right. Its trace answers shape 0 inside the square (edges half-open, like pixels) and the background elsewhere.

**Why.** The smallest shape that tests everything: exact coverage at every subpixel position, exact time, random access. It will follow the phase of an audio oscillator through the layer above both libraries (#35 step 3).

## 7. Structure and laws, as for sound

**Decision.** The visual library is split like the audio library: `visual-core` (the contract, images, exact time, the reference renderer), `visual-boxes` (the boxes), `visual-hash` (the image hash), `visual-host` (the safe square a host shows, which a C interface forwards to) and `visual-testkit` (the laws). Every visual box passes the **visual box laws** of `visual-testkit` at every image rate, size and index of the shared visual test matrix (`conformance/visual/test-matrix.json`), then at the random cases `RANDOM_CASES` counts (in `visual-testkit`'s laws), from a fixed seed (a rate of any terms, a size up to 64 pixels a side, two to eight indices, their edges often, a shutter and an instant, the instant rendered under the drawn shutter as in the live context), so that a box right only at the values of the matrix is caught: determinism (two fresh instances give the same bits), history (an instance that rendered the images before one gives the bits a fresh instance renders alone there), random access (an instance that rendered the other images first, in reverse order or jumping between both ends of the matrix, each twice in a row, gives the same bits), size change (an instance that rendered every other size of the matrix first gives the same bits, and traces the points of every size the same way), overwrite (rendering overwrites every value), finite values (no NaN or infinity, no subnormal value and no -0, alpha within [0, 1]), no heap operation while rendering (in every pass), a pure trace, the temporal support (an image's instant renders and traces alike under every shutter of the matrix and at another of its rates, the box rendering its instant alone, section 11), and any instant (instants on no image grid, to the largest terms, render and trace as an image's do). The matrix also holds those shutters and instants. Each law is proven to catch a box that breaks it, and each dimension of the matrix to matter (a box broken only at its last rate, width or height is caught), as the random cases are (a box broken only at a rate, a size or an index the matrix does not hold is caught). Every box calls the laws in its own tests: a convention, reviewed, until the registry of section 15 lists the visual boxes, as the audio boxes' does (#35 step 23).

**The matrix's file.** `conformance/visual/test-matrix.json` is one JSON object of exactly five keys, each a list: `image_rates`, `image_sizes` and `shutters`, pairs of integers (numerator then denominator, or width then height); `image_indices`, the image indices; `instants`, pairs of a numerator and a denominator. An integer whose type is wider than 32 bits (an image index, an instant's numerator) is a decimal string, with no sign and no leading zero, so that no reader rounds it past 2^53; every other integer is a JSON number. Its readers are `visual-testkit`'s test `matches_the_shared_json_matrix` and `@poyetik/visual-wasm`'s `ts/testing/visual-matrix.ts`, each refusing a key it does not read. Both refuse every document of the refusals below, each given with the TypeScript reader's reason: a key other than the five or one missing; a number written otherwise than as a decimal integer (`1e0`, `1.0`, `-0`, `-1`); a wide integer written otherwise than as a decimal string, or past its bound (2^64 − 1 for an index, 2^96 − 1 for a numerator); another integer past 2^32 − 1 or written as a string; a rate with a term of 0; a size with a side outside 1 to 16 384; a shutter outside 0 to 1; an instant over 0; a pair of another length; a key that is no list. The Rust reader holds the file equal to the matrix's constants, so it refuses every document that does not parse to them; its test `refuses_every_document_of_the_shared_refusal_corpus` reads the same corpus.

**The matrix's refusals**, the one corpus both readers' tests read (the first block of `json` after this line):

```json
{
  "refusals": [
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]], \"durations\": []}",
      "reason": "test-matrix.json: keys durations, image_indices, image_rates, image_sizes, instants, shutters, not exactly image_indices, image_rates, image_sizes, instants, shutters"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: keys image_indices, image_rates, image_sizes, instants, not exactly image_indices, image_rates, image_sizes, instants, shutters"
    },
    {
      "text": "[]",
      "reason": "test-matrix.json is not a JSON object"
    },
    {
      "text": "{\"image_rates\": [[60, 1e0]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: the number 1e0 is not written as a decimal integer"
    },
    {
      "text": "{\"image_rates\": [[60, 1.0]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: the number 1.0 is not written as a decimal integer"
    },
    {
      "text": "{\"image_rates\": [[60, -0]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: the number -0 is not written as a decimal integer"
    },
    {
      "text": "{\"image_rates\": [[60, -1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: the number -1 is not written as a decimal integer"
    },
    {
      "text": "{\"image_rates\": [[60, 60e0]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: the number 60e0 is not written as a decimal integer"
    },
    {
      "text": "{\"image_rates\": [[60, 1E1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: the number 1E1 is not written as a decimal integer"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [7], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_indices[0] is not a decimal string"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"-1\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_indices[0] is not a decimal string"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"+1\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_indices[0] is not a decimal string"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"01\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_indices[0] is not a decimal string"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"1.5\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_indices[0] is not a decimal string"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"1e3\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_indices[0] is not a decimal string"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\" 1\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_indices[0] is not a decimal string"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_indices[0] is not a decimal string"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551616\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_indices[0] is above 18446744073709551615"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950336\", 1]]}",
      "reason": "test-matrix.json: instants[0][0] is above 79228162514264337593543950335"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 4294967296]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_sizes[0][1] is not a 32-bit unsigned integer"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, \"3\"]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_sizes[0][1] is not a 32-bit unsigned integer"
    },
    {
      "text": "{\"image_rates\": [[0, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_rates[0] has a term of 0"
    },
    {
      "text": "{\"image_rates\": [[60, 0]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_rates[0] has a term of 0"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[0, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_sizes[0] has a side outside 1 to 16384"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[16385, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_sizes[0] has a side outside 1 to 16384"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 0]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: shutters[0] is no share from 0 to 1"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[3, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: shutters[0] is no share from 0 to 1"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"1\", 0]]}",
      "reason": "test-matrix.json: instants[0] has a denominator of 0"
    },
    {
      "text": "{\"image_rates\": [[60]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": [[1, 2]], \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: image_rates[0] is not a pair"
    },
    {
      "text": "{\"image_rates\": [[60, 1]], \"image_sizes\": [[2, 3]], \"image_indices\": [\"18446744073709551615\"], \"shutters\": {}, \"instants\": [[\"79228162514264337593543950335\", 4294967295]]}",
      "reason": "test-matrix.json: shutters is not a list"
    }
  ]
}
```

**Why.** Every box is held to the same bar, and a law that cannot fail proves nothing.

## 8. The exact CPU reference renderer

**Decision.** The visual library's core is `no_std` and forbids `unsafe`, like the audio library's: it cannot reach the OS, the clock, threads or the GPU, and it builds for every portability target (`cargo xtask check`), a microcontroller included. It renders sequences of images exactly (`render_sequence`); every other renderer, the GPU one included, is measured against it.

**Why.** The proof tiers of visuals: the CPU reference and the logic are exact, the same bits on every target; a GPU renderer either gives the reference's bits or is measured within a derived threshold of it. The square's GPU renderer (`visual-gpu`, wgpu natively, one WGSL shader) gives them exactly: the CPU places the square (`Square::placement`, 32-bit edges), the shader computes each coverage in 32-bit integers and converts it without rounding, and its tests compare every value's bits with the CPU reference at every point of the visual test matrix, at random squares and in bands of any height (an image larger than the GPU's buffers is rendered band by band); CI renders them on a software GPU (lavapipe). It lives in a Cargo workspace of its own: wgpu's tree turns on features of crates the engine shares, which one workspace would unify into the engine's builds (`crates/visual-gpu/Cargo.toml`).

## 9. Display encoding

**Decision.** An image is shown through its display encoding: 8-bit sRGB, straight alpha, four bytes a pixel (red, green, blue, alpha) in the image's order, the layout of a canvas's `ImageData` and of 8-bit image files (`visual_core::DisplayImage`). Each pixel's alpha is rounded linearly to the nearest of the 256 codes `k / 255`; a pixel whose alpha rounds to 0 is transparent black; otherwise each color is taken over alpha (undoing the premultiplication) as its straight value, the largest 32-bit float at or below the real quotient `color / alpha` (never a rounded division), encoded by the sRGB transfer function of IEC 61966-2-1 (`12.92 v` up to 0.003 130 8, `1.055 v^(1/2.4) − 0.055` above), and rounded to the nearest code, a tie to the higher; a value at or below 0 gives 0, at or above 1 gives 255. The real quotient itself is never encoded: when it falls between a threshold and the float below it, it would take one code more than its float (`encodes_the_float_below_the_quotient_not_the_quotient_itself`, `visual-core`); an infinite alpha takes every finite color to 0 and an infinite one to 255. A value that is not a number reaches no threshold: a NaN alpha gives a transparent black pixel, whatever its colors, and a NaN color over an alpha above 0 the code 0 (the display corpus pins both, in every channel). An implementation needs nothing more than 64-bit floats to follow it: the code is the count of thresholds `t` with `t × alpha` at most the color, each product exact in binary64. The encoding lives in the visual library, never in each page or player, and is exact: each code is found by comparing the value with 255 thresholds (`SRGB8_THRESHOLDS`, `ALPHA8_THRESHOLDS`), the smallest 32-bit float reaching each code, computed in exact rational arithmetic and proven entry by entry by the tests (the float itself, and the one below it), so that no power function, whose rounding differs between targets, is evaluated; and no division is rounded: the thresholds being floats, one is at or below the straight value exactly when `t × alpha` is at most the color, a product two 32-bit floats make exactly in 64 bits (`straight8`; proven against an oracle that finds the float below the quotient first, then encodes it in rationals, `encodes_a_color_over_alpha_as_the_code_of_the_float_below_the_quotient`), which a GPU, whose division WGSL lets err by 2.5 units in the last place and which has no 64-bit floats, computes in 32-bit integers to the same codes. A page reads the module's display image in place: no copy of an image per image drawn. A GPU path does the same encoding and is proven equal to it: natively through wgpu on the thresholds, special values and random bits, and in browsers through WebGPU on the square shown and on the display corpus, every path of the encoding (Chromium must run both on its GPU, a software one in CI; the other engines run them there when they have one; Safari itself is not tested yet, roadmap #18 step 5, on real phones), the encoded pixels copied into a canvas configured `rgba8unorm`, opaque. A WebGPU canvas takes only opaque or premultiplied pixels, never straight alpha: an image with transparency shown on the GPU will need its encoding premultiplied for it, decided with the alpha of the color pipeline, roadmap #35 step 17 (the square is opaque, and the playground draws opaque images only on the GPU).

**Why.** A screen, a canvas and an 8-bit file take sRGB with straight alpha, while blending and filtering need linear light (section 3): the conversion happens once, at the very end, the same everywhere, for an opaque image; a translucent one is composited by the browser in its encoded values (`limitations.md`, "Translucent images composited in sRGB values"), until roadmap #35 step 17 decides how. Written once in the library, it is specified, exact and tested once, and every page, native player and export is given the same bytes for the same image; a page shows them resampled by the browser when its canvas is scaled on screen, unresampled from roadmap #35 step 18 (`limitations.md`).

**Proven across targets.** The display corpus (`conformance/visual/display.json`) holds pixels (as many as `visual-cli check` prints) chosen to reach every path of the encoding and every entry of its tables: every sRGB threshold and the floats on either side of it, opaque; every alpha threshold and its neighbors, each with the float nearest its product with a sRGB threshold and that float's two neighbors, which bracket the exact product and straddle the code that rounds there; a value in each bucket of the codes, as an opaque color and as an alpha; colors exactly at each threshold's product over alphas that are powers of two, ties on the boundary itself; and the special values (both zeros, subnormals, the smallest normal, infinities, NaNs, negatives, above 1) in each channel, last. Each pixel's line holds its values' bits and the bytes the native encoding gives them; `visual-cli bless` writes it and `visual-cli check` requires it unchanged, byte for byte, so that it changes only through that command, in a commit that says why. Every reader takes it only in the form bless writes, line for line, this layout exactly: the line `{`, the line `  "pixels": [`, then one line per pixel, four spaces, `[`, five strings of eight lowercase hexadecimal digits separated by `, ` (the bits of its red, green, blue and alpha values, then its four display bytes, red first, as one big-endian 32-bit word), `]`, and a comma on every line but the last; then the lines `  ]` and `}`, every line ending in `\n`, the last included. The writer (`visual-cli`'s `display_text`) and every reader (`visual-gpu`'s tests, `@poyetik/visual-wasm/testing/display-corpus`) follow this paragraph. Every target encodes the same values to the same bytes, every pixel: natively (`visual-cli check`), under every host floating-point mode that lets float work run (`visual-cli`'s host-mode tests), in WebAssembly (`visual_encode_values`, `visual_encode`; `VisualDriver.encode`, in `@poyetik/visual-wasm`'s conformance tests), on a GPU natively through wgpu (`visual-gpu`'s tests) and on the browsers' GPUs through WebGPU (the playground's end-to-end tests).

## 10. Not yet

What the first version of the visual library does not have, each deferred to the step that brings it (`spec/limitations.md` lists what it costs meanwhile):

- **Algorithm versions and a spent record** (the visual counterpart of `engine-design.md`, decision 29): a visual box has no algorithm version, and `visual-cli bless` rewrites `conformance/visual/references.json` from the current renders. A reference changes only through that command, in a commit that says why; refusing a changed bit at an unchanged version is section 15's (#35 step 24), before a visual patch format can save one.
- **A registry of the visual boxes**, through which every box is held to the laws, as the audio boxes' is: until then each box calls the laws in its own tests (section 15; #35 step 23).
- **Measurements beyond exactness** (aliasing of moving edges, temporal aliasing (strobing) under point sampling, flicker, the banding of the 8-bit display encoding; #35 step 7) and **benchmarks** per visual box (#35 step 12): today's count the square's render, its hash and its display encoding in WebAssembly, and time the GPU's render (`spec/benchmarks.md`, "Visual library").
- **Display encodings beyond 8-bit straight sRGB**: no dithering, so a smooth gradient bands at 8 bits; no 10- or 12-bit or wide-gamut encoding; no premultiplied display output for a WebGPU canvas, which takes premultiplied alpha (shown opaque only meanwhile; how is decided by #35 step 17). All of them are #35 step 19, each exact on every target and in the display corpus.
- **No promise of a stable interface** before 1.0: the error types and enums of the visual library may gain variants; section 15 says how each says so.
- **Sections 11 to 18**, decided before their code: each names, in its **Status.**, the step that builds it; section 11 is built in part (its status says which).

---

## 11. Time: instants, the shutter and live time

**Decision.** A visual box renders an **instant**, an exact rational number of seconds, not an image index: `render(at, …)`. The image rate is not the box's: it lives in the **render context**, which belongs to an output, or to a region of a patch that runs at its own rate (section 12), and which the box is given with the instant; so one box serves contexts of different rates. Image `n` of a context at rate `p / q` is the instant `n × q / p`, as section 2 says.

The context also carries a **shutter**, the share `s` of the image period over which an image integrates, an exact rational in [0, 1]; image `n` then shows the average of what the boxes show over `[t, t + s × period)`. It is configurable per output: 0 (point sampling, section 2) by default for live work, ½ as the editing and offline preset. Each box declares its **temporal support**:
- **point** (the default): it renders an instant only; given an open shutter, every entry that renders in a context it is given refuses such a box, with its cause, before any image, through one check (`RenderContext::admits`: a sequence, its hash, the GPU renderer), rather than drop the blur unsaid; an entry that renders only in a live context (a host's view, a visual case's hash and export) is given no shutter, so it has nothing to refuse, by its type; the box's own `render`, which every entry calls, checks nothing and reads neither the shutter nor the rate;
- **exact interval**: it integrates over the interval exactly; claimed for a box only once shown on its subpixel grid (the square's edges move in subpixel steps, section 6, so its coverage is piecewise constant in time and its integral over the shutter rational: a sum of floors, to be computed in closed form, a floor sum in the manner of Euclid's algorithm, with a stated bound on its cost, and shown before it is claimed, #35 step 30);
- **sampled**: `K` sub-instants at the exact offsets `t + (k + ½) × s × period / K`, `k` from 0 to `K − 1`, averaged in linear light in a fixed order with a fixed summation, so that the result is the same bits everywhere; `K` is part of the box's proof tier, and shown.

**Domains.** An instant is a reduced fraction `a / b` of seconds, non-negative, its denominator `b` from 1 to 2³² − 1 and its numerator `a` below 2⁹⁶ (`Instant::NUMERATOR_BOUND`); a shutter is a reduced fraction `a / b` of the image period, `b` from 1 to 2³² − 1 and `a` from 0 to `b`. Every other pair is refused, and named: a fraction not reduced, a denominator of 0, an instant's numerator at 2⁹⁶ or above, a shutter above 1. The bounds are derived: an image index below 2⁶⁴ times a rate's denominator below 2³² stays below 2⁹⁶, so every image of every rate is an instant; and 2⁹⁶ × 2³² = 2¹²⁸, so a product of an instant's numerator with a 32-bit term fits a 128-bit integer. Time counts from 0, as the audio library's own count does (`engine-design.md`, decision 4): an instant before 0 is not represented, a decision left to the step that needs one. A second reader of instants and shutters (the C interface, #35 step 15) is held to these refusals by shared vectors, which land with it.

**Outside the domains.** Under an open shutter `s = a / b`, the end of image `n`'s interval at rate `p / q`, `(n + s) × q / p`, is `q × (n b + a) / (p b)`: its denominator reaches `p b`, below 2⁶⁴, so past an instant's 32 bits (at rate (2³² − 1) / (2³² − 2) under the shutter 1/3, the end of image 0 has the reduced denominator 3 × (2³² − 1)), and its numerator stays below 2¹²⁸; a sampled box's sub-instants reach the denominator 2 × `K` × `p b`. These widths are those of the interval as this section defines it, opening at the image's instant; #35 step 30, which builds the interval supports and sets the shutter's phase per output (centred by default, which this section does not state before that code exists, and which doubles the end's denominator), states them again for its phase, and decides whether the context is bounded or the supports take a wider time.

**What renders closed meanwhile.** Every render is closed until an output exposes the shutter (#35 step 30): the ½ preset is applied by no tool yet, offline ones included (`visual-cli` renders a case closed), and a point box refuses it. A visual case has no shutter field and renders closed; adding one changes the case format, with that step, and a case that names a shutter is refused as any unknown field is (`conformance/visual/invalid/cases/shutter-field.json`). The image hash's version 1 records no shutter (`spec/image-hash.md`): every sequence it hashes is closed; whether the shutter enters its header is decided with its next version (#35 step 22).

**Musical time at an instant.** A box that reads the time map (`engine-design.md`, decision 17; #37) reads it where the rule of conversions at the control boundary (`engine-design.md`, decision 19) places its instant: the nearest sample of the time map's own rate, a tie to the later, so that every reader of an instant reads the same position, with or without the audio library (#37 step 3).

Time is the host's in live work and exact offline: a live host maps its clock to instants and **logs the instant of every image it shows and of every event it applies** (section 17), so that an offline render of a live session gives the same images, bit for bit; offline, instants come from the timeline alone. The log holds the images of an output's grid only, as runs of image indices: logging an image an event triggers at an instant off every grid is #35 step 25.

**Why.**
- An instant serves every rate at once, and the audio library's seek law (`engine-design.md`, decision 24) is stated in time, not in blocks.
- A shutter in the context, not in each box, keeps every box under one exposure, and lets one patch render sharp for a live show and blurred for a film.
- Exact integration where it exists keeps the project's exactness; sampled integration keeps determinism where it does not.
- Logging live instants is what makes a show replayable: the host's clock drifts, the log does not.

**Rejected.** A rate held by each box (two outputs at two rates would need two boxes). Floating-point instants (section 2). Blur as a post-process from velocity buffers: approximate, and different per GPU.

**Laws.** At shutter 0, every box gives its point bits; under a shutter above 0, every entry that renders in a context refuses a point box alike, the GPU renderer as the CPU sequence, with the same error; a sampled box gives the same bits on every target; two renders of one instant give the same bits, at every rate of the test matrix.

**Status.** Built in part by #35 step 21: the instant, the render context and its shutter, each box's declared temporal support (a point for every box so far) and the refusal of a point box under an open shutter at every entry that renders in a context, through its one check; the square, its laws and `visual-gpu`'s call move in one step, the corpus keeping its format and its references, none blessed again, which proves that the move changes no bit; the host's log of the images shown, each under the setup that rendered it (`visual-host`'s `ShownLog`), as runs of consecutive images, a held image logged once, with a gap counted where it could not log (its memory refused, or an image named a setup it does not hold), and the law that replays a live session from it bit for bit. Every output still renders with its shutter closed. The interval supports (exact and sampled), the shutter configurable per output with its ½ editing and offline preset, and an instant wide enough to hold a sampled box's sub-instants (an `Instant`'s denominator is 32 bits, and a sub-instant's can reach 2 × `K` × the shutter's denominator × the rate's numerator): #35 step 30, built after step 28. The C interface, the drivers and the page call the log with the events, #35 step 15 (section 17).

## 12. Rates and pull

**Decision.**
- **Rates.** Each output has its rate; inside a patch a region may run at its own rate. A value crossing from one rate to another goes through an explicit **rate boundary**, which **holds** the image at or before the instant asked. Blending two images across a boundary is a box, written as any other, not a mode of the boundary.
- **Pull.** Computation is pulled: each output asks for the instant it needs, each box computes when an output (through the graph) asks for it, at most once per instant and parameter state, and nothing computes for an output that no one shows. One scheduler: an output's demand is triggered by its own clock (the default) or by an **event** (a camera's image arriving, a trigger, a metronome), which gives what a push would without a second scheduler; several outputs may share an event, and any point of the graph can be made an output. An event-triggered demand asks for the event's own instant, which a live session logs (section 11), so that a replay pulls the same instants.
- **Display.** A display shows, at each of its refreshes, the image whose instant the host's time map gives for that refresh; a missed refresh skips an image, it never slows time.
- **The cache.** Results are cached by box, instant, parameter version and output size, within a memory budget (section 16); a cached result equals a fresh render, bit for bit, whatever the budget.
- Live inputs (a camera, a network stream) enter as sources whose images carry their instants; a pull takes the image at or before the instant asked, the same hold.

**Why.** Random access and seeking need pull: a pushed graph cannot be asked an arbitrary instant. Caching by instant is what lets two outputs at different rates share work. Triggering by events covers what pushing was for (a device that drives its own pace, a camera's arrivals) inside the one model.

**Rejected.** Push as a second mode, with its equality to pull proven: two schedulers, and two sets of bugs. Push for live and pull for offline: two semantics.

**Laws.** A cached result equals a fresh render; a boundary holds exactly the image at or before the instant; an event-triggered output's images equal those of a clock-triggered one asked the same instants.

**Status.** Built by #35 step 25.

## 13. Cable types, inputs, the trace and units

**Decision.**
- **Cable types**, a closed first set, each with its exact or measured tier: **image** (section 3, with its **pixel aspect**, an exact rational, 1/1 by default, read by any box that cares about geometry and part of the image hash), **path** (vector paths of lines and quadratic and cubic Béziers, open or closed, their control points in subpixel units, section 4, with a fill or stroke tag; exact), **channels** (a fixed-length vector of 8- or 16-bit values with a declared layout, as DMX universes and fixture parameters hold), **values** (scalars and vectors with a unit) and **events** (timestamped values at an instant). A cable connects only equal types; a conversion is a box. Buffers and textures are not cable types: they are a GPU renderer's resources (section 16).
- **Inputs.** A box declares its inputs' types and whether it reads each at its own instant only or at others too (a delay, a feedback, a time effect); an input read at another instant is pulled at that instant (section 12), and one at another rate through a rate boundary. A box reads an input of another size through a sampling rule that is its parameter: nearest or box filter over subpixel areas (exact), or bilinear (measured).
- **The trace through boxes.** A box with inputs answers `trace(at, point)` with the first that applies of: **through** (the point shows input `i` at a point mapped back exactly; a transform maps through its inverse; both points carry their image's size; a point mapped outside its input answers the next case instead), **own** (a shape the box drew, as a generator's trace), **blend** (several inputs contribute, with exact rational weights in a fixed order, at most a declared number of them) or **none** (nothing traceable). Computed on the CPU, exactly, only when asked. A picking query follows `through` and `blend` back to the generators and returns the chain of boxes and points.
- **Units.** A scalar value carries its unit (none, seconds, hertz, degrees, pixels, subpixel units; others as targets need them); conversions are exact where rational, and a cable or a parameter link refuses a unit mismatch as it refuses a type mismatch.

**Why.** Open types begin as a closed set, each proven; adding one later is additive. Keeping buffers off cables leaves where a value lives to the engine, so that a CPU and a GPU path give the same patch. Declaring the instants a box reads is what lets the scheduler pull exactly what is needed, and checkpoints (section 14) know what to keep. Interaction (section 17) needs a gesture mapped back through the render chain, exactly, and the trace is that mapping.

**Rejected.** Untyped cables checked at run time (a wrong connection fails in a show). Inputs pushed into a box's state before it renders (random access breaks). Picking by reading an identifier buffer back from the GPU as the reference (approximate at edges, an image late, different per GPU; allowed later as an accelerator checked against the CPU's trace).

**Laws.** A box never changes its inputs' bits; a chain of boxes rendered in any order gives the same bits; a point traced `through` an input and traced again in that input gives the shape of the composed chain.

**Status.** The pixel aspect, a change of the image hash with its format version: #35 step 22. Paths, channels, values and events, inputs, sampling rules, the trace through boxes and units: #35 step 26.

## 14. State, random access, live edits and latency

**Decision.**
- **State.** A box is stateless by default: its image is a pure function of its instant, inputs and parameters. A box whose image depends on its past (a feedback, particles, a simulation) declares itself stateful, with a state version and a maximum state size, as the audio library's boxes do (`engine-design.md`, decision 14); it saves and restores its state in a canonical binary form (little-endian, floats by their bits), and advances one image of its context's rate at a time (an output's, or its region's), never by a free instant. An instant off its grid reaches it as a rate boundary's hold does (section 12): the image of its grid at or before that instant, so that a stateful box is asked only the instants of its grid, and the law of any instant (section 7) holds the stateless boxes. A feedback is a one-image delay on that grid.
- **Random access.** Rendering any image directly gives the bits of rendering every image from the start up to it (the seek law, `engine-design.md`, decision 24). A stateless box meets it by construction; a stateful box through **checkpoints**, saved states every `C` images of its grid (`C` a host parameter with a default, its value per box chosen by measuring seek time against checkpoint memory): an image is rendered from the checkpoint at or before it, stepping in order to it. Checkpoints are made while rendering and kept within a budget, counted with the GPU memory when held on the GPU (section 16), and evicted by distance from the playhead.
- **Live edits.** An edit of a patch while it shows is an event at an instant (so an offline render with the same edits gives the same images); the new plan is built off the rendering thread, its GPU pipelines included, and the old one keeps showing until it is ready, so that no image is black or half built; state moves by box identity (the same identity and type keep their state, migrated across state versions; a new box starts fresh); a changed parameter takes effect at the edit's instant, or ramps over a declared duration where the parameter allows it; an optional crossfade mixes both plans in linear light with exact rational weights. A plan whose pipelines miss their bound is refused with its cause, the old one still showing.
- **Latency** is stated per output: the time its render takes, plus its sink's own queue; an output renders ahead by a fixed number of images, a host parameter, one by default.

**Why.** A stateless box keeps random access for free; making state a declaration tells the engine exactly which boxes need checkpoints. Live patching must never show a black or half-built image; moving state by identity is what the audio library already proved (`engine-design.md`, decision 15).

**Rejected.** Hidden state in any box (random access would need a replay from the start). Rebuilding with a gap. State moved by position.

**Laws.** Over every stateful box and random patches: a seek to any image, from any rendered history, equals the straight render, and the checkpoint encoding round-trips bit for bit.

**Status.** State and random access: #35 step 8. Live edits and latency: #35 step 27.

## 15. Versions, the registry and interface stability

**Decision.**
- **Versions** (`engine-design.md`, decision 29, applied to visual boxes). Every visual box type carries an **algorithm version**: any change that can change a bit of its output, at any instant, input and parameter it accepts, takes a new one. A patch keeps its versions, and moving to a newer one is an explicit migration. Engine-level bit changes take a **visual render rules version** (the display encoding, the sampling rules, the rate boundaries, the shutter's integration). Each box type has a **fingerprint** per version: the SHA-256 of its images over a fixed battery (the visual test matrix's rates, sizes and instants, the laws' parameter sets, and seeded inputs). `visual-cli bless` refuses a changed reference at an unchanged version, a version going down, and a changed fingerprint at a spent version, and a spent record holds every version `main` has carried. **GPU renderers are versioned with their box**: an exact-tier box's GPU renderer has the CPU reference's bits by law; a measured-tier one has its own fingerprint per GPU class, and its threshold is part of its version.
- **The registry.** One registry lists every visual box type: its name, its algorithm version, stateless or stateful with its state version, its inputs' types, its proof tier, its temporal support and its GPU renderer, if any. The visual box laws run over the registry, never by a box's own call; a box missing from it cannot be used in a patch, and a gate checks that every type implementing the visual box contract is registered.
- **Stability.** Before 1.0, a public enum or error type is `#[non_exhaustive]` where adding a variant must not break a caller, and exhaustive where a new variant must break every match (the color encoding, section 3; the closed sets of causes a GPU process logs); each such choice is written beside the type. From 1.0, semantic versioning applies to the visual library as to the audio library; the patch format's visual part has its own version and migrations, as the audio part's does.

**Why.** A visual patch format can save a box only when a saved patch can name the bits it expects: this lands before that format does. A registry makes skipping the laws impossible, where today each box calls them by a reviewed convention (section 7). Deciding each type's openness once, with its reason, prevents a variant added in a hurry from breaking every caller.

**Rejected.** Versions kept by convention; laws called by each box's own tests only.

**Status.** The registry: #35 step 23. Versions and the refusing bless: #35 step 24. The stability rule holds now in `visual-core`, `visual-boxes`, `visual-hash`, `visual-host` and `visual-gpu`, whose lints require each public enum or struct to be `#[non_exhaustive]` or to carry its reason for being closed, and in `visual-core` each open enum also says why beside it; `visual-testkit` and `visual-cli`, the library's tools, are held to it when their types become an interface others build on.

## 16. GPU renderers and memory

**Decision.**
- **A box's GPU renderer** (`GpuBox`) renders one box's images on a device its host gives it, never one of its own: opening it on a device is its only constructor outside tests and benchmarks. The display encoding (section 9) is a renderer of its own (`DisplayEncoder`), shared by every output on a device, since it depends on no box. The square's renderer becomes the square's `GpuBox`, and `GpuSquare` goes (a breaking change, in a minor version while 0.x).
- **One error type per function**, each naming exactly what can happen there: opening (`OpenError`: limits the device refuses, a pipeline refused by validation, a lost device), rendering (`RenderError`: a lost device, the budget refused, the box's own refusal, such as a size it cannot draw, or a render context that does not admit the box, refused before any GPU work through the CPU's own check, section 11), encoding (`EncodeError`: a lost device, the budget refused); a caller's `match` then covers exactly what can happen, and a cause added to one function widens no other.
- **Kept resources.** A renderer declares its resources (its buffers and pipelines), makes them once for an image size and keeps them from one image to the next. A steady image creates nothing on the GPU and allocates nothing of the renderer's own on the CPU: what the GPU interface itself allocates for the work (its command encoder, its submission, its mapping's callback) is measured per image by a probe doing only that work, on the same device in the same run, and the renderer is held at that floor's maximum, which catches a single allocation of its own per image.
- **Values reach the GPU in one write per band**, with no allocation: a cast of the image's own slice, or a copy into a kept staging slot, the choice made by measuring one against the other. An image larger than a buffer the GPU allows is drawn in bands, each the same pixels as the whole image would hold.
- **Memory.** Every resource is counted in the process's GPU memory budget; an image that cannot be prepared for want of memory is refused with its cause (section 18). The pull cache (section 12) is counted the same way and evicts by age, any budget giving the same bits. A box with an interval temporal support (section 11) declares its accumulation slot.
- **Recovery.** After a lost device, a renderer's resources are made again on the new device, from what the CPU holds, ahead of its next image rather than inside it, so that the first image after the loss only draws. When the GPU path ends, the box renders on the CPU reference into the output's own image: no CPU image is kept ready on the side.

**Why.** A renderer that makes its buffers for every image pays for them at every image. Counting every resource is what lets a process refuse what it cannot hold, rather than fail on the GPU. A renderer that makes its own device cannot share a budget, and the display encoding outlives any one box.

**Rejected.** Renderers allocating freely, with a global estimate: no refusal path to test. A CPU copy of every image kept ready for a fallback: twice the memory for a rare event. One error type for every function: a caller cannot tell what can happen where.

**Open, to be measured.** Whether what the GPU interface allocates per image ever costs an image under load (its tail latency). If a measure shows that it does, a command path allocated ahead becomes a step of its own.

**Status.** #35 step 28. Already, by #35 step 21, `GpuSquare` renders in the render context it is given and refuses what that context does not admit through the CPU's check, before any GPU work (`GpuError::Visual`), held to the CPU sequence by a law in every context of the test matrix.

## 17. Interaction

**Decision.**
- An output that is shown may be an **input source**: it gives events (pointer down, move, up and cancel with a pointer identity, wheel, pen pressure and tilt, keys for the boxes that ask for them) as an events cable.
- Each event carries the instant of **the image shown** when it happened, the image the user saw (not an image rendered ahead and not yet shown), and takes effect at the first instant not yet started; every live event is logged with both instants, so that an offline render of the log gives the same images.
- An event's position is exact, in the output's subpixel units (section 4), the device scale and pixel aspect applied by the host at the boundary, and rounded there once, to the nearest unit, a tie to the even one; a position outside the image is kept and flagged. A position that is not a finite number, or so far from the image (beyond 2³¹ pixels from its corner) that its subpixel units could no longer be exact, is refused at the boundary.
- **Picking** follows the trace (section 13) at the image shown, back to the generators; an interactive element (a handle, a slider's thumb) answers with its identity; in a `blend`, the caller chooses the input, by default the heaviest weight, ties in input order.
- **Pointer capture** belongs to the output, and is logged; an element's value, and its hover and pressed states, are the state of the box that draws it (section 14), folded from the events applied up to an instant, saved, restored and replayed with it.
- The latency from an event to the image showing its effect is bounded per output (the time to the next instant not yet started, the render ahead and the sink's queue) and measured on each target against a criterion written before the measure; rendering ahead again on an input is an option, offered only if measured worth its cost.

**Why.** Mapping a gesture to the image the user saw is what makes a click land where it was aimed while the image moves. Exact positions make picking and replay the same on every target and density. Interaction state as box state needs no separate layer that a replay or an export could miss.

**Rejected.** An event applied to whatever image renders when it arrives (it lands differently under load, and no replay reproduces it). Positions carried as floats in CSS pixels. Widget state held by the host outside the patch.

**Laws.** For every box with a trace, picking a point a known generator drew returns that generator and its point, over the box's parameter domain.

Focus, keyboard navigation, text entry and the accessibility tree are the interface runtime's, which consumes these events. Camera navigation and three-dimensional handles come with the scene: a camera is a value a box produces from events, never stored in the shared document; 3D picking runs on the CPU at the scene's numeric tier (exact where integer, measured where float); a handle is an element with an identity.

**Status.** #35 step 15 builds the events, positions, picking, capture and their state, and has the C interface, the drivers and the page log each image shown and each event with its instant, through the host's log of the images shown that #35 step 21 builds (section 11); the scene's navigation, #35 step 16.

## 18. Faults

**Decision.**
- **What an output shows when an image cannot be made**, whatever the cause (memory, a device being recovered, a refused pipeline, a failed box): its **last image** (the default) or **nothing** (transparent black), as its host sets per output; never a partial image, never a placeholder put on a live output. Its status names the fault, the instant its run began and how many images it has cost.
- **A lost device.** While it is recovered, each output follows the rule above; the first image after it is the plan's image at the first instant not yet started: a stateless box renders it directly, a stateful one rebuilds its GPU state from its checkpoint or its saved state, never from what the lost device held. When the GPU path ends, the box renders on the CPU reference (section 16): an exact-tier box gives the same bits, and the output says it is on the CPU; a measured-tier box gives an image within its measured bound, and the output says so; a box with no CPU path follows the rule above, its cause `ended`. A CPU render too slow for the output's rate drops images under the rule above, counted, and never slows the clock.
- **A box's own failure** (its code panics or refuses) stops that box alone until its plan is rebuilt: the outputs that depend on it follow the rule above, every other output keeps drawing its own images, unchanged. It is not a lost device, unless it panicked inside a GPU call on a device whose loss is already reported, which is that loss.
- **A refused pipeline**: when the plan is built, the box fails the build with its cause, and the outputs that depend on it show nothing; during a live edit, the edit is refused with its cause and the old plan keeps showing. A user's shader is checked on the CPU before any GPU call, so that most refusals are the library's own, the same on every target; what only a driver refuses keeps the driver's text, made safe to print on one line.
- **An external input gone** (a camera unplugged, a stream cut): its going and its return are events at instants, logged; meanwhile the input holds its last value (the default) or gives nothing (transparent black for images, nothing for events, the declared rest value for channels), as set per input.
- **The fault log** extends the closed set of a GPU process's causes with the engine's (a failed box, a refused pipeline, an input gone and back, a move to the CPU reference with its tier); each event records the instant, the output and the box; each output counts the images made and, per cause, those not made. A live session's log is part of its record: replaying it gives the same images and the same fault events at the same instants, the device's own faults replayed as their effects, never provoked again.

**Laws**, on fake devices, inputs and clocks: a fault injected at every stage of an image leaves each output with a whole image; the first image after a recovery equals a fresh render of its instant, for a stateful box too; a failed box changes no other output; a refused edit leaves the images as they were; replaying a session's log gives the same images and the same fault events; each cause prints its own line, and untrusted text in it cannot forge a second one.

**Why.** A fault is never a crash, never a partial image, never silent, and never different between a live run and its replay. A frozen image is gentler on stage than black; a preview or a test sets nothing, so that the failure shows.

**Rejected.** A placeholder image on a live output. Retrying a failed box at every image. Falling back to a previous version of a shader that the patch does not name.

**Status.** #35 step 29.
