//! Tests of the box contract: parameter specifications and algorithm versions.

extern crate std;

use alloc::format;
use std::sync::LazyLock;

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use super::{
    AlgorithmVersion, BoxInstance, Capability, Create, Curve, Dispatch, Driven, DrivenValues,
    Driving, Object, ObjectSpec, ParamError, ParamKind, ParamSpec, ParamSpecError, ParamValues,
    PortSpec, Spec, Typed, Values,
};
use crate::host::{ParamBounds, Raw as _};
use crate::{Binary32, Binary64, Block, Sample, SampleRate};
use crate::{Bound, RangeRule};

const PARAM: ParamSpec = crate::param!("p", "p", 0.0, -1.0, 2.0);

/// 2^-126, the smallest normal binary32 value, below which a parameter is a zero of its sign
/// (`spec/engine-design.md`, decisions 5 and 11), written as a literal so that a `const`
/// spec can take it.
const SMALLEST: f64 = 1.175_494_350_822_287_5e-38;

#[test]
fn writes_the_smallest_normal_binary32_value_exactly() {
    assert_eq!(
        SMALLEST.to_bits(),
        f64::from(f32::MIN_POSITIVE).to_bits(),
        "2^-126"
    );
}

#[test]
fn accepts_values_within_range_inclusive() {
    for value in [-1.0_f64, 0.0_f64, 2.0_f64, 1.0_f64 + f64::EPSILON] {
        assert!(PARAM.accepts(value), "{value} is accepted");
    }
}

#[test]
fn accepts_a_value_below_the_smallest_normal_binary32_as_the_zero_it_is() {
    let from_zero = crate::param!("z", "z", 0.5, 0.0, 1.0);
    let to_zero = crate::param!("z", "z", -0.5, -1.0, 0.0);
    for magnitude in [
        f64::from_bits(1),
        1e-300_f64,
        f64::from(f32::from_bits(1)),
        f64::from(f32::from_bits(0x007f_ffff)),
        SMALLEST.next_down(),
    ] {
        for value in [magnitude, -magnitude] {
            assert!(from_zero.accepts(value), "{value:e} in [0, 1]");
            assert!(to_zero.accepts(value), "{value:e} in [-1, 0]");
        }
    }
    let above = crate::param!("a", "a", 0.5, SMALLEST, 1.0);
    assert!(above.accepts(SMALLEST), "the smallest normal binary32");
    assert!(
        !above.accepts(SMALLEST.next_down()),
        "the largest binary64 below it is zero"
    );
}

#[test]
fn rejects_values_outside_range_and_nan() {
    for value in [
        (-1.0_f64).next_down(),
        2.0_f64.next_up(),
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert!(!PARAM.accepts(value), "{value} is rejected");
    }
}

#[test]
fn gives_hosts_its_values_as_written() {
    let param = crate::param!("q", "a q", 0.1, -1.5, 2.5e300);
    assert_eq!(
        (param.name, param.description),
        ("q", "a q"),
        "name and description"
    );
    assert_eq!(
        [param.default_value(), param.minimum(), param.maximum()].map(f64::to_bits),
        [
            0x3fb9_9999_9999_999a,
            0xbff8_0000_0000_0000,
            0x7e4d_dd4b_aa00_9303
        ],
        "default, minimum, maximum, in binary64"
    );
}

#[test]
fn numbers_algorithm_versions_from_one() {
    let first = AlgorithmVersion::FIRST;
    assert_eq!(first.get(), 1, "the first version");
    assert_eq!(first.next().get(), 2, "the next one");
    assert_eq!(first.next().next().get(), 3, "and the one after");
    assert!(first < first.next(), "ordered");
    assert_eq!(format!("{}", first.next()), "2", "shown as its number");
    let last = AlgorithmVersion(core::num::NonZeroU32::MAX);
    assert_eq!(last.get(), u32::MAX, "the largest version");
    assert_eq!(
        last.next().get(),
        u32::MAX,
        "stays the largest, never wraps to zero"
    );
}

#[test]
fn gives_parameters_in_order_none_below_the_smallest_normal_binary32() {
    let below = f64::from_bits(f64::from(f32::MIN_POSITIVE).to_bits() - 1);
    let params = ParamValues::of(
        &FIVE,
        &[2.5_f64, -below, below, -0.0_f64, 440.0_f64].map(Binary64::new),
    )
    .expect("within range");
    let bits: Vec<u64> = params
        .params()
        .iter()
        .map(|value| crate::host::Raw::raw(*value).to_bits())
        .collect();
    assert_eq!(
        bits,
        [
            2.5_f64.to_bits(),
            0x8000_0000_0000_0000,
            0,
            0x8000_0000_0000_0000,
            440.0_f64.to_bits(),
        ],
        "in order, every value kept but those below 2^-126 in magnitude, zeros of their sign"
    );
    assert!(
        ParamValues::of(&NONE, &[])
            .expect("none")
            .params()
            .is_empty(),
        "none"
    );
}

#[test]
fn names_and_describes_a_parameter() {
    const GAIN: ParamSpec = crate::param!("gain", "how loud", 0.5, 0.0, 1.0);
    assert_eq!(
        (GAIN.name(), GAIN.description()),
        ("gain", "how loud"),
        "its name and description"
    );
}

/// A box type of the parameters `$params` that outputs nothing, `$name`, for the specs of
/// these tests.
macro_rules! mute {
    ($name:ident, $count:literal, $params:expr) => {
        /// A box type that outputs nothing, of its own parameters.
        #[derive(Debug)]
        struct $name;

        impl<S: Sample, const N: usize> Object<S, N> for $name {
            fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
        }

        impl Create<$count> for $name {
            const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
            const PARAMS: &'static [ParamSpec; $count] = $params;

            fn create<S: Sample, const N: usize>(
                _rate: SampleRate,
                _params: Values<$count>,
            ) -> impl Driven<S, N, $count> + 'static {
                Self
            }
        }
    };
}

/// What the box type `$name` of `$count` parameters, which outputs nothing, does when they
/// are driven: nothing.
macro_rules! mute_driven {
    ($name:ident, $count:literal) => {
        impl<S: Sample, const N: usize> Driven<S, N, $count> for $name {
            fn set(&mut self, _params: Values<$count>) {}

            fn process_driven(
                &mut self,
                _inputs: &[Block<S, N>],
                _outputs: &mut [Block<S, N>],
                _params: Driving<'_, N, $count>,
            ) {
            }
        }
    };
}
mute_driven!(Two, 2);
mute_driven!(Tiny, 1);
mute_driven!(Five, 5);
mute_driven!(Far, 1);

/// The spec `name` of the box type `T`, without ports.
const fn mute<T: Create<K>, const K: usize>(name: &'static str) -> ObjectSpec {
    ObjectSpec::new::<T, K>(name, "parameters", &[], &[], &[], AlgorithmVersion::FIRST)
}

mute!(
    Two,
    2,
    &[
        crate::param!("a", "a", 0.5, -1.0, 2.0),
        crate::param!("b", "b", 440.0, 0.0, 20_000.0),
    ]
);
mute!(Tiny, 1, &[crate::param!("t", "t", -1e-40, -1.0, 1.0)]);
mute!(Five, 5, &[WIDE, WIDE, WIDE, WIDE, WIDE]);
mute!(Far, 1, &[crate::param!("r", "r", 1.0, 1.0, 1e300)]);
mute!(Silent, 0, &[]);

/// A box type of two parameters: `a` from -1 to 2 (default 0.5), `b` from 0 to 20,000
/// (default 440).
static TWO: LazyLock<Spec> = LazyLock::new(|| Spec::new(mute::<Two, 2>("two~")));

/// A box type of one parameter whose default is below 2^-126 in magnitude.
static TINY: LazyLock<Spec> = LazyLock::new(|| Spec::new(mute::<Tiny, 1>("tiny~")));

/// A box type of one parameter from 1 to 1e300, whose range holds no value below 2^-126 in
/// magnitude.
static FAR: LazyLock<Spec> = LazyLock::new(|| Spec::new(mute::<Far, 1>("far~")));

/// A box type of five parameters, each accepting -1,000 to 1,000.
static FIVE: LazyLock<Spec> = LazyLock::new(|| Spec::new(mute::<Five, 5>("five~")));

/// A parameter accepting -1,000 to 1,000.
const WIDE: ParamSpec = crate::param!("w", "w", 0.0, -1_000.0, 1_000.0);

/// A box type without parameters.
static NONE: LazyLock<Spec> = LazyLock::new(|| Spec::new(mute::<Silent, 0>("none~")));

/// The bits of `values`, as a box is given them.
fn bits(values: &ParamValues) -> Vec<u64> {
    values
        .params()
        .iter()
        .map(|value| value.raw().to_bits())
        .collect()
}

/// `values`, in binary64.
fn wide<const N: usize>(values: [f64; N]) -> [Binary64; N] {
    values.map(Binary64::new)
}

#[test]
fn takes_one_value_per_parameter_of_the_box_type() {
    for given in [0, 1, 3] {
        let values = vec![Binary64::new(0.0_f64); given];
        assert_eq!(
            ParamValues::of(&TWO, &values).map(|values| bits(&values)),
            Err(ParamError::Count {
                spec: Spec::clone(&TWO),
                expected: 2,
                given
            }),
            "{given} value(s)"
        );
    }
    assert_eq!(
        ParamValues::of(&TWO, &wide([0.25_f64, 1000.0_f64])).map(|values| bits(&values)),
        Ok(vec![0.25_f64.to_bits(), 1000.0_f64.to_bits()]),
        "two, in order"
    );
    assert_eq!(
        format!(
            "{}",
            ParamError::Count {
                spec: Spec::clone(&TWO),
                expected: 2,
                given: 3
            }
        ),
        "box type \"two~\" takes 2 parameter value(s), not 3",
        "said"
    );
}

