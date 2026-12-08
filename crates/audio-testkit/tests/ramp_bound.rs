//! The error bound of an exponential ramp's frames (`spec/measurements.md`, "Ramps"),
//! held over a dense grid of the ramps the engine takes, against the double-double
//! reference of `audio_testkit::exact`.
//!
//! A proof of the specification's arithmetic over its domain: it lives here, outside
//! `audio-core`'s unit tests, so that their mutants do not pay it (`CLAUDE.md`, "A test's
//! cost is recorded"), and reaches the ramp through its public interface ([`Ramp`]).

#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use audio_core::Ramp;
    use audio_testkit::exact::{DoubleDouble, RAMP_REFERENCE_ERROR, exp, ln};

    /// `u`, the unit roundoff of binary64: `2^-53`.
    const UNIT: f64 = f64::from_bits(0x3ca0_0000_0000_0000);

    /// The second-order slack of the bound, `2^-40` relative: its first-order terms leave out
    /// products of at most `(3 + 4 · 1021 ln 2)u ≈ 2^-41.7` with each other and with `u`.
    const SLACK: f64 = f64::from_bits(0x3d70_0000_0000_0000);

    /// The floors the grid's ramps to and from zero run through: the smallest a floor may be,
    /// and others between.
    const FLOORS: [f64; 4] = [
        f64::from_bits(0x3810_0000_0000_0000),
        1e-4_f64,
        0.5_f64,
        1e30_f64,
    ];

    /// The magnitudes of the ends: the edges of the boundary's domain and of the ratio bound,
    /// their neighbors, and values between.
    const MAGNITUDES: [f64; 16] = [
        f64::from_bits(0x3810_0000_0000_0000),
        f64::from_bits(0x3810_0000_0000_0001),
        1e-30_f64,
        0.001_f64,
        0.1_f64,
        0.5_f64,
        f64::from_bits(0x3fef_ffff_ffff_ffff),
        1.0_f64,
        f64::from_bits(0x3ff0_0000_0000_0001),
        1.5_f64,
        3.0_f64,
        440.0_f64,
        20_000.0_f64,
        1e30_f64,
        f64::from_bits(0x77e0_0000_0000_0000),
        f64::from_bits(0x7fef_ffff_ffff_ffff),
    ];

    /// The spans of the ramps, from the shortest with a frame between to `2^50` frames.
    const SPANS: [u64; 9] = [
        2,
        3,
        7,
        64,
        1_000,
        48_000,
        1_048_577,
        1_099_511_627_776,
        1_125_899_906_842_624,
    ];

    /// The bound of `spec/measurements.md` ("Ramps", exponential) on the frame at `fraction`
    /// of a ramp of logarithm `log_ratio`, relative to the exact frame, with its slack and the
    /// reference's error.
    fn bound(fraction: f64, log_ratio: f64) -> f64 {
        let first_order = UNIT * (3.0_f64 + fraction * (1.0_f64 + 4.0_f64 * log_ratio.abs()));
        first_order * (1.0_f64 + SLACK) + RAMP_REFERENCE_ERROR
    }

    /// The frames of a ramp the grid tries: the first two, the middle, the last two between.
    fn frames_of(span: u64) -> Vec<u64> {
        let mut frames = vec![
            1,
            2,
            span / 2,
            span.saturating_sub(2),
            span.saturating_sub(1),
        ];
        frames.retain(|frame| (1..span).contains(frame));
        frames.sort_unstable();
        frames.dedup();
        frames
    }

    /// `count`, below 2^53, as a binary64, exactly: its high and low 32 bits, each exact.
    fn binary64(count: u64) -> f64 {
        let high = u32::try_from(count >> 32_u32).expect("below 2^53");
        let low = u32::try_from(count & 0xffff_ffff).expect("32 bits");
        f64::from(high) * 4_294_967_296.0_f64 + f64::from(low)
    }

    /// `|computed − exact| / |exact|` for the frame `frame` of `span` of the ramp from `start`
    /// to `target`, and `ln(target / start)` as the reference gives it.
    fn error_of(start: f64, target: f64, span: u64, frame: u64, computed: f64) -> (f64, f64) {
        let log_target = ln(target.abs()).expect("a positive normal target");
        let log_start = ln(start.abs()).expect("a positive normal start");
        let log_ratio = log_target.minus(log_start);
        // Frame and span below 2^53, exact as binary64, so their quotient is the double-double's.
        let fraction =
            DoubleDouble::from_f64(binary64(frame)).over(DoubleDouble::from_f64(binary64(span)));
        let (value, scale) = exp(log_ratio.times(fraction)).expect("an argument within reach");
        // `start = significand · 2^exponent`, so that the comparison runs near 1: the exact frame
        // over `2^(scale + exponent)` is `value · significand`, the computed frame scaled alike
        // (both normal, each scaling by powers of two exact).
        let bits = start.to_bits();
        let significand = f64::from_bits((bits & 0x800f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
        let exponent = i32::try_from((bits >> 52_u32) & 0x7ff)
            .expect("11 bits")
            .checked_sub(1_023_i32)
            .expect("a normal start");
        let shift = scale
            .checked_add(exponent)
            .and_then(i32::checked_neg)
            .expect("a shift in range");
        let exact = value.times(DoubleDouble::from_f64(significand));
        let error = DoubleDouble::from_f64(computed)
            .scaled(shift)
            .minus(exact)
            .hi()
            / exact.hi();
        (error.abs(), log_ratio.hi())
    }

    /// The ranges of `|ln ρ|` the controls are counted in: small ratios, middling ones, and
    /// those near the ratio bound, where the bound is widest (about `2836u` at `p` near 1).
    const LOG_RANGES: [f64; 2] = [1.0, 64.0];

    /// The index of the range of [`LOG_RANGES`] `log_ratio` falls in.
    fn range_of(log_ratio: f64) -> usize {
        LOG_RANGES
            .iter()
            .filter(|edge| log_ratio.abs() > **edge)
            .count()
    }

    /// What the grid has seen: the largest share of its bound a frame took in each range of
    /// [`LOG_RANGES`], and the frames checked.
    #[derive(Default)]
    struct Seen {
        /// The largest share, per range.
        largest: [f64; 3],
        /// The frames checked against the bound.
        checked: u32,
    }

    impl Seen {
        /// Holds `computed`, the frame at `index` of `span` of the ramp from `base` to `end`,
        /// to its bound, and counts it.
        fn hold(&mut self, base: f64, end: f64, span: u64, index: u64, computed: f64, what: &str) {
            let (error, log_ratio) = error_of(base, end, span, index, computed);
            let fraction = binary64(index) / binary64(span);
            let allowed = bound(fraction, log_ratio);
            assert!(
                error <= allowed,
                "{what}: {base:e} → {end:e}, {index} of {span}: {error:e} > {allowed:e}"
            );
            let range = self.largest.get_mut(range_of(log_ratio)).expect("a range");
            let share = error / allowed;
            if share > *range {
                *range = share;
            }
            self.checked = self.checked.checked_add(1).expect("a count");
        }
    }

    /// Every frame of every ramp of the grid, both signs, both directions, and of every ramp
    /// to and from zero through each floor of [`FLOORS`]: within the bound, a floor ramp's at
    /// its base, end, index and span (`spec/measurements.md`, "Ramps", exponential: from the
    /// start to the floor at `k` of `n − 1`, from the floor to the target at `k − 1` of
    /// `n − 1`), its floor frame exactly the floor and its zero frame zero. The control: in
    /// each range of `|ln ρ|` ([`LOG_RANGES`]) the largest share of its bound an error takes
    /// is above the figure measured, so that the bound is not met trivially where it is
    /// widest, and every pair of ends the grid takes within the ratio bound is a ramp, every
    /// frame counted.
    #[test]
    fn holds_every_exponential_frame_within_its_bound() {
        let mut seen = Seen::default();
        let ratio_bound = f64::from_bits(0x7fc0_0000_0000_0000);
        let within = |left: f64, right: f64| {
            let (small, large) = if left < right {
                (left, right)
            } else {
                (right, left)
            };
            large <= small * ratio_bound
        };
        for &start in &MAGNITUDES {
            for &target in &MAGNITUDES {
                // The ratio bound: from 2^-1021 to 2^1021, decided as the engine decides it.
                if !within(start, target) {
                    continue;
                }
                for sign in [1.0_f64, -1.0_f64] {
                    for &span in &SPANS {
                        let (start, target) = (sign * start, sign * target);
                        let ramp = Ramp::exponential(start, target, span, None)
                            .expect("a ramp within the ratio bound");
                        for frame in frames_of(span) {
                            seen.hold(start, target, span, frame, ramp.value(frame), "ramp");
                        }
                    }
                }
            }
        }
        for &floor in &FLOORS {
            for &end in &MAGNITUDES {
                if !within(floor, end) {
                    continue;
                }
                for sign in [1.0_f64, -1.0_f64] {
                    for &span in SPANS.iter().filter(|span| **span >= 3) {
                        let (end, signed_floor) = (sign * end, sign * floor);
                        let down = Ramp::exponential(end, 0.0_f64, span, Some(floor))
                            .expect("a ramp to zero within the ratio bound");
                        let up = Ramp::exponential(0.0_f64, end, span, Some(floor))
                            .expect("a ramp from zero within the ratio bound");
                        let last = span.saturating_sub(1);
                        for frame in frames_of(span) {
                            if frame < last {
                                seen.hold(
                                    end,
                                    signed_floor,
                                    last,
                                    frame,
                                    down.value(frame),
                                    "to zero",
                                );
                            } else {
                                assert_eq!(
                                    down.value(frame).to_bits(),
                                    signed_floor.to_bits(),
                                    "{end:e}: the floor"
                                );
                            }
                            if frame > 1 {
                                seen.hold(
                                    signed_floor,
                                    end,
                                    last,
                                    frame.saturating_sub(1),
                                    up.value(frame),
                                    "from zero",
                                );
                            } else {
                                assert_eq!(
                                    up.value(frame).to_bits(),
                                    signed_floor.to_bits(),
                                    "{end:e}: the floor"
                                );
                            }
                        }
                        assert_eq!(
                            down.value(span).to_bits(),
                            0.0_f64.to_bits(),
                            "{end:e}: zero"
                        );
                        assert_eq!(up.value(0).to_bits(), 0.0_f64.to_bits(), "{end:e}: zero");
                    }
                }
            }
        }
        // Measured on 2026-12-08: at most 0.581, 0.620 and 0.645 of its bound in the three
        // ranges, over the grid's 24,860 frames.
        let [small, middling, large] = seen.largest;
        assert!(
            small > 0.5_f64 && middling > 0.5_f64 && large > 0.5_f64,
            "{:?}",
            seen.largest
        );
        assert_eq!(seen.checked, 24_860, "the frames of the grid");
    }

    /// The cheat the bound catches: a frame four units in the last place off its computed
    /// value (an extra rounding in a narrower precision would be far more) exceeds it, where
    /// the bound is about `4.3u` and a unit `1.64u` relative; where `|ln ρ|` nears the ratio
    /// bound the bound is wider, and the controls per range of
    /// `holds_every_exponential_frame_within_its_bound` hold it there.
    #[test]
    fn refuses_a_frame_off_by_four_units_in_the_last_place() {
        let ramp = Ramp::exponential(1.0_f64, 1.5_f64, 1_000, None).expect("a ramp");
        let frame = ramp.value(500);
        let (kept, log_ratio) = error_of(1.0_f64, 1.5_f64, 1_000, 500, frame);
        assert!(kept <= bound(0.5_f64, log_ratio), "the frame itself");
        let mut off = frame;
        for _ in 0_u32..4_u32 {
            off = off.next_up();
        }
        let (refused, off_ratio) = error_of(1.0_f64, 1.5_f64, 1_000, 500, off);
        assert!(refused > bound(0.5_f64, off_ratio), "{refused:e}");
    }

    /// `|computed − exact|` for the frame `frame` of `span` of the linear ramp from `start` to
    /// `target`, the exact `start + (target − start) · frame / span` in double-double: the
    /// width exact (two-sum), the fraction and the product within `2^-101` relative.
    fn linear_error(start: f64, target: f64, span: u64, frame: u64, computed: f64) -> f64 {
        let width = DoubleDouble::from_f64(target).minus(DoubleDouble::from_f64(start));
        let fraction =
            DoubleDouble::from_f64(binary64(frame)).over(DoubleDouble::from_f64(binary64(span)));
        let exact = DoubleDouble::from_f64(start).plus(width.times(fraction));
        DoubleDouble::from_f64(computed).minus(exact).hi().abs()
    }

    /// Every frame of every linear ramp of the grid (ends of either sign, zeros among them,
    /// whose width is finite) within `u·(|v| + 3(1 + u)·|t − s|·p)` of the exact frame
    /// (`spec/measurements.md`, "Ramps", linear, step 3), plus the reference's own error,
    /// `2^-96` of `|s| + |t − s|·p`. The control: the largest share of its bound an error
    /// takes is above one half, every frame counted.
    #[test]
    fn holds_every_linear_frame_within_its_bound() {
        let mut ends = vec![0.0_f64, -0.0_f64];
        for &magnitude in &MAGNITUDES {
            ends.push(magnitude);
            ends.push(-magnitude);
        }
        let mut largest_share = 0.0_f64;
        let mut checked = 0_u32;
        for &start in &ends {
            for &target in &ends {
                if !(target - start).is_finite() {
                    continue;
                }
                for &span in &SPANS {
                    let ramp = Ramp::linear(start, target, span).expect("a ramp of finite width");
                    for frame in frames_of(span) {
                        let computed = ramp.value(frame);
                        // The frame is linear in its ends: every value scaled by 2^-128, exactly
                        // (all stay normal), so that neither the reference's splits (valid below
                        // 2^996) nor the bound overflow near the largest binary64.
                        let down = |value: f64| value * f64::from_bits(0x37f0_0000_0000_0000);
                        let (start, target, computed) = (down(start), down(target), down(computed));
                        let error = linear_error(start, target, span, frame, computed);
                        let fraction = binary64(frame) / binary64(span);
                        let spread = (target - start).abs() * fraction;
                        let allowed = UNIT * (computed.abs() + 3.0_f64 * (1.0_f64 + UNIT) * spread)
                            + f64::from_bits(0x39f0_0000_0000_0000) * (start.abs() + spread);
                        assert!(
                            error <= allowed,
                            "{start:e} → {target:e}, frame {frame} of {span}: {error:e} > {allowed:e}"
                        );
                        if allowed > 0.0_f64 && error / allowed > largest_share {
                            largest_share = error / allowed;
                        }
                        checked = checked.checked_add(1).expect("a count");
                    }
                }
            }
        }
        // Measured on 2026-12-08: a frame takes its whole bound (a share of 1 − 10^-13), over the
        // grid's 43,852 frames.
        assert!(largest_share > 0.5_f64, "{largest_share}");
        assert_eq!(checked, 43_852, "the frames of the grid");
    }
}
