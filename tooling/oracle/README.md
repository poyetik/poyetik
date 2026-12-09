# oracle

The independent conformance oracle. For every case of `conformance/` and every render format (`binary64`, `binary64-as-binary32`, `binary32`), it rereads the WAV file the native engine wrote (`target/conformance/<case>.<format>.wav`, from `audio-cli export`), recomputes its render hash (`render-hash/2`), checks the signal against its mathematical definition within the error bound of its format and measures its quality against thresholds derived from its expectation and its format (`spec/measurements.md`), sharing no code with the engine: a defect common to the engine and its own checks cannot hide. For every case of `conformance/visual`, it rereads the images `visual-cli export` wrote (`<case>.rgba32f`), row by row so that no file is held whole, checks every value's bits against the square's definition, computed again in exact integers from `spec/visual-design.md`, and recomputes the image hash (`image-hash/1`) against the case's reference. It reads the visual cases as `visual-cli` reads them (`src/visual-inputs.ts`), for its own verdict and for the tests of the visual library's WebAssembly module. It also writes the shared limited-settling vectors (`spec/limited-settling-vectors.json`), its plans of sines through the true-peak limiter that the engine's laws hold the limiter to.

| Path | What |
|---|---|
| `src/format.ts` | The render formats: the precision of each and the width of its samples |
| `src/wav.ts` | Reads a 32- or 64-bit float WAV file: format, rate, channels, sample width, samples, every field checked |
| `src/hash.ts` | The render hash, written again from its specification (`spec/render-hash.md`) |
| `src/image-hash.ts` | The image hash, written again from its specification (`spec/image-hash.md`), computed as the values arrive, in pieces of any size |
| `src/square.ts` | The square as `spec/visual-design.md` defines it, in exact integers: where it stands in each image, and the bits of every value of a row |
| `src/signal.ts` | The expected signals and their error bounds, by render format |
| `src/measure.ts` | The measurements (spectrum, THD+N, THD, SNR, SFDR, aliasing level) and the bounds of a sine, written again from `spec/measurements.md` |
| `src/limited.ts` | Judges a channel rendered through the true-peak limiter (`limited` expectations), with every detector, from its own interpolator held apart from the engine (BS.1770's table as the standard prints it, the windowed ones computed from their definition): silence over the latency, every sample at or below the ceiling of its format, then, from the frame it derives the limiter has settled at (its onset, its fast and slow release, its Hann smoothing; a case it cannot derive refused), the fundamental of a sine fit (the limited sine's amplitude, not a true peak read between samples) and a THD+N within the bounds it derives, the rounding of each render format allowed term by term |
| `src/settling.ts` | Chooses the cases of the shared limited-settling vectors from the test matrix's rates, plans each with `limitedPlan` and writes `spec/limited-settling-vectors.json` (`pnpm settling-vectors`, the only writer of the file), and reads the file back only as it writes it |
| `src/quality.ts` | Measures a channel that must hold a sine and holds every level to its derived bound |
| `src/inputs.ts` | Parses the cases (accepting and refusing the same files as `audio-cli`), the references (a hash per render format) and the expectations |
| `src/visual-inputs.ts` | Parses the visual cases of `conformance/visual` (accepting and refusing the same files as `visual-cli`, the first image's index exact past 2⁵³) |
| `src/files.ts` | Reads a regular file with a size limit, never more than one byte past it, or in order, piece by piece; lists a directory; a failure is named by its error code |
| `src/verdict.ts` | The frame both verdicts print in: the `ok` and `FAIL` lines, each problem with its remedy (the problem cut before its remedy, which stays whole), the line of a corpus that holds no case, the SHA-256 form of the references |
| `src/oracle.ts` | The verdict on the whole corpus, one line per case and render format, each problem with its remedy: the export again for a WAV file missing, unreadable or not of its case's shape (whose hash and signal it then leaves unjudged), the case file or the expectations restored, the references written for a new case, and for a hash or a signal that differs a defect to fix, never a bless; an empty corpus fails; a case file it cannot read, or a case whose expectation does not fit its output stage (a limited channel of a raw case, a protected case whose channels are not one same limited sine, a plan `limited.ts` refuses, an unmeasured channel beside another kind), is one fault of the corpus; an unmeasured case is held to its hashes and to silence over the latency of its output stage only, and through a protected one every sample to the ceiling |
| `src/visual-oracle.ts` | The verdict on the visual corpus, one line per case: the exported file's size, the first value that is not the definition's (by image, row, column and channel), a file that shrank or grew while read, and its image hash against the reference, each problem with its remedy; it reads the references only as visual-cli bless writes them, refusing any other text and references naming no case, so that no corpus is judged empty |
| `src/cli.ts`, `src/bin.ts` | The command-line tool (exit 0, 1 or 2; one `error:` line on failure or misuse; `help` prints the usage; `settling-vectors <test matrix>` prints the limited-settling vectors) |

Its tests and its verdict read what the native side built and wrote: the differential test of `src/visual-inputs.ts` has cargo build `visual-cli` from the current source and runs the binary cargo names, and `pnpm oracle` judges the corpora the two command-line tools exported, which `cargo xtask check` prepares before this package's checks. To prepare them by hand, from the repository root:

```sh
cargo run -p audio-cli -- export conformance target/conformance
cargo run --release -p visual-cli -- export conformance/visual target/visual-conformance
cargo build -p visual-cli
```

The last line builds `visual-cli` unoptimized, the build the differential test asks cargo for, so that the tests find it done instead of building it themselves.

Then, in this folder:

```sh
pnpm oracle   # judge the corpora exported to ../../target/conformance and ../../target/visual-conformance
pnpm check    # types, lint, unit tests at 100% coverage (they build and run visual-cli), then the oracle itself
node src/bin.ts help   # the usage (`visual` is always the visual mode's keyword: an audio corpus in a directory of that name is given as `./visual`)
```