#[test]
fn takes_values_within_their_range_only_flushed_first() {
    let subnormal = f64::from_bits(f64::from(f32::MIN_POSITIVE).to_bits() - 1);
    for (first, second, kept) in [
        (-1.0_f64, 0.0_f64, [0xbff0_0000_0000_0000, 0]),
        (
            2.0_f64,
            20_000.0_f64,
            [0x4000_0000_0000_0000, 0x40d3_8800_0000_0000],
        ),
        (
            -0.0_f64,
            -subnormal,
            [0x8000_0000_0000_0000, 0x8000_0000_0000_0000],
        ),
        (subnormal, 1e-300_f64, [0, 0]),
    ] {
        assert_eq!(
            ParamValues::of(&TWO, &wide([first, second])).map(|values| bits(&values)),
            Ok(kept.to_vec()),
            "{first} and {second}: within range once flushed"
        );
    }
    assert_eq!(
        ParamValues::of(&TWO, &wide([-subnormal, -1e-300_f64])).map(|values| bits(&values)),
        Ok(vec![0x8000_0000_0000_0000, 0x8000_0000_0000_0000]),
        "below 2^-126 in magnitude, zeros of their sign"
    );
    // A binary64 value no binary32 parameter holds, 1 + 2^-40, keeps its bits.
    let between = f64::from_bits(0x3ff0_0000_0000_1000);
    assert_eq!(
        ParamValues::of(&TWO, &wide([between, 0.0_f64])).map(|values| bits(&values)),
        Ok(vec![0x3ff0_0000_0000_1000, 0]),
        "1 + 2^-40, kept"
    );
    // The smallest normal binary32 value is not flushed: below a range starting at 0.
    let smallest = f64::from(f32::MIN_POSITIVE);
    for (first, second, name, refused) in [
        ((-1.0_f64).next_down(), 0.0_f64, "a", (-1.0_f64).next_down()),
        (2.0_f64.next_up(), 0.0_f64, "a", 2.0_f64.next_up()),
        (0.0_f64, -smallest, "b", -smallest),
        (0.0_f64, 20_000.0_f64.next_up(), "b", 20_000.0_f64.next_up()),
        (f64::NAN, 0.0_f64, "a", f64::NAN),
        (0.0_f64, f64::INFINITY, "b", f64::INFINITY),
        (f64::NEG_INFINITY, f64::NAN, "a", f64::NEG_INFINITY),
    ] {
        let (minimum, maximum) = if name == "a" {
            (-1.0_f64, 2.0_f64)
        } else {
            (0.0_f64, 20_000.0_f64)
        };
        assert_eq!(
            ParamValues::of(&TWO, &wide([first, second])).map(|values| bits(&values)),
            Err(ParamError::OutOfRange {
                spec: Spec::clone(&TWO),
                param: usize::from(name == "b"),
                bits: refused.to_bits(),
                minimum: minimum.to_bits(),
                maximum: maximum.to_bits(),
            }),
            "{first} and {second}"
        );
    }
    assert_eq!(
        format!(
            "{}",
            ParamError::OutOfRange {
                spec: Spec::clone(&TWO),
                param: 1,
                bits: 20_000.5_f64.to_bits(),
                minimum: (-0.5_f64).to_bits(),
                maximum: 20_000.0_f64.to_bits(),
            }
        ),
        "parameter \"b\" of box type \"two~\": 20000.5 is not within [-0.5, 20000.0]",
        "said"
    );
}

/// A refusal holds its numbers by their bits: a bound of -0 is not one of +0, which compare
/// equal as numbers, and each NaN is said by its bits, its sign and payload included
/// (finding D2-3 of the third deep review of #12 block 3).
#[test]
fn holds_and_says_its_numbers_by_their_bits() {
    let refusal = |bits: u64, minimum: f64| ParamError::OutOfRange {
        spec: Spec::clone(&TWO),
        param: 0,
        bits,
        minimum: minimum.to_bits(),
        maximum: 1.0_f64.to_bits(),
    };
    assert_ne!(
        refusal(2.0_f64.to_bits(), -0.0_f64),
        refusal(2.0_f64.to_bits(), 0.0_f64),
        "zeros of two signs told apart"
    );
    for (bits, said) in [
        (
            0x7FF4_0000_0000_0000,
            "parameter \"a\" of box type \"two~\": NaN (0x7FF4000000000000) is not within \
             [-0.0, 1.0]",
        ),
        (
            0xFFF8_0000_0000_0001,
            "parameter \"a\" of box type \"two~\": NaN (0xFFF8000000000001) is not within \
             [-0.0, 1.0]",
        ),
    ] {
        assert_eq!(format!("{}", refusal(bits, -0.0_f64)), said, "{bits:#x}");
    }
    assert_eq!(
        format!(
            "{}",
            ParamError::DrivenOutOfRange {
                spec: Spec::clone(&TWO),
                param: 0,
                frame: 3,
                bits: 0x7FF0_0000_0000_0001,
                minimum: (-0.0_f64).to_bits(),
                maximum: 1.0_f64.to_bits(),
            }
        ),
        "parameter \"a\" of box type \"two~\", frame 3: NaN (0x7FF0000000000001) is not \
         within [-0.0, 1.0]",
        "driven"
    );
}

/// The refusals as a user reads them: the value as it was given (below 2^-126 in magnitude,
/// what it is flushed to would be another), a NaN, which is outside nothing, a wide range in its
/// shortest form, and, for driven values, blocks counted as blocks and the frame named.
#[test]
fn says_each_refusal_as_it_was_given() {
    let nothing = [Binary64::ZERO; 64];
    let mut block = [Binary64::new(0.25); 64];
    // Two frames refused: the first in frame order is named, whatever their values.
    block[40] = Binary64::new(f64::NAN);
    block[41] = Binary64::new(-3.0);
    for (said, error) in [
        (
            "box type \"two~\" takes 2 parameter value(s), not 1",
            ParamValues::of(&TWO, &[Binary64::ZERO]).map(|_| ()),
        ),
        (
            "parameter \"a\" of box type \"two~\": NaN (0x7FF8000000000000) is not within [-1.0, 2.0]",
            ParamValues::of(&TWO, &[Binary64::new(f64::NAN), Binary64::ZERO]).map(|_| ()),
        ),
        (
            "parameter \"r\" of box type \"far~\": 1e-40 is not within [1.0, 1e300]",
            ParamValues::of(&FAR, &[Binary64::new(1e-40)]).map(|_| ()),
        ),
        (
            "box type \"two~\" takes 2 block(s) of values, one per parameter, not 3",
            DrivenValues::of(&TWO, vec![nothing; 3]).map(|_| ()),
        ),
        (
            "parameter \"a\" of box type \"two~\", frame 40: NaN (0x7FF8000000000000) is not within [-1.0, 2.0]",
            DrivenValues::of(&TWO, vec![block, nothing]).map(|_| ()),
        ),
        (
            "parameter \"r\" of box type \"far~\", frame 0: 1e-40 is not within [1.0, 1e300]",
            DrivenValues::of(&FAR, vec![[Binary64::new(1e-40); 64]]).map(|_| ()),
        ),
    ] {
        assert_eq!(
            error.map_err(|refused| format!("{refused}")),
            Err(String::from(said))
        );
    }
}

#[test]
fn gives_the_defaults_of_the_box_type() {
    assert_eq!(
        bits(&ParamValues::defaults(&TWO)),
        [0.5_f64.to_bits(), 440.0_f64.to_bits()],
        "each default, in order"
    );
    assert_eq!(
        bits(&ParamValues::defaults(&TINY)),
        [0x8000_0000_0000_0000],
        "flushed as a plan flushes it"
    );
}

/// What [`ParamSpec::new`] gives for a default `default_value` and the range `minimum` to
/// `maximum`: the bits of the three as kept, or the error.
/// The refusal of the parameter `p` of [`checked`] for breaking `rule`.
const fn refused(rule: RangeRule) -> Result<[u64; 3], ParamSpecError> {
    Err(ParamSpecError { name: "p", rule })
}

fn checked(default_value: f64, minimum: f64, maximum: f64) -> Result<[u64; 3], ParamSpecError> {
    ParamSpec::new("p", "p", default_value, minimum, maximum)
        .map(|param| [param.default_value, param.minimum, param.maximum].map(f64::to_bits))
}

#[test]
fn takes_a_default_within_its_finite_range_only() {
    for (default_value, minimum, maximum) in [
        (-1.0_f64, -1.0_f64, 2.0_f64),
        (2.0_f64, -1.0_f64, 2.0_f64),
        (0.5_f64, 0.5_f64, 0.5_f64),
        (-0.0_f64, 0.0_f64, 1.0_f64),
        (0.1_f64, 0.0_f64, 1.0_f64),
        (f64::MAX, 0.0_f64, f64::MAX),
        (f64::MIN, f64::MIN, 0.0_f64),
        (f64::MAX, f64::MAX, f64::MAX),
    ] {
        assert_eq!(
            checked(default_value, minimum, maximum),
            Ok([default_value, minimum, maximum].map(f64::to_bits)),
            "{default_value} in [{minimum}, {maximum}], kept as written"
        );
    }
    // Flushed, as a plan flushes it: a default below 2^-126 in magnitude is a zero of its
    // sign, kept as written for hosts.
    let below = SMALLEST.next_down();
    assert_eq!(
        checked(below, 0.0_f64, 1.0_f64),
        Ok([below.to_bits(), 0, 1.0_f64.to_bits()]),
        "a default below 2^-126 in magnitude, zero once flushed, in a range from 0"
    );
    assert_eq!(
        checked(-1e-300, -1.0_f64, 0.0_f64),
        Ok([(-1e-300_f64).to_bits(), (-1.0_f64).to_bits(), 0]),
        "a negative one, -0 once flushed, in a range up to 0"
    );
    for (default_value, minimum, maximum) in [
        ((-1.0_f64).next_down(), -1.0_f64, 2.0_f64),
        (2.0_f64.next_up(), -1.0_f64, 2.0_f64),
        (f64::NAN, -1.0_f64, 2.0_f64),
        (below, SMALLEST, 1.0_f64),
        (-below, -1.0_f64, -SMALLEST),
        (f64::INFINITY, -1.0_f64, 2.0_f64),
    ] {
        assert_eq!(
            checked(default_value, minimum, maximum),
            refused(RangeRule::Default),
            "{default_value} outside [{minimum}, {maximum}] once flushed"
        );
    }
}

#[test]
fn takes_a_finite_range_in_order_of_reachable_bounds_only() {
    let below = SMALLEST.next_down();
    // A nonzero bound below 2^-126 in magnitude, which a plan would flush to zero: no value
    // can reach it.
    for positive in [
        f64::from_bits(1),
        1e-300_f64,
        f64::from(f32::from_bits(1)),
        below,
    ] {
        let negative = -positive;
        for (minimum, maximum) in [
            (positive, 1.0_f64),
            (-1.0_f64, positive),
            (negative, 1.0_f64),
            (-1.0_f64, negative),
            (negative, positive),
        ] {
            let bound = if minimum.abs() < 1.0_f64 {
                Bound::Minimum
            } else {
                Bound::Maximum
            };
            assert_eq!(
                checked(maximum, minimum, maximum),
                refused(RangeRule::Unreachable(bound)),
                "[{minimum:e}, {maximum:e}]"
            );
        }
        // Before the order, which a host taking subnormal numbers as zeros would not see.
        for (minimum, maximum, bound) in [
            (1.0_f64, positive, Bound::Maximum),
            (positive, negative, Bound::Minimum),
        ] {
            assert_eq!(
                checked(0.0_f64, minimum, maximum),
                refused(RangeRule::Unreachable(bound)),
                "[{minimum:e}, {maximum:e}]"
            );
        }
    }
    for (default_value, minimum, maximum) in [
        (SMALLEST, SMALLEST, 1.0_f64),
        (-1.0_f64, -1.0_f64, -SMALLEST),
        (0.0_f64, -0.0_f64, 0.0_f64),
        (0.0_f64, 0.0_f64, -0.0_f64),
    ] {
        assert_eq!(
            checked(default_value, minimum, maximum),
            Ok([default_value, minimum, maximum].map(f64::to_bits)),
            "zeros and the smallest normal binary32 are bounds: [{minimum:e}, {maximum:e}]"
        );
    }
    for (minimum, maximum, bound) in [
        (f64::NEG_INFINITY, 1.0_f64, Bound::Minimum),
        (0.0_f64, f64::INFINITY, Bound::Maximum),
        (f64::NAN, 1.0_f64, Bound::Minimum),
        (0.0_f64, f64::NAN, Bound::Maximum),
        (f64::INFINITY, 0.0_f64, Bound::Minimum),
        (f64::NAN, f64::INFINITY, Bound::Minimum),
    ] {
        assert_eq!(
            checked(1.0_f64, minimum, maximum),
            refused(RangeRule::NotFinite(bound)),
            "[{minimum}, {maximum}]"
        );
    }
    for (minimum, maximum) in [
        (1.0_f64, 1.0_f64.next_down()),
        (1.0_f64, -1.0_f64),
        (f64::MAX, f64::MIN),
        (1.0_f64, 0.0_f64),
    ] {
        assert_eq!(
            checked(1.0_f64, minimum, maximum),
            refused(RangeRule::Reversed),
            "[{minimum}, {maximum}]"
        );
    }
}

