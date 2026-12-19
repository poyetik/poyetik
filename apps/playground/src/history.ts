/** The most recent samples of a signal, in a fixed-size ring: nothing allocated per render quantum once V8 optimizes {@link SampleHistory.push}; its interpreter and the other engines are not held. */
export class SampleHistory {
  /** The ring of samples. */
  readonly #ring: Float32Array;
  /** Where the next sample goes. */
  #next = 0;
  /** Number of samples received, capped at the ring size. */
  #filled = 0;
  /**
   * Keeps the last `size` samples.
   * @throws {RangeError} when `size` is not a whole number of samples from 1: a ring of none
   * would place its samples at no index (a remainder by 0).
   */
  constructor(size: number) {
    if (!Number.isSafeInteger(size) || size < 1) {
      throw new RangeError(`a history keeps a whole number of samples from 1, not ${String(size)}`);
    }
    this.#ring = new Float32Array(size);
  }

  /**
   * Appends samples, dropping the oldest ones beyond the ring size: each written into the
   * ring over the oldest, so that a render quantum longer than the ring is written whole, its
   * last samples overwriting its first, and the ring keeps the same samples as if only those
   * were written. Nothing is allocated once V8 optimizes it: an index loop, no view, no
   * iterator and no callback, where `forEach` and `for…of` made V8 collect
   * (spec/benchmarks.md, "The playground's sample history"); its interpreter and the other
   * engines are not held.
   */
  push(samples: Float32Array): void {
    const ring = this.#ring;
    for (let index = 0; index < samples.length; index += 1) {
      // Every index is in range: `Number` only types what the loop's bound proves.
      ring[(this.#next + index) % ring.length] = Number(samples[index]);
    }
    this.#next = (this.#next + samples.length) % ring.length;
    this.#filled = Math.min(this.#ring.length, this.#filled + samples.length);
  }

  /** The samples received, oldest first (at most the ring size). */
  snapshot(): Float32Array {
    const out = new Float32Array(this.#filled);
    const start = (this.#next - this.#filled + this.#ring.length) % this.#ring.length;
    // The oldest samples run from `start` to the end of the ring, then wrap to its beginning.
    const head = this.#ring.subarray(start, start + this.#filled);
    out.set(head);
    out.set(this.#ring.subarray(0, this.#filled - head.length), head.length);
    return out;
  }
}
