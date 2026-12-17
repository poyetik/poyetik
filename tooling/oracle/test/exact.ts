// Exact arithmetic for the tests that measure the error of the platform's mathematical
// functions: binary64 values as exact dyadic rationals, and natural logarithms in fixed point,
// in BigInt, far finer than any double's rounding.

/** The fixed point's fraction bits: a value `V` stands for `V / 2^PRECISION`. */
export const PRECISION = 200n;

/**
 * An upper bound on the error of {@link ln}, in units of `2^-PRECISION`, for every finite
 * positive double. In a series, `t` is truncated once (1 unit), its square then errs by under
 * `2|t| + 1 < 2` units, and each power by under `1 + 2 + (its predecessor's error) / 9`, so
 * under 4 units; each term adds its power's error and one truncation of the quotient, under
 * 4 units with the division by `2k + 1 ≥ 1`; the series, doubled, so within `8 · TERMS`
 * units. `ln m` adds that once, and `e · ln 2` that times `|e| ≤ 1076`, the exponent after
 * normalizing (a subnormal's included): `8 · 70 · 1077 = 603,120`, below `2^20`, the value
 * the module's test reads from its constants.
 */
export const LN_ERROR = 2n ** 20n;

/**
 * The terms each series sums: its ratio of terms is at most `1/9` (`ln 2`'s, `t = 1/3`; a
 * mantissa's `t` lies below `0.172`, its square below `0.0296`), so after 70 terms the next is
 * below `9^-70 < 2^-221`, past the precision.
 */
export const TERMS = 70;

/** `x` as an exact dyadic rational `[mantissa, exponent]`, `x = mantissa · 2^exponent`, for a finite `x`. */
export function dyadic(x: number): [mantissa: bigint, exponent: bigint] {
  if (!Number.isFinite(x)) {
    throw new RangeError(`not a finite number: ${String(x)}`);
  }
  const view = new DataView(new ArrayBuffer(8));
  view.setFloat64(0, x);
  const bits = view.getBigUint64(0);
  const sign = bits >> 63n === 0n ? 1n : -1n;
  const biased = (bits >> 52n) & 0x7ffn;
  const fraction = bits & ((1n << 52n) - 1n);
  return biased === 0n ? [sign * fraction, -1074n] : [sign * (fraction | (1n << 52n)), biased - 1075n];
}

/** `x` in fixed point, truncated toward zero: exact for every double whose bits all lie above `2^-PRECISION`. */
export function fixed(x: number): bigint {
  const [mantissa, exponent] = dyadic(x);
  const shift = exponent + PRECISION;
  return shift >= 0n ? mantissa << shift : mantissa / (1n << -shift);
}

/** `2 · atanh(numerator / denominator)` in fixed point, for `|numerator / denominator| ≤ 1/3`. */
function twiceAtanh(numerator: bigint, denominator: bigint): bigint {
  const ratio = (numerator << PRECISION) / denominator;
  const square = (ratio * ratio) >> PRECISION;
  let power = ratio;
  let sum = 0n;
  for (let term = 0n; term < BigInt(TERMS); term++) {
    sum += power / (2n * term + 1n);
    power = (power * square) >> PRECISION;
  }
  return 2n * sum;
}

/** `ln 2` in fixed point: `2 · atanh(1/3)`. */
const LN_2 = twiceAtanh(1n, 3n);

/**
 * The natural logarithm of the finite positive double `x`, in fixed point, within
 * {@link LN_ERROR} units: `x = m · 2^e` with `m` in `[√2/2, √2)`, `ln m = 2 · atanh((m - 1) / (m + 1))`.
 */
export function ln(x: number): bigint {
  if (!(x > 0)) {
    throw new RangeError(`not a positive number: ${String(x)}`);
  }
  let [mantissa, exponent] = dyadic(x);
  // Normalized to m = mantissa / 2^52, in [1, 2) for a normal double; a subnormal's mantissa
  // brought up first.
  while (mantissa < 1n << 52n) {
    mantissa <<= 1n;
    exponent -= 1n;
  }
  exponent += 52n;
  // m ≥ √2, that is m² ≥ 2: halved, so that m lies in [√2/2, √2).
  let scale = 1n << 52n;
  if (mantissa * mantissa >= 2n * scale * scale) {
    scale <<= 1n;
    exponent += 1n;
  }
  return twiceAtanh(mantissa - scale, mantissa + scale) + exponent * LN_2;
}