/// A width is finite or refused at its exact edge, in the order of the rules.
#[test]
fn takes_a_range_of_finite_width_only() {
    // A finite range whose width, the maximum less the minimum, is beyond binary64: from
    // -2^1023 to 2^1023 (width 2^1024) the smallest, the whole of binary64 the largest.
    let half = f64::from_bits(0x7fe0_0000_0000_0000);
    for (minimum, maximum) in [(-half, half), (f64::MIN, f64::MAX), (-1e308_f64, 1e308_f64)] {
        assert_eq!(
            checked(0.0_f64, minimum, maximum),
            refused(RangeRule::Width),
            "[{minimum:e}, {maximum:e}]"
        );
    }
    // From -2^1023 to the binary64 below 2^1023 the width, 2^1024 - 2^970, is a tie between
    // the largest finite binary64 and 2^1024, rounded to even: infinite. One binary64
    // lower, it is the largest finite binary64.
    let (below_half, lower) = (half.next_down(), half.next_down().next_down());
    assert_eq!(
        checked(0.0_f64, -half, below_half),
        refused(RangeRule::Width),
        "a width that rounds to 2^1024"
    );
    assert_eq!(
        checked(0.0_f64, -half, lower),
        Ok([0, (-half).to_bits(), lower.to_bits()]),
        "the widest range, its width the largest finite binary64"
    );
    assert_eq!(
        checked(0.0_f64, -1.0_f64, f64::MAX),
        Ok([0, (-1.0_f64).to_bits(), f64::MAX.to_bits()]),
        "a width that rounds down to the largest finite binary64"
    );
    // The largest binary64, an odd multiple of 2^971: 2^970 from zero is a tie again, and
    // rounds to 2^1024, whatever is added below 2^970.
    let tie = f64::from_bits(0x7c90_0000_0000_0000);
    for (other, infinite) in [
        (tie, true),
        (tie.next_up(), true),
        (tie.next_down(), false),
        (SMALLEST, false),
        (0.0_f64, false),
    ] {
        let (under, over) = (
            checked(0.0_f64, -other, f64::MAX),
            checked(0.0_f64, f64::MIN, other),
        );
        if infinite {
            let refused = refused(RangeRule::Width);
            assert_eq!((under, over), (refused, refused), "{other:e}");
        } else {
            assert_eq!(
                (under, over),
                (
                    Ok([0, (-other).to_bits(), f64::MAX.to_bits()]),
                    Ok([0, f64::MIN.to_bits(), other.to_bits()])
                ),
                "{other:e}"
            );
        }
    }
    assert_eq!(
        checked(f64::NAN, f64::NAN, 1.0_f64),
        refused(RangeRule::NotFinite(Bound::Minimum)),
        "the range refused first"
    );
    assert_eq!(
        checked(f64::NAN, f64::MIN, f64::MAX),
        refused(RangeRule::Width),
        "the width before the default"
    );
}

/// The width decided in integers is the subtraction of a host that rounds to nearest, as a
/// test's does, over the edges of every step it takes and over drawn bounds.
#[test]
fn decides_the_width_as_the_subtraction_rounded_to_nearest() {
    let mut bounds = vec![0.0_f64, SMALLEST, 1.0_f64, f64::MAX];
    // Each exponent near the two shifts' ends and the halfway's, and the largest, with the
    // edges of its significands.
    for exponent in (1_988_u64..=1_998).chain(2_040..=2_046) {
        for fraction in [
            0,
            1,
            2,
            0x7_ffff_ffff_ffff,
            0x8_0000_0000_0000,
            0xf_ffff_ffff_fffe,
            0xf_ffff_ffff_ffff,
        ] {
            bounds.push(f64::from_bits((exponent << 52) | fraction));
        }
    }
    let mut state = 1_u64;
    for _ in 0_u8..200 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let drawn = f64::from_bits((2_044 + state % 3) << 52 | state >> 12);
        bounds.push(drawn);
    }
    let mut counted = [0_u32; 2];
    for &below in &bounds {
        for &above in &bounds {
            let infinite = !(above + below).is_finite();
            let expected = if infinite {
                refused(RangeRule::Width)
            } else {
                Ok([0, (-below).to_bits(), above.to_bits()])
            };
            assert_eq!(
                checked(0.0_f64, -below, above),
                expected,
                "[-{below:e}, {above:e}]"
            );
            counted[usize::from(infinite)] += 1;
        }
    }
    assert!(
        counted.iter().all(|&count| count > 5_000),
        "the control: both answers, {counted:?}"
    );
    // Bounds of one sign are never too far apart.
    for &bound in &bounds {
        assert_eq!(
            checked(bound, bound, f64::MAX),
            Ok([bound.to_bits(), bound.to_bits(), f64::MAX.to_bits()]),
            "[{bound:e}, the largest]"
        );
    }
}

/// The answers `answer` gives under every host mode that traps nothing (`fpenv`'s modes:
/// each rounding, flush-to-zero and denormals-are-zero, and the other fields), each compared
/// with its answer in the default mode; a control in the same modes shows that some round a
/// subtraction beyond binary64 to a finite number and some flush a subnormal result, so that
/// the comparison runs where a mode could change an answer.
#[expect(
    clippy::disallowed_methods,
    reason = "the range rule's answers are compared under forced host modes on purpose, through this helper only"
)]
fn alike_under_every_host_mode<R: PartialEq + core::fmt::Debug>(
    what: &str,
    answer: impl Fn() -> Vec<R>,
) {
    let expected = answer();
    let mut seen = [0_u32; 2];
    for host in fpenv::host::every_host_mode().filter(|&mode| !fpenv::host::traps(mode)) {
        let (_, (given, width, half)) = fpenv::host::as_host(host, || {
            (
                answer(),
                core::hint::black_box(f64::MAX) - core::hint::black_box(f64::MIN),
                core::hint::black_box(f64::MIN_POSITIVE) / core::hint::black_box(2.0_f64),
            )
        });
        // The first answer that differs, with its position, rather than every answer.
        let first = given
            .iter()
            .zip(&expected)
            .enumerate()
            .find(|(_, (forced, default))| forced != default);
        assert_eq!(
            (given.len(), first),
            (expected.len(), None),
            "{what} under the host mode {host:#x}: the answers, and the first that differs \
             from the default mode's"
        );
        seen[0] = seen[0].saturating_add(u32::from(width.is_finite()));
        seen[1] = seen[1].saturating_add(u32::from(half.to_bits() == 0));
    }
    assert!(
        seen.iter().all(|&count| count > 0),
        "the control: a width rounded to a finite number, a subnormal flushed, {seen:?}"
    );
}

/// The values at the edges of every rule of a range: zeros of both signs, 2^-126 and the
/// subnormal numbers below it, the bounds of the widest ranges and of the tie at 2^1024,
/// the infinities, and NaN of three payloads and both signs.
fn edges() -> [f64; 20] {
    let half = f64::from_bits(0x7fe0_0000_0000_0000);
    let tie = f64::from_bits(0x7c90_0000_0000_0000);
    [
        0.0,
        -0.0,
        SMALLEST,
        -SMALLEST,
        SMALLEST.next_down(),
        -f64::from_bits(1),
        1.0,
        -1.0,
        half,
        -half,
        half.next_down(),
        tie,
        -tie.next_up(),
        f64::MAX,
        f64::MIN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        f64::from_bits(0xfff0_0000_0000_0001),
        f64::from_bits(0x7ff4_0000_0000_0000),
    ]
}

/// No floating-point mode of a host changes what the range rule decides, nor what a range
/// accepts, nor the values a box type is given or driven by: every answer under a forced
/// mode is the default mode's (finding D2-1 of the third deep review of #12 block 3). A
/// width decided by the subtraction, `(maximum - minimum).is_finite()`, passes the tests
/// above and fails here: a host rounding toward zero or down takes the widest ranges as
/// finite.
#[test]
fn answers_alike_under_every_host_mode() {
    let edges = edges();
    alike_under_every_host_mode("the range rule and what a range accepts", || {
        let mut answers = Vec::new();
        for &minimum in &edges {
            for &maximum in &edges {
                for default_value in [
                    0.0_f64,
                    -0.0_f64,
                    SMALLEST.next_down(),
                    -f64::from_bits(1),
                    1.0_f64,
                    f64::NAN,
                ] {
                    let given = (
                        core::hint::black_box(default_value),
                        core::hint::black_box(minimum),
                        core::hint::black_box(maximum),
                    );
                    let accepted =
                        ParamSpec::new("p", "p", given.0, given.1, given.2).map(|param| {
                            edges.map(|value| param.accepts(core::hint::black_box(value)))
                        });
                    answers.push((checked(given.0, given.1, given.2), accepted));
                }
            }
        }
        answers
    });
    alike_under_every_host_mode("the values of a box type", || {
        let mut answers = Vec::new();
        // Every pair of edges for the box type of two parameters, every edge for each of one.
        let pairs = edges
            .iter()
            .flat_map(|&first| edges.iter().map(move |&second| (&TWO, vec![first, second])));
        let singles = [&TINY, &FAR]
            .into_iter()
            .flat_map(|spec| edges.iter().map(move |&value| (spec, vec![value])));
        for (spec, given) in pairs.chain(singles) {
            let values: Vec<Binary64> = given
                .into_iter()
                .map(|value| Binary64::new(core::hint::black_box(value)))
                .collect();
            let blocks: Vec<[Binary64; 64]> = values.iter().map(|&value| [value; 64]).collect();
            answers.push((
                ParamValues::of(spec, &values).map(|values| bits(&values)),
                DrivenValues::of(spec, blocks).map(|driven| {
                    driven
                        .blocks
                        .iter()
                        .flatten()
                        .map(|value| value.raw().to_bits())
                        .collect::<Vec<u64>>()
                }),
            ));
        }
        answers
    });
}

/// Each refusal's one text, whole: what `param!` fails to compile with and what the error
/// displays after the parameter's name.
#[test]
fn says_why_a_parameter_is_refused() {
    for (rule, reason) in [
        (
            RangeRule::NotFinite(Bound::Minimum),
            "its minimum is not finite",
        ),
        (
            RangeRule::NotFinite(Bound::Maximum),
            "its maximum is not finite",
        ),
        (
            RangeRule::Unreachable(Bound::Minimum),
            "its minimum is below 2^-126 in magnitude but not zero: no value reaches it",
        ),
        (
            RangeRule::Unreachable(Bound::Maximum),
            "its maximum is below 2^-126 in magnitude but not zero: no value reaches it",
        ),
        (RangeRule::Reversed, "its minimum is above its maximum"),
        (
            RangeRule::Width,
            "its width, its maximum less its minimum, is not finite in binary64",
        ),
        (
            RangeRule::Default,
            "its default, flushed, is not within its range",
        ),
        (
            RangeRule::Ramp,
            "its ramp is longer than the longest, MAX_RAMP_MICROSECONDS",
        ),
        (
            RangeRule::Floor,
            "its floor is not finite, is below 2^-126 or is above its largest magnitude",
        ),
        (
            RangeRule::Ratio,
            "the ratio of its largest magnitude to its least, or to its floor, is above 2^1021",
        ),
    ] {
        let refused = ParamSpecError { name: "gain", rule };
        assert_eq!(
            (refused.name(), refused.rule(), refused.reason()),
            ("gain", rule, reason),
            "{refused:?}"
        );
        assert_eq!(
            format!("{refused}"),
            format!("parameter \"gain\": {reason}"),
            "{refused:?}"
        );
    }
}

#[test]
fn takes_each_value_picked_its_range_accepts_else_the_default() {
    // `a` accepts -1 to 2 (default 0.5), `b` 0 to 20,000 (default 440).
    let picked = |pick: &dyn Fn(&ParamSpec) -> f64| bits(&ParamValues::within(&TWO, pick));
    assert_eq!(
        picked(&|param| if param.name() == "a" {
            -0.0_f64
        } else {
            3.0e4_f64
        }),
        [0x8000_0000_0000_0000, 440.0_f64.to_bits()],
        "-0 kept bit for bit, 30,000 beyond b's range: its default"
    );
    assert_eq!(
        picked(&|_| SMALLEST),
        [SMALLEST.to_bits(); 2],
        "the smallest normal binary32, within both"
    );
    assert_eq!(
        picked(&|_| 0.1_f64),
        [0x3fb9_9999_9999_999a; 2],
        "a binary64 value no binary32 holds, kept bit for bit"
    );
    assert_eq!(
        picked(&|_| -SMALLEST),
        [(-SMALLEST).to_bits(), 440.0_f64.to_bits()],
        "below b's range: its default"
    );
    assert_eq!(
        picked(&|_| -1e-300_f64),
        [0x8000_0000_0000_0000; 2],
        "below 2^-126 in magnitude a zero of its sign, which both accept"
    );
    assert_eq!(
        picked(&|_| f64::NAN),
        [0.5_f64.to_bits(), 440.0_f64.to_bits()],
        "NaN: the defaults"
    );
    assert_eq!(
        bits(&ParamValues::within(&TINY, |_| 2.0_f64)),
        [0x8000_0000_0000_0000],
        "a default below 2^-126 in magnitude, flushed"
    );
    let mut names = Vec::new();
    let mut count = 0.0_f64;
    let counted = ParamValues::within(&TWO, |param| {
        names.push(param.name());
        count += 1.0_f64;
        count
    });
    assert_eq!(
        (names, bits(&counted)),
        (vec!["a", "b"], vec![1.0_f64.to_bits(), 2.0_f64.to_bits()]),
        "picked once per parameter, in order"
    );
    assert!(
        Spec::ptr_eq(ParamValues::within(&TWO, |_| 0.0_f64).spec(), &TWO),
        "of its box type"
    );
}

#[test]
fn drives_with_values_within_their_range_only_flushed_first() {
    let below = SMALLEST.next_down();
    let mut first: [Binary64; 64] = [Binary64::new(0.25); 64];
    first[0] = Binary64::new(-0.0);
    first[1] = Binary64::new(below);
    first[2] = Binary64::new(-1e-300);
    first[3] = Binary64::new(0.1);
    first[63] = Binary64::new(2.0);
    let mut second = [Binary64::new(20_000.0); 64];
    second[5] = Binary64::new(SMALLEST);
    let driven = DrivenValues::of(&TWO, vec![first, second]).expect("within range");
    assert!(Spec::ptr_eq(driven.spec(), &TWO), "of its box type");
    let given: Vec<Vec<u64>> = driven
        .blocks
        .iter()
        .map(|block| block.iter().map(|value| value.raw().to_bits()).collect())
        .collect();
    let mut expected_a = vec![0.25_f64.to_bits(); 64];
    expected_a[..4].copy_from_slice(&[
        0x8000_0000_0000_0000,
        0,
        0x8000_0000_0000_0000,
        0x3fb9_9999_9999_999a,
    ]);
    expected_a[63] = 2.0_f64.to_bits();
    let mut expected_b = vec![20_000.0_f64.to_bits(); 64];
    expected_b[5] = SMALLEST.to_bits();
    assert_eq!(
        given,
        vec![expected_a, expected_b],
        "below 2^-126 in magnitude a zero of its sign, every other value kept bit for bit"
    );
    for (count, blocks) in [
        (0, vec![]),
        (1, vec![first]),
        (3, vec![first, second, second]),
    ] {
        assert_eq!(
            DrivenValues::of(&TWO, blocks).map(|_| ()),
            Err(ParamError::Blocks {
                spec: Spec::clone(&TWO),
                expected: 2,
                given: count,
            }),
            "{count} blocks"
        );
    }
    for (frame, value, refused) in [
        (0, f64::NAN, f64::NAN),
        (63, 2.0_f64.next_up(), 2.0_f64.next_up()),
        (17, (-1.0_f64).next_down(), (-1.0_f64).next_down()),
        (40, f64::INFINITY, f64::INFINITY),
    ] {
        let mut wrong = first;
        wrong[frame] = Binary64::new(value);
        let mut also = second;
        also[0] = Binary64::new(-1.0);
        assert_eq!(
            DrivenValues::of(&TWO, vec![wrong, also]).map(|_| ()),
            Err(ParamError::DrivenOutOfRange {
                spec: Spec::clone(&TWO),
                param: 0,
                frame,
                bits: refused.to_bits(),
                minimum: (-1.0_f64).to_bits(),
                maximum: 2.0_f64.to_bits(),
            }),
            "{value} at frame {frame}: the first parameter's refusal first"
        );
    }
}

/// Two frames refused: the first is told.
#[test]
fn refuses_the_first_of_two_driven_frames_out_of_range() {
    let first = [Binary64::new(0.25); 64];
    let second = [Binary64::new(20_000.0); 64];
    let mut twice = first;
    twice[40] = Binary64::new(f64::INFINITY);
    twice[17] = Binary64::new(-3.0);
    assert_eq!(
        DrivenValues::of(&TWO, vec![twice, second]).map(|_| ()),
        Err(ParamError::DrivenOutOfRange {
            spec: Spec::clone(&TWO),
            param: 0,
            frame: 17,
            bits: (-3.0_f64).to_bits(),
            minimum: (-1.0_f64).to_bits(),
            maximum: 2.0_f64.to_bits(),
        }),
        "the first of two frames refused"
    );
    let mut wrong = second;
    wrong[9] = Binary64::new(-SMALLEST);
    assert_eq!(
        DrivenValues::of(&TWO, vec![first, wrong]).map(|_| ()),
        Err(ParamError::DrivenOutOfRange {
            spec: Spec::clone(&TWO),
            param: 1,
            frame: 9,
            bits: (-SMALLEST).to_bits(),
            minimum: 0.0_f64.to_bits(),
            maximum: 20_000.0_f64.to_bits(),
        }),
        "-2^-126, below b's range"
    );
}

/// On a thread whose stack is half of one block of the largest engine block, whatever stack
/// the test's threads are given (`RUST_MIN_STACK`): a block made on the stack overflows it.
#[test]
fn drives_with_picked_values_at_the_largest_engine_block() {
    const LAST: usize = crate::MAX_ENGINE_BLOCK - 1;
    const BLOCK: usize = size_of::<Block<Binary64, { crate::MAX_ENGINE_BLOCK }>>();
    assert_eq!(
        BLOCK,
        8 * 1_048_576,
        "a block of 2^20 binary64 values, 8 MiB"
    );
    let picked = std::thread::Builder::new()
        .stack_size(BLOCK / 2)
        .spawn(|| {
            let driven = DrivenValues::<{ crate::MAX_ENGINE_BLOCK }>::within(
                &TOLD,
                |_, _, frame| match frame {
                    0 => 2.0_f64,
                    LAST => 3.0_f64,
                    _ => 4.0_f64,
                },
            );
            driven.blocks.first().map(|block| {
                [block[0], block[1], block[LAST - 1], block[LAST]]
                    .map(|value| value.raw().to_bits())
            })
        })
        .expect("a thread")
        .join()
        .expect("no panic");
    assert_eq!(
        picked,
        Some([2.0_f64, 4.0_f64, 4.0_f64, 3.0_f64].map(f64::to_bits)),
        "frame by frame, to the last"
    );
}

#[test]
fn drives_with_each_value_picked_its_range_accepts_else_the_default() {
    // `a` accepts -1 to 2 (default 0.5), `b` 0 to 20,000 (default 440).
    let mut calls = Vec::new();
    let driven = DrivenValues::<4>::within(&TWO, |index, param, frame| {
        calls.push((index, param.name(), frame));
        match (index, frame) {
            (0, 0) => -0.0_f64,
            (0, 1) => 2.0_f64.next_up(),
            (0, 2) => -1e-300_f64,
            (0, _) => 0.1_f64,
            (_, 0) => f64::NAN,
            (_, 1) => SMALLEST,
            (_, 2) => -SMALLEST,
            (_, _) => 20_000.0_f64,
        }
    });
    assert_eq!(
        calls,
        [
            (0, "a", 0),
            (0, "a", 1),
            (0, "a", 2),
            (0, "a", 3),
            (1, "b", 0),
            (1, "b", 1),
            (1, "b", 2),
            (1, "b", 3),
        ],
        "picked once per parameter and frame, parameter by parameter"
    );
    let given: Vec<Vec<u64>> = driven
        .blocks
        .iter()
        .map(|block| block.iter().map(|value| value.raw().to_bits()).collect())
        .collect();
    assert_eq!(
        given,
        [
            vec![
                0x8000_0000_0000_0000,
                0.5_f64.to_bits(),
                0x8000_0000_0000_0000,
                0x3fb9_9999_9999_999a,
            ],
            vec![
                440.0_f64.to_bits(),
                SMALLEST.to_bits(),
                440.0_f64.to_bits(),
                20_000.0_f64.to_bits(),
            ],
        ],
        "-0 and 0.1 kept bit for bit, -1e-300 a zero of its sign, NaN and values beyond a \
         range their default"
    );
    assert!(Spec::ptr_eq(driven.spec(), &TWO), "of its box type");
    let tiny = DrivenValues::<2>::within(&TINY, |_, _, _| 2.0_f64);
    let flushed: Vec<[u64; 2]> = tiny
        .blocks
        .iter()
        .map(|block| block.map(|value| value.raw().to_bits()))
        .collect();
    assert_eq!(
        flushed,
        [[0x8000_0000_0000_0000; 2]],
        "a default below 2^-126 in magnitude, flushed to a zero of its sign"
    );
}

/// A used instance, refilled, against a fresh one: each value of the first fill differs from
/// the second's, so that a refill leaving any frame or parameter as it was shows.
#[test]
fn refills_a_used_instance_as_a_fresh_one_is_made() {
    // `a` accepts -1 to 2 (default 0.5), `b` 0 to 20,000 (default 440).
    let second = |index: usize, frame: usize| match (index, frame) {
        (0, 0) => -0.0_f64,
        (0, 1) => 2.0_f64.next_up(),
        (0, 2) => -1e-300_f64,
        (0, _) => 0.1_f64,
        (_, 0) => f64::NAN,
        (_, 1) => SMALLEST,
        (_, 2) => -SMALLEST,
        (_, _) => 20_000.0_f64,
    };
    let bits = |driven: &DrivenValues<4>| -> Vec<[u64; 4]> {
        driven
            .blocks
            .iter()
            .map(|block| block.map(|value| value.raw().to_bits()))
            .collect()
    };
    let mut used = DrivenValues::<4>::within(
        &TWO,
        |index, _, _| {
            if index == 0 { 1.5_f64 } else { 7.0_f64 }
        },
    );
    assert_eq!(
        bits(&used),
        [[1.5_f64.to_bits(); 4], [7.0_f64.to_bits(); 4]],
        "the first fill, apart from every value of the second"
    );
    let mut refilled = Vec::new();
    used.refill(|index, param, frame| {
        refilled.push((index, param.name(), frame));
        second(index, frame)
    });
    let mut made = Vec::new();
    let fresh = DrivenValues::<4>::within(&TWO, |index, param, frame| {
        made.push((index, param.name(), frame));
        second(index, frame)
    });
    assert_eq!(refilled, made, "the same calls, in the same order");
    assert_eq!(
        bits(&used),
        [
            [
                0x8000_0000_0000_0000,
                0.5_f64.to_bits(),
                0x8000_0000_0000_0000,
                0x3fb9_9999_9999_999a,
            ],
            [
                440.0_f64.to_bits(),
                SMALLEST.to_bits(),
                440.0_f64.to_bits(),
                20_000.0_f64.to_bits(),
            ],
        ],
        "every value written as within writes it"
    );
    assert_eq!(bits(&used), bits(&fresh), "as a fresh one, bit for bit");
    assert!(Spec::ptr_eq(used.spec(), &TWO), "of its box type still");
}

#[test]
fn keeps_the_box_type_its_values_were_checked_against() {
    let given = ParamValues::of(&TWO, &wide([0.25_f64, 1000.0_f64])).expect("within range");
    assert!(Spec::ptr_eq(given.spec(), &TWO), "of");
    assert!(
        Spec::ptr_eq(ParamValues::defaults(&FIVE).spec(), &FIVE),
        "defaults"
    );
    assert!(
        Spec::ptr_eq(ParamValues::flushed(&NONE, vec![]).spec(), &NONE),
        "flushed"
    );
}

/// A box type whose instance outputs its parameter value then the sample rate in
/// hertz, frame by frame, so that a test sees what it was created with. Its driven body
/// outputs the values it is driven by instead: a probe whose bodies differ on purpose, never
/// held to the driven laws.
#[derive(Debug)]
struct Told([f64; 2]);

impl<S: Sample, const N: usize> Object<S, N> for Told {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            for (sample, &value) in output.iter_mut().zip(self.0.iter()) {
                *sample = S::from_binary64(Binary64::new(value));
            }
        }
    }
}

impl<S: Sample, const N: usize> Driven<S, N, 1> for Told {
    fn set(&mut self, values: Values<1>) {
        let [value] = values.get();
        let [held, _rate] = &mut self.0;
        *held = value.raw();
    }

    /// Outputs the values it is driven by, frame by frame.
    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 1>,
    ) {
        let [values] = driving.blocks();
        for output in outputs {
            *output = values.map(S::from_binary64);
        }
    }
}

impl Create<1> for Told {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_EVENT: u16 = 7;
    const EVENTS_PER_FRAME: u16 = 3;
    const PARAMS: &'static [ParamSpec; 1] = &[crate::param!("v", "v", 1.0, 0.0, 1_000.0)];

    fn create<S: Sample, const N: usize>(
        rate: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [value] = values.get();
        Self([value.raw(), f64::from(rate.hz())])
    }
}

/// The box type of [`Told`], of one parameter from 0 to 1,000.
static TOLD: LazyLock<Spec> = LazyLock::new(|| Spec::new(mute::<Told, 1>("told~")));

/// The first two frames of the instance computing in `S` that `values` create, at 8 kHz,
/// through the virtual table.
fn created<S: crate::host::Raw>(values: &ParamValues) -> [u64; 2] {
    let rate = SampleRate::new(8_000).expect("valid rate");
    let mut out = [S::SILENCE];
    <Box<dyn BoxInstance<S>> as Dispatch<S>>::create(rate, values)
        .expect("a test build holds every engine block")
        .process(&[], &mut out);
    let [first, second, ..] = out[0];
    [first.bits(), second.bits()]
}

#[test]
fn an_instance_takes_its_parameters_by_either_way_and_no_other_number_of_them() {
    let rate = SampleRate::new(8_000).expect("valid rate");
    let mut told = <Box<dyn BoxInstance<Binary64>> as Dispatch<Binary64>>::create(
        rate,
        &ParamValues::defaults(&TOLD),
    )
    .expect("a test build holds every engine block");
    let given = ParamValues::flushed(&TOLD, vec![Binary64::new(3.0)]);
    assert!(told.receive(&given), "its one value");
    let mut out = [Binary64::SILENCE];
    told.process(&[], &mut out);
    assert_eq!(
        out[0][0].raw().to_bits(),
        3.0_f64.to_bits(),
        "the value set"
    );
    let ramp: [Binary64; 64] = core::array::from_fn(|frame| {
        Binary64::new(f64::from(u8::try_from(frame).expect("below 64")))
    });
    let driven = DrivenValues::of(&TOLD, vec![ramp]).expect("within range");
    assert!(
        told.run_driven(&[], &mut out, &driven),
        "its one block of values"
    );
    assert_eq!(
        out[0].map(|sample| sample.raw().to_bits()),
        ramp.map(|value| value.raw().to_bits()),
        "a value per frame"
    );
    // Another number of values, or of blocks (those of another box type): refused, with
    // nothing done.
    for (count, spec) in [(0, &NONE), (2, &TWO)] {
        let wrong = ParamValues::flushed(&TOLD, vec![Binary64::new(9.0); count]);
        assert!(!told.receive(&wrong), "{count} values");
        let before = out;
        let blocks = DrivenValues::of(spec, vec![[Binary64::ZERO; 64]; count]).expect("zeros");
        assert!(!told.run_driven(&[], &mut out, &blocks), "{count} blocks");
        assert_eq!(
            out[0].map(|sample| sample.raw().to_bits()),
            before[0].map(|sample| sample.raw().to_bits()),
            "nothing written"
        );
    }
    told.process(&[], &mut out);
    assert_eq!(
        out[0][0].raw().to_bits(),
        3.0_f64.to_bits(),
        "the value it had"
    );
    // A box without parameters has nothing to be driven by: it renders as it would.
    let mut none = <Box<dyn BoxInstance<Binary64>> as Dispatch<Binary64>>::create(
        rate,
        &ParamValues::defaults(&NONE),
    )
    .expect("a test build holds every engine block");
    assert!(none.receive(&ParamValues::defaults(&NONE)), "no value");
    let nothing = DrivenValues::of(&NONE, vec![]).expect("no parameter");
    assert!(
        none.run_driven(&[], &mut [], &nothing),
        "no block of values"
    );
    assert!(
        !none.run_driven(&[], &mut [], &driven),
        "a block it has no parameter for"
    );
}

/// The cheat of the second deep review of #12 block 3 ("3a"), finding D14-1: values checked
/// against another box type of as many parameters, outside the instance's own ranges, taken
/// by its bodies as its own; and those of a second `Arc` of the instance's own spec, of equal
/// content, which is another box type all the same.
#[test]
fn an_instance_refuses_the_values_of_another_box_type_of_as_many_parameters() {
    let rate = SampleRate::new(8_000).expect("valid rate");
    let mut told = <Box<dyn BoxInstance<Binary64>> as Dispatch<Binary64>>::create(
        rate,
        &ParamValues::defaults(&TOLD),
    )
    .expect("a test build holds every engine block");
    let mut out = [Binary64::SILENCE];
    told.process(&[], &mut out);
    let before = out[0].map(|sample| sample.raw().to_bits());
    // -0.5: a value of tiny~'s range, outside told~'s, as many as told~ has.
    let other = ParamValues::of(&TINY, &[Binary64::new(-0.5)]).expect("within tiny~'s range");
    assert!(!told.receive(&other), "tiny~'s value");
    let blocks = DrivenValues::of(&TINY, vec![[Binary64::new(-0.5); 64]]).expect("within range");
    assert!(
        !told.run_driven(&[], &mut out, &blocks),
        "tiny~'s block of values"
    );
    // A second `Arc` of told~'s very spec: another box type, of equal content.
    let twin = Spec::new(mute::<Told, 1>("told~"));
    let twin_values = ParamValues::of(&twin, &[Binary64::new(3.0)]).expect("within range");
    assert!(!told.receive(&twin_values), "the twin's value");
    let twin_blocks =
        DrivenValues::of(&twin, vec![[Binary64::new(3.0); 64]]).expect("within range");
    assert!(
        !told.run_driven(&[], &mut out, &twin_blocks),
        "the twin's block of values"
    );
    assert_eq!(
        out[0].map(|sample| sample.raw().to_bits()),
        before,
        "nothing written"
    );
    told.process(&[], &mut out);
    assert_eq!(
        out[0].map(|sample| sample.raw().to_bits()),
        before,
        "the value it had"
    );
}

#[test]
fn an_instance_shows_the_name_of_its_box_type_and_its_state() {
    assert_eq!(
        format!("{:?}", Typed::<_, 1>::new(&TOLD, Told([1.0_f64, 2.0_f64]))),
        "Typed { box_type: \"told~\", instance: Told([1.0, 2.0]) }"
    );
}

/// A box type without parameters that writes its input's frame number into its outlet,
/// plus the input: what a body that writes nothing, or another body, would not give.
#[derive(Debug)]
struct Counting(f64);

impl<S: Sample, const N: usize> Object<S, N> for Counting {
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for (output, input) in outputs.iter_mut().zip(inputs) {
            for (out, value) in output.iter_mut().zip(input) {
                *out = S::from_binary64(Binary64::new(self.0 + value.to_binary64().raw()));
                self.0 += 1.0_f64;
            }
        }
    }
}

impl Create<0> for Counting {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self(0.5)
    }
}

/// The box type of [`Counting`], of an inlet and an outlet.
static COUNTING: LazyLock<Spec> = LazyLock::new(|| {
    Spec::new(ObjectSpec::new::<Counting, 0>(
        "counting~",
        "counts its frames",
        &[PortSpec {
            name: Cow::Borrowed("in"),
            description: Cow::Borrowed("a signal"),
            kind: crate::PortKind::Signal,
        }],
        &[PortSpec {
            name: Cow::Borrowed("out"),
            description: Cow::Borrowed("a count"),
            kind: crate::PortKind::Signal,
        }],
        &[],
        AlgorithmVersion::FIRST,
    ))
});

#[test]
fn drives_a_box_without_parameters_by_its_one_body() {
    let rate = SampleRate::new(8_000).expect("valid rate");
    let create = || {
        <Box<dyn BoxInstance<Binary64>> as Dispatch<Binary64>>::create(
            rate,
            &ParamValues::defaults(&COUNTING),
        )
        .expect("a test build holds every engine block")
    };
    let (mut driven, mut steady) = (create(), create());
    let input: [Binary64; 64] = core::array::from_fn(|frame| {
        Binary64::new(f64::from(u8::try_from(frame).expect("below 64")) * 0.25_f64)
    });
    let none = DrivenValues::of(&COUNTING, vec![]).expect("no parameter");
    for block in 0..2_u8 {
        let mut out = [[Binary64::new(f64::NAN); 64]];
        let mut expected = out;
        assert!(
            driven.run_driven(&[input], &mut out, &none),
            "block {block}"
        );
        steady.process(&[input], &mut expected);
        let first = f64::from(block) * 64.0_f64 + 0.5_f64;
        assert_eq!(
            out[0].map(|sample| sample.raw().to_bits()),
            core::array::from_fn::<u64, 64, _>(|frame| {
                let at = f64::from(u8::try_from(frame).expect("below 64"));
                (first + at + at * 0.25_f64).to_bits()
            }),
            "block {block}: its count and its input, every frame written"
        );
        assert_eq!(
            out[0].map(|sample| sample.raw().to_bits()),
            expected[0].map(|sample| sample.raw().to_bits()),
            "block {block}: the bits of its steady body"
        );
    }
}

#[test]
fn takes_its_parameters_and_instances_from_its_type() {
    const IN: PortSpec = PortSpec {
        name: Cow::Borrowed("in"),
        description: Cow::Borrowed("a signal"),
        kind: crate::PortKind::Signal,
    };
    const OUT: PortSpec = PortSpec {
        name: Cow::Borrowed("out"),
        description: Cow::Borrowed("the signal"),
        kind: crate::PortKind::Signal,
    };
    // Built at run time, not in a constant, so that the constructor runs in the tests.
    let spec = Spec::new(ObjectSpec::new::<Told, 1>(
        "told2~",
        "tells its value",
        &[IN],
        &[OUT, IN],
        &[Capability::AudioOutput],
        AlgorithmVersion::FIRST.next(),
    ));
    assert_eq!(
        (spec.name(), spec.description()),
        ("told2~", "tells its value"),
        "name and description as given"
    );
    assert_eq!(
        (spec.inlets(), spec.outlets()),
        (&[IN][..], &[OUT, IN][..]),
        "ports as given, in order"
    );
    assert_eq!(
        spec.capabilities(),
        [Capability::AudioOutput],
        "capabilities"
    );
    assert_eq!(spec.algorithm_version().get(), 2, "its version");
    assert_eq!(
        spec.params(),
        [crate::param!("v", "v", 1.0, 0.0, 1_000.0)],
        "the parameters of its type"
    );
    assert_eq!(
        created::<Binary64>(&ParamValues::of(&spec, &wide([250.0_f64])).expect("within range")),
        [250.0_f64.to_bits(), 8_000.0_f64.to_bits()],
        "the instances of its type"
    );
}

/// A spec built at run time from owned texts ([`ObjectSpec::loaded`]) holds them as given,
/// and its type's parameters, mode and instances, as [`ObjectSpec::new`] builds one.
#[test]
fn holds_the_owned_texts_of_a_spec_loaded_at_run_time() {
    let port = |name: &str, description: &str| PortSpec {
        name: Cow::Owned(String::from(name)),
        description: Cow::Owned(String::from(description)),
        kind: crate::PortKind::Signal,
    };
    let spec = Spec::new(ObjectSpec::loaded::<Told, 1>(
        String::from("loaded~"),
        String::from("tells its value, loaded"),
        vec![port("in", "a signal")],
        vec![port("out", "the signal"), port("again", "the signal again")],
        vec![Capability::AudioOutput],
        AlgorithmVersion::FIRST.next().next(),
    ));
    assert_eq!(
        (spec.name(), spec.description()),
        ("loaded~", "tells its value, loaded"),
        "name and description as given"
    );
    assert_eq!(
        (spec.inlets(), spec.outlets()),
        (
            &[port("in", "a signal")][..],
            &[port("out", "the signal"), port("again", "the signal again")][..]
        ),
        "ports as given, in order"
    );
    assert_eq!(
        spec.capabilities(),
        [Capability::AudioOutput],
        "capabilities"
    );
    assert_eq!(spec.algorithm_version().get(), 3, "its version");
    assert_eq!(spec.mode(), crate::BoxMode::LiveCapable, "its type's mode");
    assert_eq!(
        spec.events_per_event(),
        7,
        "its type's emissions per event received"
    );
    assert_eq!(
        spec.events_per_frame(),
        3,
        "its type's own emissions per frame"
    );
    assert_eq!(
        spec.params(),
        [crate::param!("v", "v", 1.0, 0.0, 1_000.0)],
        "the parameters of its type"
    );
    assert_eq!(
        created::<Binary64>(&ParamValues::of(&spec, &wide([250.0_f64])).expect("within range")),
        [250.0_f64.to_bits(), 8_000.0_f64.to_bits()],
        "the instances of its type"
    );
    assert_eq!(
        ParamValues::of(&spec, &wide([1_000.5_f64]))
            .map(|values| bits(&values))
            .map_err(|refused| refused.to_string()),
        Err(String::from(
            "parameter \"v\" of box type \"loaded~\": 1000.5 is not within [0.0, 1000.0]"
        )),
        "its refusals say its owned name"
    );
}

/// A refusal carries its box type's `Arc` and tells its names from it: equal to another only
/// of the same `Arc`, the same variant and every other field equal.
#[test]
fn tells_its_box_type_and_parameter_from_the_spec_it_carries() {
    let twin = Spec::new(mute::<Two, 2>("two~"));
    let out_of_range = |spec: &Spec, param: usize, bits: u64| ParamError::OutOfRange {
        spec: Spec::clone(spec),
        param,
        bits,
        minimum: 0,
        maximum: 1,
    };
    let driven = |param: usize, frame: usize| ParamError::DrivenOutOfRange {
        spec: Spec::clone(&TWO),
        param,
        frame,
        bits: 2,
        minimum: 0,
        maximum: 1,
    };
    let count = |expected: usize, given: usize| ParamError::Count {
        spec: Spec::clone(&TWO),
        expected,
        given,
    };
    let blocks = |expected: usize, given: usize| ParamError::Blocks {
        spec: Spec::clone(&TWO),
        expected,
        given,
    };
    assert_eq!(out_of_range(&TWO, 1, 2), out_of_range(&TWO, 1, 2), "equal");
    for (other, what) in [
        (out_of_range(&twin, 1, 2), "another Arc of equal content"),
        (out_of_range(&TWO, 0, 2), "another parameter"),
        (out_of_range(&TWO, 1, 3), "another value"),
        (
            ParamError::OutOfRange {
                spec: Spec::clone(&TWO),
                param: 1,
                bits: 2,
                minimum: 5,
                maximum: 1,
            },
            "another minimum",
        ),
        (
            ParamError::OutOfRange {
                spec: Spec::clone(&TWO),
                param: 1,
                bits: 2,
                minimum: 0,
                maximum: 5,
            },
            "another maximum",
        ),
        (driven(1, 0), "a driven value"),
    ] {
        assert_ne!(out_of_range(&TWO, 1, 2), other, "{what}");
    }
    assert_eq!(driven(1, 4), driven(1, 4), "driven, equal");
    assert_ne!(driven(1, 4), driven(1, 5), "driven, another frame");
    assert_ne!(driven(1, 4), driven(0, 4), "driven, another parameter");
    assert_eq!(count(2, 3), count(2, 3), "counts, equal");
    assert_ne!(count(2, 3), count(2, 4), "another count given");
    assert_ne!(count(2, 3), count(1, 3), "another count expected");
    assert_ne!(count(2, 3), blocks(2, 3), "values, not blocks");
    assert_eq!(blocks(2, 3), blocks(2, 3), "blocks, equal");
    assert_ne!(blocks(2, 3), blocks(2, 4), "another count of blocks");
    for (error, parameter) in [
        (count(2, 3), None),
        (blocks(2, 3), None),
        (out_of_range(&TWO, 0, 2), Some("a")),
        (out_of_range(&TWO, 1, 2), Some("b")),
        (driven(1, 0), Some("b")),
        (out_of_range(&TWO, 2, 2), None),
    ] {
        assert_eq!(
            (error.kind(), error.parameter()),
            ("two~", parameter),
            "{error}"
        );
        assert!(Spec::ptr_eq(error.spec(), &TWO), "{error}: its Arc");
    }
    assert_eq!(
        out_of_range(&TWO, 2, 2).to_string(),
        "parameter \"\" of box type \"two~\": 1e-323 is not within [0.0, 5e-324]",
        "a place without a parameter, which no refusal holds, names none"
    );
}

#[test]
fn creates_the_box_type_of_its_values() {
    let given = ParamValues::of(&TOLD, &wide([250.0_f64])).expect("within range");
    assert_eq!(
        created::<Binary64>(&given),
        [250.0_f64.to_bits(), 8_000.0_f64.to_bits()],
        "binary64: its factory, its value and the rate"
    );
    assert_eq!(
        created::<Binary32>(&given),
        [250.0_f32.to_bits(), 8_000.0_f32.to_bits()].map(u64::from),
        "binary32"
    );
    assert_eq!(
        created::<Binary64>(&ParamValues::defaults(&TOLD)),
        [1.0_f64.to_bits(), 8_000.0_f64.to_bits()],
        "its default"
    );
}

#[test]
fn are_errors_of_their_own() {
    let errors: [Box<dyn core::error::Error>; 2] = [
        Box::new(ParamSpecError {
            name: "gain",
            rule: RangeRule::Default,
        }),
        Box::new(ParamError::Count {
            spec: Spec::clone(&TWO),
            expected: 2,
            given: 1,
        }),
    ];
    for error in &errors {
        assert!(error.source().is_none(), "{error}: no cause of its own");
    }
    assert_eq!(
        errors.map(|error| format!("{error}")),
        [
            "parameter \"gain\": its default, flushed, is not within its range",
            "box type \"two~\" takes 2 parameter value(s), not 1",
        ],
        "said as they display"
    );
}

/// The binary64 after 2^895, the least magnitude whose ratio to 2^-126 is above the bound of
/// a ramp's ratios, 2^1021, written from its bits so that no computation of the code under
/// test gives it.
const OVER: f64 = f64::from_bits(0x77e0_0000_0000_0001);

/// 2^1021, the bound of a ramp's ratios, written from its bits: the largest magnitude whose
/// ratio to 1 a range may hold.
const BOUND: f64 = f64::from_bits(0x7fc0_0000_0000_0000);

/// The rule a spec of range `[minimum, maximum]` (its default its minimum) and kind `kind`
/// breaks, if any.
fn kind_verdict(minimum: f64, maximum: f64, kind: ParamKind) -> Option<RangeRule> {
    ParamSpec::of_kind("p", "x", minimum, minimum, maximum, kind)
        .err()
        .map(ParamSpecError::rule)
}

#[test]
fn takes_a_ramp_no_rate_refuses_only() {
    let longest = crate::MAX_RAMP_MICROSECONDS;
    // The constant is the longest ramp that lasts at most MAX_RAMP_FRAMES frames at the
    // highest rate: derived here from the conversion itself, one microsecond each side.
    let rate = SampleRate::new(SampleRate::MAX).expect("the highest rate");
    assert_eq!(
        crate::ramp_frames(longest, rate),
        Ok(crate::MAX_RAMP_FRAMES)
    );
    let next = longest.checked_add(1).expect("below u64::MAX");
    assert_eq!(
        crate::ramp_frames(next, rate),
        Err(crate::RampError::TooLong(crate::MAX_RAMP_FRAMES + 1))
    );
    let curves: [fn(u64) -> ParamKind; 2] =
        [ParamKind::linear, |ramp| ParamKind::exponential(ramp, None)];
    for curve in curves {
        assert_eq!(kind_verdict(0.0, 1.0, curve(0)), None, "no ramp");
        assert_eq!(kind_verdict(0.0, 1.0, curve(longest)), None, "the longest");
        assert_eq!(kind_verdict(0.0, 1.0, curve(next)), Some(RangeRule::Ramp));
        assert_eq!(
            kind_verdict(0.0, 1.0, curve(u64::MAX)),
            Some(RangeRule::Ramp)
        );
    }
    // A range the range rule refuses is refused for its range first.
    assert_eq!(
        kind_verdict(1.0, 0.0, ParamKind::linear(u64::MAX)),
        Some(RangeRule::Reversed)
    );
}

#[test]
fn takes_a_floor_from_2_to_the_minus_126_to_the_largest_magnitude_only() {
    let exponential = |floor| ParamKind::exponential(0, Some(floor));
    for (floor, expected) in [
        (SMALLEST, None),
        (
            f64::from_bits(SMALLEST.to_bits() - 1),
            Some(RangeRule::Floor),
        ),
        (0.0_f64, Some(RangeRule::Floor)),
        (-0.0_f64, Some(RangeRule::Floor)),
        (-0.5_f64, Some(RangeRule::Floor)),
        (2.0_f64, None),
        (
            f64::from_bits(2.0_f64.to_bits() + 1),
            Some(RangeRule::Floor),
        ),
        (f64::NAN, Some(RangeRule::Floor)),
        (f64::INFINITY, Some(RangeRule::Floor)),
    ] {
        // The largest magnitude is the minimum's here: -2.
        assert_eq!(
            kind_verdict(-2.0, 1.0, exponential(floor)),
            expected,
            "floor {floor:?}"
        );
    }
    // A floor of a range without zero is still held to it.
    assert_eq!(
        kind_verdict(1.0, 4.0, exponential(5.0_f64)),
        Some(RangeRule::Floor)
    );
    // Stepped, trigger and linear parameters have no floor to refuse, nor a ratio.
    for kind in [ParamKind::Stepped, ParamKind::Trigger, ParamKind::linear(0)] {
        assert_eq!(kind_verdict(0.0, f64::MAX, kind), None, "{kind:?}");
    }
}

#[test]
fn takes_an_exponential_range_whose_ratios_are_bounded_only() {
    let below = f64::from_bits(OVER.to_bits() - 1);
    let above = f64::from_bits(BOUND.to_bits() + 1);
    let none = ParamKind::exponential(0, None);
    for (minimum, maximum, expected) in [
        // Reaching zero: the least magnitude is 2^-126, so the binary64 after 2^895 is the
        // first refused.
        (0.0_f64, below, None),
        (0.0_f64, OVER, Some(RangeRule::Ratio)),
        (-OVER, 0.0_f64, Some(RangeRule::Ratio)),
        (-1.0_f64, below, None),
        (-below, 1.0_f64, None),
        // Without zero, the bound nearer zero is the least: from 1, 2^1021 is the last taken.
        (1.0_f64, BOUND, None),
        (1.0_f64, above, Some(RangeRule::Ratio)),
        (1.0_f64, f64::MAX, Some(RangeRule::Ratio)),
        (SMALLEST, below, None),
        (SMALLEST, OVER, Some(RangeRule::Ratio)),
        (-OVER, -SMALLEST, Some(RangeRule::Ratio)),
        (-BOUND, -1.0_f64, None),
        (-above, -1.0_f64, Some(RangeRule::Ratio)),
        // Finite in binary64, as the rule once took it, the ratio of the largest binary64 to
        // 2 is above the bound.
        (2.0_f64, f64::MAX, Some(RangeRule::Ratio)),
        (0.0_f64, 0.0_f64, None),
    ] {
        assert_eq!(
            kind_verdict(minimum, maximum, none),
            expected,
            "[{minimum:?}, {maximum:?}]"
        );
    }
    // The ratio to the floor: a range from 1 to 2^1021 holds no zero, but its floor is
    // held too.
    assert_eq!(
        kind_verdict(0.0, BOUND, ParamKind::exponential(0, Some(1.0_f64))),
        Some(RangeRule::Ratio),
        "reaching zero, 2^-126 is the least"
    );
    assert_eq!(
        kind_verdict(1.0, BOUND, ParamKind::exponential(0, Some(1.0_f64))),
        None
    );
    assert_eq!(
        kind_verdict(2.0, BOUND, ParamKind::exponential(0, Some(1.0_f64))),
        None,
        "a floor of 1 under 2^1021"
    );
    assert_eq!(
        kind_verdict(2.0, above, ParamKind::exponential(0, Some(1.0_f64))),
        Some(RangeRule::Ratio),
        "a floor of 1 under the binary64 after 2^1021, whose least is 2"
    );
    assert_eq!(
        kind_verdict(1.0, BOUND, ParamKind::exponential(0, Some(SMALLEST))),
        Some(RangeRule::Ratio),
        "a floor of 2^-126 under 2^1021"
    );
}

/// The values of `[minimum, maximum]` a ramp may start or end at: its bounds, zeros, the
/// least magnitudes and units, those within it.
fn values_in(minimum: f64, maximum: f64) -> Vec<f64> {
    [minimum, maximum, 0.0, -0.0, SMALLEST, -SMALLEST, 1.0, -1.0]
        .into_iter()
        .filter(|value| minimum <= *value && *value <= maximum)
        .collect()
}

#[test]
fn takes_no_exponential_spec_a_ramp_in_its_range_would_refuse() {
    // The rule's promise: a spec it accepts gives no ratio a ramp refuses, between two
    // values of its range or a value and its floor, in either direction.
    let edges = [
        0.0_f64,
        -0.0_f64,
        SMALLEST,
        -SMALLEST,
        1.0_f64,
        -1.0_f64,
        OVER,
        -OVER,
        f64::MAX,
        -f64::MAX,
    ];
    let floors = [
        None,
        Some(SMALLEST),
        Some(1.0_f64),
        Some(OVER),
        Some(f64::MAX),
    ];
    let mut accepted = 0_u32;
    for minimum in edges {
        for maximum in edges {
            for floor in floors {
                let kind = ParamKind::exponential(0, floor);
                if kind_verdict(minimum, maximum, kind).is_some() {
                    continue;
                }
                accepted += 1;
                for start in values_in(minimum, maximum) {
                    for target in values_in(minimum, maximum) {
                        assert!(
                            crate::Ramp::exponential(start, target, 3, floor).is_ok(),
                            "[{minimum:?}, {maximum:?}], floor {floor:?}: {start:?} to \
                             {target:?}"
                        );
                    }
                }
            }
        }
    }
    // The control: how many of the grid's specs the rule accepts, as an independent model
    // of it (in binary64, written apart in another language, which the tree does not keep)
    // counted them: fixed by review.
    assert_eq!(accepted, 75, "the specs the law tried");
}

#[test]
fn builds_a_continuous_linear_parameter_without_a_ramp_by_default() {
    assert_eq!(PARAM.kind(), ParamKind::linear(0));
    let spec = crate::param!("p", "x", 1.0, 0.0, 2.0, ParamKind::Trigger);
    assert_eq!(spec.kind(), ParamKind::Trigger);
    assert_eq!(
        ParamSpec::of_kind("p", "x", 1.0, 0.0, 2.0, ParamKind::Stepped)
            .map(|stepped| stepped.kind()),
        Ok(ParamKind::Stepped)
    );
    assert_eq!(
        ParamKind::exponential(5, Some(0.5_f64)),
        ParamKind::Continuous {
            curve: Curve::Exponential {
                floor: Some(0.5_f64)
            },
            ramp: 5
        }
    );
    assert_eq!(
        ParamKind::linear(7),
        ParamKind::Continuous {
            curve: Curve::Linear,
            ramp: 7
        }
    );
}

#[test]
fn compares_curves_by_the_bits_of_their_floors() {
    let exponential = |floor| Curve::Exponential { floor };
    assert_eq!(Curve::Linear, Curve::Linear);
    assert_eq!(exponential(None), exponential(None));
    assert_eq!(exponential(Some(f64::NAN)), exponential(Some(f64::NAN)));
    assert_ne!(exponential(Some(0.0_f64)), exponential(Some(-0.0_f64)));
    assert_ne!(exponential(Some(0.5_f64)), exponential(None));
    assert_ne!(exponential(None), exponential(Some(0.5_f64)));
    assert_ne!(Curve::Linear, exponential(None));
    assert_ne!(exponential(None), Curve::Linear);
}

#[test]
fn tells_parameters_apart_by_every_field_a_float_by_its_bits() {
    let spec = |name, description, default, minimum, maximum| {
        ParamSpec::new(name, description, default, minimum, maximum).expect("a valid range")
    };
    let one = spec("gain", "Gain", 0.0_f64, -1.0_f64, 1.0_f64);
    assert_eq!(
        one,
        spec("gain", "Gain", 0.0_f64, -1.0_f64, 1.0_f64),
        "the same"
    );
    for (changed, what) in [
        (
            spec("gain", "Gain", -0.0_f64, -1.0_f64, 1.0_f64),
            "a default of the other sign",
        ),
        (
            spec("gain", "Gain", 0.0_f64, -0.0_f64, 1.0_f64),
            "a minimum of the other sign",
        ),
        (
            spec("level", "Gain", 0.0_f64, -1.0_f64, 1.0_f64),
            "another name",
        ),
        (
            spec("gain", "Level", 0.0_f64, -1.0_f64, 1.0_f64),
            "another description",
        ),
        (
            spec("gain", "Gain", 0.5_f64, -1.0_f64, 1.0_f64),
            "another default",
        ),
    ] {
        assert_ne!(one, changed, "{what}");
    }
    let stepped = ParamSpec::of_kind(
        "gain",
        "Gain",
        0.0_f64,
        -1.0_f64,
        1.0_f64,
        ParamKind::Stepped,
    )
    .expect("a valid range");
    assert_ne!(one, stepped, "another kind");
    // The maximum alone: -0 against +0, the rest equal.
    let upper = spec("gain", "Gain", -0.5_f64, -1.0_f64, 0.0_f64);
    assert_ne!(
        upper,
        spec("gain", "Gain", -0.5_f64, -1.0_f64, -0.0_f64),
        "the maximum alone"
    );
}

/// A box type declares the most events it sends for each one it receives, and of its own at a
/// frame (decision 25 of `spec/engine-design.md`), which its spec holds, built or loaded; one
/// that declares none sends none.
#[test]
fn holds_the_events_its_type_sends_per_event_received() {
    let told = ObjectSpec::new::<Told, 1>("told~", "told", &[], &[], &[], AlgorithmVersion::FIRST);
    assert_eq!(told.events_per_event(), 7, "as Told declares");
    assert_eq!(told.events_per_frame(), 3, "as Told declares, of its own");
    assert_eq!(
        crate::Emitter::of(&told),
        crate::Emitter {
            per_event: 7,
            per_frame: 3
        },
        "what the worst case of a frame reads of it"
    );
    let counting = ObjectSpec::new::<Counting, 0>(
        "counting~",
        "counting",
        &[],
        &[],
        &[],
        AlgorithmVersion::FIRST,
    );
    assert_eq!(counting.events_per_event(), 0, "none, by default");
    assert_eq!(
        counting.events_per_frame(),
        0,
        "none of its own, by default"
    );
}

/// An outlet of kind `kind`.
const fn outlet(kind: crate::PortKind) -> PortSpec {
    PortSpec {
        name: Cow::Borrowed("o"),
        description: Cow::Borrowed("an outlet"),
        kind,
    }
}

/// A signal outlet, then an event outlet.
static HEARD_OUTLETS: [PortSpec; 2] = [
    outlet(crate::PortKind::Signal),
    outlet(crate::PortKind::Event),
];

/// Writes `value` into every sample of every block of `outputs`.
fn fill<S: Sample, const N: usize>(outputs: &mut [Block<S, N>], value: f64) {
    for output in outputs {
        *output = [S::from_binary64(Binary64::new(value)); N];
    }
}

/// Sends each event of `received` back by outlet 1 at its own frame, for it.
fn echo<const N: usize>(received: &[crate::Arrival], outbox: &mut crate::Outbox<'_, N>) {
    for (index, arrival) in received.iter().enumerate() {
        let sent = outbox.send(
            arrival.offset(),
            1,
            arrival.value(),
            crate::Cause::Received(crate::tests::narrow(index)),
        );
        assert_eq!(sent, Ok(()), "echoed");
    }
}

/// A box type of one parameter, each of whose four bodies writes its own value into its
/// outlets: 1 steady, 2 driven, 10 more than the events received with them, 100 more when
/// driven; its event bodies echo each event received, so that a test sees which body ran
/// and what it was given.
#[derive(Debug)]
struct Heard;

impl<S: Sample, const N: usize> Object<S, N> for Heard {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        fill(outputs, 1.0);
    }

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) {
        fill(
            outputs,
            10.0 + f64::from(u8::try_from(received.len()).unwrap_or(u8::MAX)),
        );
        echo(received, outbox);
    }
}

impl<S: Sample, const N: usize> Driven<S, N, 1> for Heard {
    fn set(&mut self, _: Values<1>) {}

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        _: Driving<'_, N, 1>,
    ) {
        fill(outputs, 2.0);
    }

    fn process_driven_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        _: Driving<'_, N, 1>,
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) {
        fill(
            outputs,
            100.0 + f64::from(u8::try_from(received.len()).unwrap_or(u8::MAX)),
        );
        echo(received, outbox);
    }
}

impl Create<1> for Heard {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_EVENT: u16 = 1;
    const PARAMS: &'static [ParamSpec; 1] = &[crate::param!("h", "h", 0.0, 0.0, 1.0)];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        Self
    }
}

/// [`Heard`]'s box type, of a signal outlet and an event outlet.
static HEARD: LazyLock<Spec> = LazyLock::new(|| {
    Spec::new(ObjectSpec::new::<Heard, 1>(
        "heard~",
        "events",
        &[],
        &HEARD_OUTLETS,
        &[],
        AlgorithmVersion::FIRST,
    ))
});

/// A box type of no parameter whose event body writes 10 more than the events it received,
/// and echoes them; its steady body writes 1.
#[derive(Debug)]
struct Counted;

impl<S: Sample, const N: usize> Object<S, N> for Counted {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        fill(outputs, 1.0);
    }

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) {
        fill(
            outputs,
            10.0 + f64::from(u8::try_from(received.len()).unwrap_or(u8::MAX)),
        );
        echo(received, outbox);
    }
}

impl Create<0> for Counted {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_EVENT: u16 = 1;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}

/// [`Counted`]'s box type, of a signal outlet and an event outlet.
static COUNTED: LazyLock<Spec> = LazyLock::new(|| {
    Spec::new(ObjectSpec::new::<Counted, 0>(
        "counted~",
        "events",
        &[],
        &HEARD_OUTLETS,
        &[],
        AlgorithmVersion::FIRST,
    ))
});

/// Two events, at frames 2 and 9.
fn two_events() -> [crate::Arrival; 2] {
    [
        crate::Arrival::at(2, 0, Binary64::new(5.0)),
        crate::Arrival::at(9, 0, Binary64::new(6.0)),
    ]
}

/// What a body of `instance` writes and sends given [`two_events`], by `body`: the first
/// sample of its signal outlet, and the sends kept, as (frame, value) pairs.
fn heard_by(
    spec: &Spec,
    body: impl FnOnce(
        &mut [Block<Binary64>],
        &[crate::Arrival],
        &mut crate::Outbox<'_, { crate::BLOCK_SIZE }>,
    ) -> bool,
) -> Option<(Binary64, Vec<(u32, Binary64)>)> {
    let received = two_events();
    let mut room = [crate::Sent::UNWRITTEN; 4];
    let mut counts = [0_u16; 2];
    let mut ledger = crate::Ledger::default();
    let mut outbox = crate::Outbox::given(
        spec.outlets(),
        crate::Emitter::of(spec),
        &received,
        &mut room,
        &mut counts,
        &mut ledger,
    )
    .expect("one count per arrival");
    let mut out = vec![[Binary64::new(-7.0); crate::BLOCK_SIZE]; 2];
    let ran = body(&mut out, &received, &mut outbox);
    let sent = outbox
        .sent()
        .iter()
        .map(|sent| (sent.offset, sent.value))
        .collect();
    ran.then(|| (out[0][0], sent))
}

/// Instance `spec` at 8 kHz through the virtual table, created at its defaults.
fn instance_of(spec: &Spec) -> Box<dyn BoxInstance<Binary64>> {
    let rate = SampleRate::new(8_000).expect("valid rate");
    <Box<dyn BoxInstance<Binary64>> as Dispatch<Binary64>>::create(
        rate,
        &ParamValues::defaults(spec),
    )
    .expect("a test build holds every engine block")
}

#[test]
fn gives_a_box_its_events_through_each_body_of_its_instance() {
    let echoed = vec![(2, Binary64::new(5.0)), (9, Binary64::new(6.0))];
    let mut heard = instance_of(&HEARD);
    let driving = DrivenValues::of(&HEARD, vec![[Binary64::new(0.5); crate::BLOCK_SIZE]])
        .expect("within range");
    assert_eq!(
        heard_by(&HEARD, |out, received, outbox| {
            heard.process_events(&[], out, received, outbox);
            true
        }),
        Some((Binary64::new(12.0), echoed.clone())),
        "steady"
    );
    assert_eq!(
        heard_by(&HEARD, |out, received, outbox| {
            heard.run_driven_events(&[], out, &driving, received, outbox)
        }),
        Some((Binary64::new(102.0), echoed.clone())),
        "driven"
    );
    // Another box type's values: refused, nothing written nor sent.
    let other = DrivenValues::of(&TOLD, vec![[Binary64::new(0.5); crate::BLOCK_SIZE]])
        .expect("within range");
    let mut written = vec![[Binary64::new(-7.0); crate::BLOCK_SIZE]; 2];
    let refused = heard_by(&HEARD, |out, received, outbox| {
        let ran = heard.run_driven_events(&[], out, &other, received, outbox);
        written = out.to_vec();
        ran || !outbox.sent().is_empty()
    });
    assert_eq!(refused, None, "another box type's values");
    assert_eq!(
        written,
        vec![[Binary64::new(-7.0); crate::BLOCK_SIZE]; 2],
        "nothing written"
    );
    // A box of no parameter: its driven body is its event body, events included.
    let mut counted = instance_of(&COUNTED);
    let none = DrivenValues::of(&COUNTED, vec![]).expect("no values");
    assert_eq!(
        heard_by(&COUNTED, |out, received, outbox| {
            counted.run_driven_events(&[], out, &none, received, outbox)
        }),
        Some((Binary64::new(12.0), echoed)),
        "driven, of no parameter"
    );
}

#[test]
fn ignores_events_by_default_in_every_body() {
    // `told~` writes no event body: each runs its steady or driven body, and sends nothing.
    let mut told = instance_of(&TOLD);
    let mut steady = vec![[Binary64::new(-7.0); crate::BLOCK_SIZE]];
    told.process(&[], &mut steady);
    let given = heard_by(&TOLD, |out, received, outbox| {
        told.process_events(&[], &mut out[..1], received, outbox);
        true
    });
    assert_eq!(given, Some((steady[0][0], vec![])), "steady");
    let driving = DrivenValues::of(&TOLD, vec![[Binary64::new(3.0); crate::BLOCK_SIZE]])
        .expect("within range");
    let driven = heard_by(&TOLD, |out, received, outbox| {
        told.run_driven_events(&[], &mut out[..1], &driving, received, outbox)
    });
    assert_eq!(driven, Some((Binary64::new(3.0), vec![])), "driven");
}

/// An instance type written before events, without event bodies: it writes 4 when driven.
#[derive(Debug)]
struct Before;

impl Object<Binary64> for Before {
    fn process(&mut self, _inputs: &[Block<Binary64>], outputs: &mut [Block<Binary64>]) {
        fill(outputs, 3.0);
    }
}

impl BoxInstance<Binary64> for Before {
    fn receive(&mut self, _: &ParamValues) -> bool {
        false
    }

    fn run_driven(
        &mut self,
        _inputs: &[Block<Binary64>],
        outputs: &mut [Block<Binary64>],
        values: &DrivenValues,
    ) -> bool {
        fill(outputs, 4.0);
        values.driving().is_empty()
    }
}

#[test]
fn runs_an_instance_type_without_event_bodies_as_before() {
    let none = DrivenValues::of(&COUNTED, vec![]).expect("no values");
    let one = DrivenValues::of(&TOLD, vec![[Binary64::new(3.0); crate::BLOCK_SIZE]])
        .expect("within range");
    for (values, answer) in [(&none, true), (&one, false)] {
        let given = heard_by(&COUNTED, |out, received, outbox| {
            let ran = Before.run_driven_events(&[], out, values, received, outbox);
            assert_eq!(ran, answer, "its own answer");
            true
        });
        assert_eq!(given, Some((Binary64::new(4.0), vec![])), "{answer}");
    }
    let given = heard_by(&COUNTED, |out, received, outbox| {
        Before.process_events(&[], out, received, outbox);
        true
    });
    assert_eq!(given, Some((Binary64::new(3.0), vec![])), "steady");
}
