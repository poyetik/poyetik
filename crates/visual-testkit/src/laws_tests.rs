use core::sync::atomic::{AtomicU32, Ordering};

use visual_core::{
    Image, ImageIndex, ImageRate, Instant, RenderContext, SubpixelPoint, Trace, VisualBox,
};

use super::{check_laws, from_both_ends};
use crate::matrix::{
    IMAGE_INDICES, IMAGE_RATES, IMAGE_SIZES, INSTANTS, floor_index, image_rates, on_grid,
};

/// A correct box: every value derived from its instant alone (both of its terms), alpha 1, as a
/// box that renders its instant alone must, whatever its context.
#[derive(Debug)]
struct Good;

impl VisualBox for Good {
    fn render(&mut self, at: Instant, _context: &RenderContext, output: &mut Image) {
        let value = f32::from(u8::try_from(at.numerator() % 7).unwrap_or(0)) / 8.0
            + f32::from(u8::try_from(at.denominator() % 3).unwrap_or(0)) / 32.0;
        for row in output.rows_mut() {
            for pixel in row.as_chunks_mut::<{ Image::CHANNELS }>().0 {
                *pixel = [value, value, value, 1.0];
            }
        }
    }

    fn trace(&self, at: Instant, _context: &RenderContext, point: SubpixelPoint) -> Trace {
        if point.x() > point.y() {
            Trace::Shape(u32::try_from(at.numerator() % 5).unwrap_or(0))
        } else {
            Trace::Background
        }
    }
}

/// Creates a [`Good`] box.
fn good() -> Box<dyn VisualBox> {
    Box::new(Good)
}

/// What a faulty box gets wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// Its images depend on how many it rendered before.
    Stateful,
    /// Each instance renders differently.
    PerInstance,
    /// It allocates while rendering, from image 2 on.
    Allocates,
    /// It renders a NaN at image 59, in the channel given (0 red, 1 green, 2 blue, 3
    /// alpha) of the first pixel.
    NotANumber(usize),
    /// It renders an infinity at image 59.
    Infinite,
    /// Its alpha is above 1.
    AlphaAbove,
    /// Its alpha is negative.
    AlphaBelow,
    /// It leaves the first value of every image as it was.
    KeepsAValue,
    /// Its trace depends on how many times it traced.
    ImpureTrace,
    /// Its trace depends on how many times it traced, at the exact center of the image only.
    ImpureTraceAtCenter,
    /// Its trace changes once it has rendered an image.
    TraceAfterRendering,
    /// Its trace changes once it has rendered six images.
    TraceAfterSixImages,
    /// It allocates when it renders an image before the last one it rendered.
    AllocatesSeekingBack,
    /// It writes nothing when asked for the image it rendered last.
    SkipsARepeat,
    /// It renders a NaN at the instants only the highest rate of the matrix reaches.
    NotANumberAtTheHighestRate,
    /// It renders a NaN in the widest images only.
    NotANumberWhenWidest,
    /// It renders a NaN in the tallest images only.
    NotANumberWhenTallest,
    /// Its trace depends on how many times it traced, at the last subpixel of the image only.
    ImpureTraceAtTheLastSubpixel,
    /// It renders a NaN at a rate the matrix does not hold only.
    NotANumberOffTheMatrixRates,
    /// It renders a NaN in images of a size the matrix does not hold only.
    NotANumberOffTheMatrixSizes,
    /// It renders a NaN at the instant of an image of the rate it renders at, at an instant
    /// no image index of the matrix gives at any rate of the matrix: random indices find it,
    /// an instant off its own rate's images never does.
    NotANumberOffTheMatrixIndices,
    /// It renders a NaN when it moves forward after having moved back: only the pass
    /// jumping between both ends of the indices does, in its first rendering of an image.
    NotANumberForwardAfterGoingBack,
    /// It renders a NaN once it has seen a size other than the first it rendered.
    NotANumberAfterAnotherSize,
    /// Its trace changes for a size other than the first it rendered: geometry cached by
    /// rendering, read back by tracing.
    TraceAfterAnotherSize,
    /// Its trace answers from the size it rendered last, whatever the point's size.
    TraceFromTheLastSize,
    /// It renders the smallest subnormal value at image 59, in the first value.
    Subnormal,
    /// It renders -0 at image 59, in the first value.
    NegativeZero,
    /// It allocates while rendering at a size other than the first it rendered.
    AllocatesAfterAnotherSize,
    /// It allocates while rendering in the second instance its factory made.
    AllocatesInItsSecondInstance,
    /// It allocates while rendering into an image whose first value is NaN: an image of
    /// other values.
    AllocatesOverOtherValues,
    /// It allocates while rendering forward after having rendered an image before the last.
    AllocatesForwardAfterGoingBack,
    /// It allocates while rendering the image it rendered last again.
    AllocatesRepeatingAnImage,
    /// It allocates while rendering an instant on no image grid of the matrix.
    AllocatesOffTheGrid,
    /// It leaves the first value of every image as it was, at an instant on no image grid of
    /// the matrix only.
    KeepsAValueOffTheGrid,
    /// Its first value is 1 once it has rendered an image, at an index of the matrix neither
    /// its first nor its last: only an instance rendering such an image alone shows it.
    ChangesInTheMiddleAfterRendering,
    /// It reads its context's shutter: one value changes when the shutter is open.
    ReadsTheShutter,
    /// It allocates while rendering under an open shutter.
    AllocatesUnderAnOpenShutter,
    /// Its trace reads its context's shutter: a shape when the shutter is open.
    TraceReadsTheShutter,
    /// It reads its context's rate: one value changes at the rates of 1001 in their denominator.
    ReadsTheRate,
    /// Its trace reads its context's rate: it traces another shape at the rates of 1001 in their
    /// denominator, and renders as [`Good`] does.
    TraceReadsTheRate,
    /// A NaN at an instant no rate of the matrix reaches.
    NotANumberOffTheGrid,
    /// Each instance renders its own value at an instant no rate of the matrix reaches.
    PerInstanceOffTheGrid,
    /// Each instance traces its own shape at an instant no rate of the matrix reaches.
    TracesPerInstanceOffTheGrid,
    /// Its trace counts its calls at an instant no rate of the matrix reaches.
    ImpureTraceOffTheGrid,
    /// Its images depend on how many it rendered before, at an instant no rate of the matrix
    /// reaches only.
    StatefulOffTheGrid,
    /// It reads its context's shutter at an instant no rate of the matrix reaches only.
    ReadsTheShutterOffTheGrid,
    /// Its trace reads its context's shutter at an instant no rate of the matrix reaches only.
    TraceReadsTheShutterOffTheGrid,
    /// It reads its context's shutter when its denominator is above 3, which no shutter of the
    /// matrix has.
    ReadsTheShutterOffTheMatrix,
    /// A NaN at an instant on no image grid of the matrix that the matrix's instants do not
    /// hold.
    NotANumberOffTheMatrixInstants,
    /// Its first render gives its own value, at an instant on no image grid but the matrix's
    /// first and last, with which every other order starts: only an instance rendering another
    /// instant alone shows it.
    FirstRenderOffTheGrid,
    /// It writes nothing when asked again for the instant on no image grid it rendered last.
    SkipsARepeatOffTheGrid,
    /// Its own value at the matrix's second instant on no image grid, rendered right after the
    /// last: only an order that jumps between both ends of the instants shows it.
    WrongAfterTheLastInstant,
}

/// The rates of the matrix, checked one by one with no heap operation, since the faults read
/// them while the laws count the heap.
fn rates() -> impl Iterator<Item = ImageRate> {
    IMAGE_RATES
        .iter()
        .filter_map(|&(numerator, denominator)| ImageRate::new(numerator, denominator).ok())
}

/// Whether no rate of the matrix reaches `at`.
fn off_the_grid(at: Instant) -> bool {
    !rates().any(|rate| on_grid(at, rate))
}

/// Whether `at` is the instant of an index of the matrix at a rate of the matrix.
fn of_the_matrix(at: Instant) -> bool {
    IMAGE_RATES.iter().any(|&(numerator, denominator)| {
        ImageRate::new(numerator, denominator).is_ok_and(|rate| {
            IMAGE_INDICES
                .iter()
                .any(|&index| Instant::of_image(rate, ImageIndex(index)) == at)
        })
    })
}

/// Whether `at` is an instant on no image grid between the matrix's first and last, with which
/// every order of the laws but an instant rendered alone starts.
fn amid_the_instants(at: Instant) -> bool {
    let terms = (at.numerator(), at.denominator());
    off_the_grid(at) && INSTANTS.first() != Some(&terms) && INSTANTS.last() != Some(&terms)
}

/// Whether image `index` is between the matrix's first and last indices.
fn amid_the_indices(index: u128) -> bool {
    IMAGE_INDICES.first().map(|&start| u128::from(start)) != Some(index)
        && IMAGE_INDICES.last().map(|&end| u128::from(end)) != Some(index)
}

/// A box with one fault, otherwise like [`Good`].
#[derive(Debug)]
struct Faulty {
    /// Its fault.
    fault: Fault,
    /// The correct box it otherwise behaves like.
    good: Good,
    /// Images rendered so far.
    rendered: u32,
    /// The number of this instance.
    instance: u32,
    /// Traces so far.
    traced: AtomicU32,
    /// The last image rendered, if any, as [`floor_index`] gives it.
    last: Option<u128>,
    /// The instant of the last image rendered, if any.
    last_at: Option<Instant>,
    /// The instant rendered before the last one, if any.
    previous_at: Option<Instant>,
    /// Whether it ever rendered an image before the last one it rendered.
    went_back: bool,
    /// The size of the first image it rendered.
    first_size: Option<(u32, u32)>,
    /// The size of the last image it rendered.
    last_size: Option<(u32, u32)>,
}

impl Faulty {
    /// What its fault does before rendering image `index` at `rate` into `output`: `None` when it
    /// writes nothing at all, else whether it then writes a NaN.
    fn before(
        &mut self,
        at: Instant,
        index: u128,
        rate: ImageRate,
        output: &Image,
    ) -> Option<bool> {
        let last = self.last.replace(index);
        self.previous_at = self.last_at.replace(at);
        let repeat = self.previous_at == Some(at);
        if self.fault == Fault::SkipsARepeatOffTheGrid && repeat && off_the_grid(at) {
            return None;
        }
        let forward = last.is_some_and(|before| index > before);
        let came_back = self.went_back;
        self.went_back |= last.is_some_and(|before| index < before);
        if self.fault == Fault::SkipsARepeat && last == Some(index) {
            return None;
        }
        let size = output.size();
        let first_size = *self
            .first_size
            .get_or_insert_with(|| (size.width(), size.height()));
        let allocates = match self.fault {
            Fault::AllocatesSeekingBack => last.is_some_and(|before| index < before),
            Fault::AllocatesAfterAnotherSize => first_size != (size.width(), size.height()),
            Fault::AllocatesInItsSecondInstance => self.instance == 1,
            Fault::AllocatesOverOtherValues => {
                output.values().first().is_some_and(|value| value.is_nan())
            }
            Fault::AllocatesForwardAfterGoingBack => came_back && forward,
            Fault::AllocatesRepeatingAnImage => last == Some(index),
            Fault::AllocatesOffTheGrid => off_the_grid(at),
            Fault::Stateful
            | Fault::PerInstance
            | Fault::Allocates
            | Fault::NotANumber(_)
            | Fault::Infinite
            | Fault::AlphaAbove
            | Fault::AlphaBelow
            | Fault::KeepsAValue
            | Fault::KeepsAValueOffTheGrid
            | Fault::ImpureTrace
            | Fault::ImpureTraceAtCenter
            | Fault::TraceAfterRendering
            | Fault::TraceAfterSixImages
            | Fault::SkipsARepeat
            | Fault::NotANumberAtTheHighestRate
            | Fault::NotANumberWhenWidest
            | Fault::NotANumberWhenTallest
            | Fault::ImpureTraceAtTheLastSubpixel
            | Fault::NotANumberOffTheMatrixRates
            | Fault::NotANumberOffTheMatrixSizes
            | Fault::NotANumberOffTheMatrixIndices
            | Fault::NotANumberForwardAfterGoingBack
            | Fault::NotANumberAfterAnotherSize
            | Fault::TraceAfterAnotherSize
            | Fault::TraceFromTheLastSize
            | Fault::Subnormal
            | Fault::NegativeZero
            | Fault::ChangesInTheMiddleAfterRendering
            | Fault::ReadsTheShutter
            | Fault::AllocatesUnderAnOpenShutter
            | Fault::TraceReadsTheShutter
            | Fault::ReadsTheRate
            | Fault::TraceReadsTheRate
            | Fault::NotANumberOffTheGrid
            | Fault::PerInstanceOffTheGrid
            | Fault::TracesPerInstanceOffTheGrid
            | Fault::ImpureTraceOffTheGrid
            | Fault::StatefulOffTheGrid
            | Fault::FirstRenderOffTheGrid
            | Fault::SkipsARepeatOffTheGrid
            | Fault::WrongAfterTheLastInstant
            | Fault::ReadsTheShutterOffTheGrid
            | Fault::TraceReadsTheShutterOffTheGrid
            | Fault::ReadsTheShutterOffTheMatrix
            | Fault::NotANumberOffTheMatrixInstants => false,
        };
        if allocates {
            drop(core::hint::black_box(vec![0_u8; 16]));
        }
        self.last_size = Some((size.width(), size.height()));
        Some(self.writes_a_nan(at, rate, size, came_back && forward, first_size))
    }

    /// Whether its fault writes a NaN at `at`, at `rate` and `size`, `after_going_back`
    /// when it renders forward again after an image before the last, `first_size` the size of
    /// the first image it rendered.
    fn writes_a_nan(
        &self,
        at: Instant,
        rate: ImageRate,
        size: visual_core::ImageSize,
        after_going_back: bool,
        first_size: (u32, u32),
    ) -> bool {
        match self.fault {
            Fault::NotANumberAtTheHighestRate => rates().last().is_some_and(|highest| {
                on_grid(at, highest) && !rates().any(|other| other != highest && on_grid(at, other))
            }),
            Fault::NotANumberWhenWidest => size.width() == visual_core::ImageSize::MAX_SIDE,
            Fault::NotANumberWhenTallest => size.height() == visual_core::ImageSize::MAX_SIDE,
            Fault::NotANumberOffTheMatrixRates => {
                !IMAGE_RATES.contains(&(rate.numerator(), rate.denominator()))
            }
            Fault::NotANumberOffTheMatrixSizes => {
                !IMAGE_SIZES.contains(&(size.width(), size.height()))
            }
            Fault::NotANumberOffTheMatrixIndices => on_grid(at, rate) && !of_the_matrix(at),
            Fault::NotANumberForwardAfterGoingBack => after_going_back,
            Fault::NotANumberAfterAnotherSize => first_size != (size.width(), size.height()),
            Fault::Stateful
            | Fault::PerInstance
            | Fault::Allocates
            | Fault::NotANumber(_)
            | Fault::Infinite
            | Fault::AlphaAbove
            | Fault::AlphaBelow
            | Fault::KeepsAValue
            | Fault::KeepsAValueOffTheGrid
            | Fault::AllocatesOffTheGrid
            | Fault::ImpureTrace
            | Fault::ImpureTraceAtCenter
            | Fault::TraceAfterRendering
            | Fault::TraceAfterSixImages
            | Fault::AllocatesSeekingBack
            | Fault::AllocatesAfterAnotherSize
            | Fault::AllocatesInItsSecondInstance
            | Fault::AllocatesOverOtherValues
            | Fault::AllocatesForwardAfterGoingBack
            | Fault::AllocatesRepeatingAnImage
            | Fault::SkipsARepeat
            | Fault::ImpureTraceAtTheLastSubpixel
            | Fault::TraceAfterAnotherSize
            | Fault::TraceFromTheLastSize
            | Fault::Subnormal
            | Fault::NegativeZero
            | Fault::ChangesInTheMiddleAfterRendering
            | Fault::ReadsTheShutter
            | Fault::AllocatesUnderAnOpenShutter
            | Fault::TraceReadsTheShutter
            | Fault::ReadsTheRate
            | Fault::TraceReadsTheRate
            | Fault::NotANumberOffTheGrid
            | Fault::PerInstanceOffTheGrid
            | Fault::TracesPerInstanceOffTheGrid
            | Fault::ImpureTraceOffTheGrid
            | Fault::StatefulOffTheGrid
            | Fault::FirstRenderOffTheGrid
            | Fault::SkipsARepeatOffTheGrid
            | Fault::WrongAfterTheLastInstant
            | Fault::ReadsTheShutterOffTheGrid
            | Fault::TraceReadsTheShutterOffTheGrid
            | Fault::ReadsTheShutterOffTheMatrix
            | Fault::NotANumberOffTheMatrixInstants => false,
        }
    }
}

impl Faulty {
    /// The value its fault writes in the first value of an image it just rendered at `at` in
    /// `context`, image `index` of its rate, if any: `kept` is the value the image held before.
    fn changed(
        &self,
        at: Instant,
        context: &RenderContext,
        index: u128,
        kept: Option<f32>,
    ) -> Option<f32> {
        match self.fault {
            Fault::Stateful => Some(f32::from(u16::try_from(self.rendered).unwrap_or(0))),
            Fault::PerInstance => Some(f32::from(u16::try_from(self.instance).unwrap_or(0))),
            Fault::Allocates => {
                if index >= 2 {
                    drop(core::hint::black_box(vec![0_u8; 16]));
                }
                None
            }
            Fault::NotANumber(_) => (index == 59).then_some(f32::NAN),
            Fault::Infinite => (index == 59).then_some(f32::INFINITY),
            Fault::Subnormal => (index == 59).then_some(f32::from_bits(1)),
            Fault::NegativeZero => (index == 59).then_some(-0.0),
            Fault::KeepsAValue => kept,
            Fault::KeepsAValueOffTheGrid => kept.filter(|_| off_the_grid(at)),
            Fault::AlphaAbove
            | Fault::AlphaBelow
            | Fault::ImpureTrace
            | Fault::ImpureTraceAtCenter
            | Fault::TraceAfterRendering
            | Fault::TraceAfterSixImages
            | Fault::AllocatesSeekingBack
            | Fault::AllocatesAfterAnotherSize
            | Fault::AllocatesInItsSecondInstance
            | Fault::AllocatesOverOtherValues
            | Fault::AllocatesForwardAfterGoingBack
            | Fault::AllocatesRepeatingAnImage
            | Fault::SkipsARepeat
            | Fault::NotANumberAtTheHighestRate
            | Fault::NotANumberWhenWidest
            | Fault::NotANumberWhenTallest
            | Fault::ImpureTraceAtTheLastSubpixel
            | Fault::NotANumberOffTheMatrixRates
            | Fault::NotANumberOffTheMatrixSizes
            | Fault::NotANumberOffTheMatrixIndices
            | Fault::NotANumberForwardAfterGoingBack
            | Fault::NotANumberAfterAnotherSize
            | Fault::TraceAfterAnotherSize
            | Fault::TraceFromTheLastSize
            | Fault::AllocatesUnderAnOpenShutter
            | Fault::TraceReadsTheShutter
            | Fault::TracesPerInstanceOffTheGrid
            | Fault::TraceReadsTheShutterOffTheGrid
            | Fault::ImpureTraceOffTheGrid
            | Fault::AllocatesOffTheGrid
            | Fault::SkipsARepeatOffTheGrid
            | Fault::TraceReadsTheRate => None,
            Fault::WrongAfterTheLastInstant => {
                let terms = |instant: Option<Instant>| {
                    instant.map(|instant| (instant.numerator(), instant.denominator()))
                };
                (terms(self.previous_at).as_ref() == INSTANTS.last()
                    && terms(Some(at)).as_ref() == INSTANTS.get(1))
                .then_some(0.75)
            }
            Fault::StatefulOffTheGrid => {
                off_the_grid(at).then(|| f32::from(u16::try_from(self.rendered).unwrap_or(0)))
            }
            Fault::FirstRenderOffTheGrid => {
                (self.rendered == 1 && amid_the_instants(at)).then_some(0.75)
            }
            Fault::ReadsTheShutterOffTheGrid => {
                (off_the_grid(at) && !context.shutter().is_closed()).then_some(0.75)
            }
            Fault::ReadsTheShutterOffTheMatrix => {
                (context.shutter().denominator() > 3).then_some(0.75)
            }
            Fault::NotANumberOffTheMatrixInstants => (off_the_grid(at)
                && !INSTANTS.contains(&(at.numerator(), at.denominator())))
            .then_some(f32::NAN),
            Fault::ReadsTheShutter => (!context.shutter().is_closed()).then_some(0.75),
            Fault::ReadsTheRate => (context.rate().denominator() == 1001).then_some(0.75),
            Fault::NotANumberOffTheGrid => off_the_grid(at).then_some(f32::NAN),
            Fault::PerInstanceOffTheGrid => {
                off_the_grid(at).then(|| f32::from(u16::try_from(self.instance).unwrap_or(0)))
            }
            Fault::ChangesInTheMiddleAfterRendering => {
                (self.rendered > 1 && amid_the_indices(index)).then_some(1.0)
            }
        }
    }

    /// The alpha its fault writes in the last value of every image, if any.
    const fn alpha(&self) -> Option<f32> {
        match self.fault {
            Fault::AlphaAbove => Some(1.5),
            Fault::AlphaBelow => Some(-0.25),
            Fault::Stateful
            | Fault::PerInstance
            | Fault::Allocates
            | Fault::NotANumber(_)
            | Fault::Infinite
            | Fault::KeepsAValue
            | Fault::KeepsAValueOffTheGrid
            | Fault::AllocatesOffTheGrid
            | Fault::ImpureTrace
            | Fault::ImpureTraceAtCenter
            | Fault::TraceAfterRendering
            | Fault::TraceAfterSixImages
            | Fault::AllocatesSeekingBack
            | Fault::AllocatesAfterAnotherSize
            | Fault::AllocatesInItsSecondInstance
            | Fault::AllocatesOverOtherValues
            | Fault::AllocatesForwardAfterGoingBack
            | Fault::AllocatesRepeatingAnImage
            | Fault::SkipsARepeat
            | Fault::NotANumberAtTheHighestRate
            | Fault::NotANumberWhenWidest
            | Fault::NotANumberWhenTallest
            | Fault::ImpureTraceAtTheLastSubpixel
            | Fault::NotANumberOffTheMatrixRates
            | Fault::NotANumberOffTheMatrixSizes
            | Fault::NotANumberOffTheMatrixIndices
            | Fault::NotANumberForwardAfterGoingBack
            | Fault::NotANumberAfterAnotherSize
            | Fault::TraceAfterAnotherSize
            | Fault::TraceFromTheLastSize
            | Fault::Subnormal
            | Fault::NegativeZero
            | Fault::ChangesInTheMiddleAfterRendering
            | Fault::ReadsTheShutter
            | Fault::AllocatesUnderAnOpenShutter
            | Fault::TraceReadsTheShutter
            | Fault::ReadsTheRate
            | Fault::TraceReadsTheRate
            | Fault::NotANumberOffTheGrid
            | Fault::PerInstanceOffTheGrid
            | Fault::TracesPerInstanceOffTheGrid
            | Fault::ImpureTraceOffTheGrid
            | Fault::StatefulOffTheGrid
            | Fault::FirstRenderOffTheGrid
            | Fault::SkipsARepeatOffTheGrid
            | Fault::WrongAfterTheLastInstant
            | Fault::ReadsTheShutterOffTheGrid
            | Fault::TraceReadsTheShutterOffTheGrid
            | Fault::ReadsTheShutterOffTheMatrix
            | Fault::NotANumberOffTheMatrixInstants => None,
        }
    }
}

impl Faulty {
    /// [`Good`]'s trace, or another shape when `point` belongs to a size other than `rendered`,
    /// a size it rendered: a trace that depends on the sizes rendered before.
    fn trace_at_size(
        &self,
        rendered: Option<(u32, u32)>,
        at: Instant,
        context: &RenderContext,
        point: SubpixelPoint,
    ) -> Trace {
        let size = point.size();
        if rendered.is_some_and(|sized| sized != (size.width(), size.height())) {
            Trace::Shape(9)
        } else {
            self.good.trace(at, context, point)
        }
    }
}

impl VisualBox for Faulty {
    fn render(&mut self, at: Instant, context: &RenderContext, output: &mut Image) {
        let index = floor_index(at, context.rate());
        if self.fault == Fault::AllocatesUnderAnOpenShutter && !context.shutter().is_closed() {
            drop(core::hint::black_box(vec![0_u8; 16]));
        }
        let Some(odd) = self.before(at, index, context.rate(), output) else {
            return;
        };
        let kept = output.values().first().copied();
        self.good.render(at, context, output);
        if odd && let Some(slot) = output.rows_mut().next().and_then(|row| row.first_mut()) {
            *slot = f32::NAN;
        }
        self.rendered = self.rendered.saturating_add(1);
        // The channel a NaN of `NotANumber` goes to; any other fault changes the first.
        let channel = if let Fault::NotANumber(channel) = self.fault {
            channel
        } else {
            0
        };
        let first = output
            .rows_mut()
            .next()
            .and_then(|row| row.get_mut(channel));
        let changed = self.changed(at, context, index, kept);
        if let (Some(value), Some(slot)) = (changed, first) {
            *slot = value;
        }
        let alpha = self.alpha();
        if let Some(value) = alpha
            && let Some(slot) = output.rows_mut().last().and_then(|row| row.last_mut())
        {
            *slot = value;
        }
    }

    fn trace(&self, at: Instant, context: &RenderContext, point: SubpixelPoint) -> Trace {
        let count = self.traced.fetch_add(1, Ordering::Relaxed);
        match self.fault {
            Fault::ImpureTrace => Trace::Shape(count),
            Fault::ImpureTraceAtCenter => {
                let unit = u64::from(visual_core::SUBPIXELS);
                let size = point.size();
                let center = size.point(
                    u64::from(size.width()).saturating_mul(unit) / 2,
                    u64::from(size.height()).saturating_mul(unit) / 2,
                );
                if Some(point) == center {
                    Trace::Shape(count)
                } else {
                    self.good.trace(at, context, point)
                }
            }
            Fault::ImpureTraceAtTheLastSubpixel => {
                let unit = u64::from(visual_core::SUBPIXELS);
                let size = point.size();
                let right = u64::from(size.width()).saturating_mul(unit);
                let bottom = u64::from(size.height()).saturating_mul(unit);
                if Some(point) == size.point(right.saturating_sub(1), bottom.saturating_sub(1)) {
                    Trace::Shape(count)
                } else {
                    self.good.trace(at, context, point)
                }
            }
            Fault::TraceAfterRendering => Trace::Shape(u32::from(self.rendered > 0)),
            Fault::TraceAfterSixImages => Trace::Shape(u32::from(self.rendered >= 6)),
            Fault::TraceFromTheLastSize => self.trace_at_size(self.last_size, at, context, point),
            Fault::TraceAfterAnotherSize => self.trace_at_size(self.first_size, at, context, point),
            Fault::TracesPerInstanceOffTheGrid if off_the_grid(at) => Trace::Shape(self.instance),
            Fault::ImpureTraceOffTheGrid if off_the_grid(at) => Trace::Shape(count),
            Fault::TraceReadsTheShutter if !context.shutter().is_closed() => Trace::Shape(7),
            Fault::TraceReadsTheRate if context.rate().denominator() == 1001 => Trace::Shape(7),
            Fault::TraceReadsTheShutterOffTheGrid
                if off_the_grid(at) && !context.shutter().is_closed() =>
            {
                Trace::Shape(7)
            }
            Fault::Stateful
            | Fault::PerInstance
            | Fault::Allocates
            | Fault::NotANumber(_)
            | Fault::Infinite
            | Fault::AlphaAbove
            | Fault::AlphaBelow
            | Fault::KeepsAValue
            | Fault::KeepsAValueOffTheGrid
            | Fault::AllocatesOffTheGrid
            | Fault::AllocatesSeekingBack
            | Fault::AllocatesAfterAnotherSize
            | Fault::AllocatesInItsSecondInstance
            | Fault::AllocatesOverOtherValues
            | Fault::AllocatesForwardAfterGoingBack
            | Fault::AllocatesRepeatingAnImage
            | Fault::SkipsARepeat
            | Fault::NotANumberAtTheHighestRate
            | Fault::NotANumberWhenWidest
            | Fault::NotANumberWhenTallest
            | Fault::NotANumberOffTheMatrixRates
            | Fault::NotANumberOffTheMatrixSizes
            | Fault::NotANumberOffTheMatrixIndices
            | Fault::NotANumberForwardAfterGoingBack
            | Fault::NotANumberAfterAnotherSize
            | Fault::Subnormal
            | Fault::NegativeZero
            | Fault::ChangesInTheMiddleAfterRendering
            | Fault::ReadsTheShutter
            | Fault::AllocatesUnderAnOpenShutter
            | Fault::ReadsTheRate
            | Fault::TraceReadsTheRate
            | Fault::NotANumberOffTheGrid
            | Fault::PerInstanceOffTheGrid
            | Fault::TracesPerInstanceOffTheGrid
            | Fault::ImpureTraceOffTheGrid
            | Fault::StatefulOffTheGrid
            | Fault::FirstRenderOffTheGrid
            | Fault::SkipsARepeatOffTheGrid
            | Fault::WrongAfterTheLastInstant
            | Fault::ReadsTheShutterOffTheGrid
            | Fault::TraceReadsTheShutterOffTheGrid
            | Fault::ReadsTheShutterOffTheMatrix
            | Fault::NotANumberOffTheMatrixInstants
            | Fault::TraceReadsTheShutter => self.good.trace(at, context, point),
        }
    }
}

/// The laws' verdict on a box with `fault`.
fn verdict(fault: Fault) -> Result<(), String> {
    // The instances of this verdict's factory, numbered from 0 in the order the laws make
    // them.
    let made = AtomicU32::new(0);
    check_laws(&|| -> Box<dyn VisualBox> {
        Box::new(Faulty {
            fault,
            good: Good,
            rendered: 0,
            instance: made.fetch_add(1, Ordering::Relaxed),
            traced: AtomicU32::new(0),
            last: None,
            last_at: None,
            previous_at: None,
            went_back: false,
            first_size: None,
            last_size: None,
        })
    })
}

/// The faults of a box that changes with the size of its output, each with the whole message of the
/// law that refuses it.
const SIZE_FAULTS: [(Fault, &str); 3] = [
    (
        Fault::NotANumberAfterAnotherSize,
        "size change: rendering at another size first changes the bits at rate 1/1, size 2x3, image 0",
    ),
    (
        Fault::TraceFromTheLastSize,
        "size change: (0, 0) of size 2x3 traces differently after size 1x1 at rate 1/1, size 1x1, image 0",
    ),
    (
        Fault::TraceAfterAnotherSize,
        "size change: (0, 0) of size 2x3 traces differently after size 1x1 at rate 1/1, size 1x1, image 0",
    ),
];

/// The faults of a box that reads its context or fails off the grid, each with the whole message of
/// the law that refuses it: the contexts' and the off-grid instants' laws come last, at the first
/// context or instant that shows it.
const CONTEXT_FAULTS: [(Fault, &str); 16] = [
    (
        Fault::WrongAfterTheLastInstant,
        "random access: rendering the instants in another order, each twice, changes the bits at rate 1/1, size 1x1, instant 79228162514264337593543950334/7",
    ),
    (
        Fault::FirstRenderOffTheGrid,
        "history: rendering the instants before it changes the bits at rate 1/1, size 1x1, instant 79228162514264337593543950334/7",
    ),
    (
        Fault::SkipsARepeatOffTheGrid,
        "random access: rendering the instants in another order, each twice, changes the bits at rate 1/1, size 1x1, instant 1/7",
    ),
    (
        Fault::ReadsTheShutter,
        "temporal support: a box that renders its instant alone renders other bits in the context of rate 1/1, shutter 1/2 than in its own, at rate 1/1, size 1x1, image 0, instant 0/1",
    ),
    (
        Fault::TraceReadsTheShutter,
        "temporal support: (0, 0) traces differently in the context of rate 1/1, shutter 1/2 than in its own, at rate 1/1, size 1x1, image 0, instant 0/1",
    ),
    (
        Fault::ReadsTheRate,
        "temporal support: a box that renders its instant alone renders other bits in the context of rate 24000/1001, shutter 0/1 than in its own, at rate 1/1, size 1x1, image 0, instant 0/1",
    ),
    (
        Fault::TraceReadsTheRate,
        "temporal support: (0, 0) traces differently in the context of rate 24000/1001, shutter 0/1 than in its own, at rate 1/1, size 1x1, image 0, instant 0/1",
    ),
    (
        Fault::NotANumberOffTheGrid,
        "finite values: a value is NaN or infinite at rate 1/1, size 1x1, instant 1/7",
    ),
    (
        Fault::PerInstanceOffTheGrid,
        "determinism: two fresh instances differ at rate 1/1, size 1x1, instant 1/7",
    ),
    (
        Fault::TracesPerInstanceOffTheGrid,
        "pure trace: (0, 0) traces differently at rate 1/1, size 1x1, instant 1/7",
    ),
    (
        Fault::ImpureTraceOffTheGrid,
        "pure trace: (0, 0) traces differently at rate 1/1, size 1x1, instant 1/7",
    ),
    (
        Fault::StatefulOffTheGrid,
        "random access: rendering other instants first changes the bits at rate 1/1, size 1x1, instant 18446744073709551617/999983",
    ),
    (
        Fault::ReadsTheShutterOffTheGrid,
        "temporal support: a box that renders its instant alone renders other bits in the context of rate 1/1, shutter 1/2 than in its own, at rate 1/1, size 1x1, instant 1/7",
    ),
    (
        Fault::AllocatesOffTheGrid,
        "no heap operation: 2 while rendering at rate 1/1, size 1x1, instant 1/7",
    ),
    (
        Fault::KeepsAValueOffTheGrid,
        "overwrite: a value kept from before rendering at rate 1/1, size 1x1, instant 1/7",
    ),
    (
        Fault::TraceReadsTheShutterOffTheGrid,
        "temporal support: (0, 0) traces differently in the context of rate 1/1, shutter 1/2 than in its own, at rate 1/1, size 1x1, instant 1/7",
    ),
];

/// The faults that break each law at the values of the matrix, each with the whole message of the
/// law that refuses it.
const BROKEN_LAWS: [(Fault, &str); 24] = [
    (
        Fault::Stateful,
        "random access: rendering other images first changes the bits at rate 1/1, size 1x1, image 18446744073709551615",
    ),
    (
        Fault::PerInstance,
        "determinism: two fresh instances differ at rate 1/1, size 1x1, image 0",
    ),
    (
        Fault::Allocates,
        "no heap operation: 2 while rendering at rate 1/1, size 1x1, image 2",
    ),
    (
        Fault::NotANumber(0),
        "finite values: a value is NaN or infinite at rate 1/1, size 1x1, image 59",
    ),
    (
        Fault::NotANumber(1),
        "finite values: a value is NaN or infinite at rate 1/1, size 1x1, image 59",
    ),
    (
        Fault::NotANumber(2),
        "finite values: a value is NaN or infinite at rate 1/1, size 1x1, image 59",
    ),
    (
        Fault::NotANumber(3),
        "finite values: a value is NaN or infinite at rate 1/1, size 1x1, image 59",
    ),
    (
        Fault::Subnormal,
        "finite values: a subnormal value at rate 1/1, size 1x1, image 59",
    ),
    (
        Fault::NegativeZero,
        "finite values: a negative zero at rate 1/1, size 1x1, image 59",
    ),
    (
        Fault::Infinite,
        "finite values: a value is NaN or infinite at rate 1/1, size 1x1, image 59",
    ),
    (
        Fault::AlphaAbove,
        "finite values: alpha 1.5 outside [0, 1] at rate 1/1, size 1x1, image 0",
    ),
    (
        Fault::AlphaBelow,
        "finite values: alpha -0.25 outside [0, 1] at rate 1/1, size 1x1, image 0",
    ),
    (
        Fault::KeepsAValue,
        "overwrite: a value kept from before rendering at rate 1/1, size 1x1, image 0",
    ),
    (
        Fault::ImpureTrace,
        "pure trace: (0, 0) traces differently at rate 1/1, size 1x1, image 18446744073709551615",
    ),
    (
        Fault::ImpureTraceAtCenter,
        "pure trace: (2048, 2048) traces differently at rate 1/1, size 1x1, image 18446744073709551615",
    ),
    (
        Fault::TraceAfterRendering,
        "pure trace: (0, 0) traces differently at rate 1/1, size 1x1, image 18446744073709551615",
    ),
    (
        Fault::TraceAfterSixImages,
        "pure trace: (0, 0) traces differently at rate 1/1, size 1x1, image 18446744073709551615",
    ),
    (
        Fault::AllocatesSeekingBack,
        "no heap operation: 2 while rendering, other images first, at rate 1/1, size 1x1, image 1000000",
    ),
    (
        Fault::SkipsARepeat,
        "random access: rendering the images in another order, each twice, changes the bits at rate 1/1, size 1x1, image 0",
    ),
    (
        Fault::NotANumberAtTheHighestRate,
        "finite values: a value is NaN or infinite at rate 1000/1, size 1x1, image 1",
    ),
    (
        Fault::NotANumberWhenWidest,
        "finite values: a value is NaN or infinite at rate 1/1, size 16384x1, image 0",
    ),
    (
        Fault::NotANumberWhenTallest,
        "finite values: a value is NaN or infinite at rate 1/1, size 1x16384, image 0",
    ),
    (
        Fault::ImpureTraceAtTheLastSubpixel,
        "pure trace: (4095, 4095) traces differently at rate 1/1, size 1x1, image 18446744073709551615",
    ),
    (
        Fault::NotANumberForwardAfterGoingBack,
        "random access: rendering the images in another order, each twice, changes the bits at rate 1/1, size 1x1, image 1000000",
    ),
];

/// The faults that appear only at a rate, a size, a shutter, an instant or an index the matrix does
/// not hold, each with the whole message of the random cases that find it: the simplest case that
/// shows it.
const OFF_THE_MATRIX_FAULTS: [(Fault, &str); 5] = [
    (
        Fault::NotANumberOffTheMatrixRates,
        "Test failed: finite values: a value is NaN or infinite at rate 2/1, size 1x1, image 0, images drawn [0, 0].",
    ),
    (
        Fault::NotANumberOffTheMatrixSizes,
        "Test failed: finite values: a value is NaN or infinite at rate 1/1, size 1x2, image 0, images drawn [0, 0].",
    ),
    (
        Fault::ReadsTheShutterOffTheMatrix,
        "Test failed: temporal support: a box that renders its instant alone renders other bits in the context of rate 1/1, shutter 1/4294967295 than in its own, at rate 1/1, size 1x1, instant 0/1, images drawn [0, 0].",
    ),
    (
        Fault::NotANumberOffTheMatrixInstants,
        "Test failed: finite values: a value is NaN or infinite at rate 1/1, size 1x1, instant 1/4294967294, images drawn [0, 0].",
    ),
    (
        Fault::NotANumberOffTheMatrixIndices,
        "Test failed: finite values: a value is NaN or infinite at rate 1/1, size 1x1, image 4294967295, images drawn [4294967295, 0].",
    ),
];

#[test]
fn a_correct_box_passes_every_law() {
    assert_eq!(check_laws(&good), Ok(()), "every law holds");
}

#[test]
fn catches_a_box_that_changes_with_the_size() {
    for (fault, law) in SIZE_FAULTS {
        assert_eq!(verdict(fault), Err(law.to_owned()), "{fault:?}");
    }
}

#[test]
fn catches_a_box_whose_bits_change_once_it_has_rendered() {
    // At an index neither end of the matrix: only an instance rendering it alone differs.
    assert_eq!(
        verdict(Fault::ChangesInTheMiddleAfterRendering),
        Err(
            "history: rendering the images before it changes the bits at rate 1/1, size 1x1, image 1"
                .to_owned()
        )
    );
}

#[test]
fn catches_a_box_that_reads_its_context_or_fails_off_the_grid() {
    for (fault, law) in CONTEXT_FAULTS {
        assert_eq!(verdict(fault), Err(law.to_owned()), "{fault:?}");
    }
}

#[test]
fn catches_each_broken_law() {
    for (fault, law) in BROKEN_LAWS {
        assert_eq!(verdict(fault), Err(law.to_owned()), "{fault:?}");
    }
}

/// The inputs the visual box contract makes an image and a trace depend on
/// (`VisualBox::render` and `VisualBox::trace`, in `visual-core`'s contract): the instant of the
/// image, on a grid or not, the rate and the shutter of its context, the size of its output and
/// the size a traced point belongs to, each with a fault the laws must refuse: a box keeping
/// state across a change of instant or of size, reading its context, or right only at some
/// values of the matrix. Each fault is a row of one of the tables above, whose test asserts the
/// whole message that refuses it. A new input of the contract comes with its fault here (a
/// convention, reviewed: no tool lists the contract's inputs).
const CONTRACT_INPUTS: [(&str, Fault); 8] = [
    ("instant on no image grid", Fault::NotANumberOffTheGrid),
    ("context's shutter", Fault::ReadsTheShutter),
    ("instant", Fault::NotANumberForwardAfterGoingBack),
    ("context's rate", Fault::ReadsTheRate),
    (
        "context's shutter, off the matrix",
        Fault::ReadsTheShutterOffTheMatrix,
    ),
    (
        "instant, off the matrix",
        Fault::NotANumberOffTheMatrixInstants,
    ),
    ("size", Fault::NotANumberAfterAnotherSize),
    ("traced point's size", Fault::TraceFromTheLastSize),
];

/// The tables of faults above, each row a fault and the whole message of the law that refuses it.
const FAULT_TABLES: [&[(Fault, &str)]; 4] = [
    &SIZE_FAULTS,
    &CONTEXT_FAULTS,
    &BROKEN_LAWS,
    &OFF_THE_MATRIX_FAULTS,
];

/// The laws' messages `tables` give `fault`, one per row that holds it.
fn rows_of(tables: &[&[(Fault, &'static str)]], fault: Fault) -> Vec<&'static str> {
    tables
        .iter()
        .copied()
        .flatten()
        .filter(|&&(listed, _)| listed == fault)
        .map(|&(_, law)| law)
        .collect()
}

#[test]
fn refuses_a_box_wrong_along_any_input_of_the_contract() {
    // Each input's fault is a row of a table whose test asserts the whole message of the law
    // that refuses it, so that every input of the contract is refused, by its law, in full.
    for (input, fault) in CONTRACT_INPUTS {
        let rows = rows_of(&FAULT_TABLES, fault);
        assert_eq!(rows.len(), 1, "{input}: {fault:?} in one table, {rows:?}");
    }
    // A fault in no table gives no row, and one in two tables two, so an input paired with
    // either fails the check above.
    assert_eq!(
        rows_of(&FAULT_TABLES, Fault::ChangesInTheMiddleAfterRendering),
        Vec::<&str>::new(),
        "a fault no table holds"
    );
    let twice: [(Fault, &str); 1] = [(Fault::ReadsTheRate, "a second row")];
    assert_eq!(
        rows_of(&[&CONTEXT_FAULTS, &twice], Fault::ReadsTheRate).len(),
        2,
        "a fault two tables hold"
    );
}

#[test]
fn catches_a_box_right_only_at_the_values_of_the_matrix() {
    for (fault, law) in OFF_THE_MATRIX_FAULTS {
        assert_eq!(verdict(fault), Err(law.to_owned()), "{fault:?}");
    }
}

#[test]
fn orders_images_from_both_ends_in_turn() {
    for (indices, order) in [
        (&[][..], &[][..]),
        (&[0_u64][..], &[0_u64][..]),
        (&[0, 1][..], &[0, 1][..]),
        (&[0, 1, 2][..], &[0, 2, 1][..]),
        (&[0, 1, 2, 3, 4, 5][..], &[0, 5, 1, 4, 2, 3][..]),
    ] {
        assert_eq!(from_both_ends(indices), order, "{indices:?}");
    }
}

#[test]
fn catches_a_heap_operation_at_each_pass_of_the_laws() {
    // Each fault allocates in one pass only: the no-heap check of that pass catches it.
    for (fault, law) in [
        (
            Fault::AllocatesInItsSecondInstance,
            "no heap operation: 2 while rendering, a second instance, at rate 1/1, size 1x1, image 0",
        ),
        (
            Fault::AllocatesOverOtherValues,
            "no heap operation: 2 while rendering over other values at rate 1/1, size 1x1, image 0",
        ),
        (
            Fault::AllocatesForwardAfterGoingBack,
            "no heap operation: 2 while rendering, jumping between images, at rate 1/1, size 1x1, image 1000000",
        ),
        (
            Fault::AllocatesRepeatingAnImage,
            "no heap operation: 2 while rendering, the same image again, at rate 1/1, size 1x1, image 0",
        ),
        (
            Fault::AllocatesAfterAnotherSize,
            "no heap operation: 2 while rendering, after another size, at rate 1/1, size 2x3, image 0",
        ),
        (
            Fault::AllocatesUnderAnOpenShutter,
            "no heap operation: 2 while rendering, in the context of rate 1/1, shutter 1/2, at rate 1/1, size 1x1, image 0",
        ),
    ] {
        assert_eq!(verdict(fault), Err(law.to_owned()), "{fault:?}");
    }
}

/// An image refused as the machine's memory would refuse it.
fn no_room(size: visual_core::ImageSize) -> Result<Image, visual_core::VisualError> {
    Err(visual_core::VisualError::OutOfMemory {
        width: size.width(),
        height: size.height(),
        of: visual_core::Holding::Image,
    })
}

/// Allocations made so far by [`image_but_the`].
static ALLOCATIONS: AtomicU32 = AtomicU32::new(0);

/// The allocation [`refuses_each_allocation_and_count_where_it_comes`] refuses, in turn: the
/// third (the first pass's image of other values), one far into the pass jumping between
/// images, and the first of the pass rendering each image alone.
static REFUSED: AtomicU32 = AtomicU32::new(u32::MAX);

/// Allocates every image but the one numbered [`REFUSED`], counted by [`ALLOCATIONS`].
fn image_but_the(size: visual_core::ImageSize) -> Result<Image, visual_core::VisualError> {
    if ALLOCATIONS.fetch_add(1, Ordering::Relaxed) == REFUSED.load(Ordering::Relaxed) {
        no_room(size)
    } else {
        Image::try_new(size)
    }
}

/// Counts made so far by [`count_once`].
static COUNTS: AtomicU32 = AtomicU32::new(0);

/// Counts the first action as the counting allocator does, then refuses every one after.
fn count_once(action: &mut dyn FnMut()) -> Result<usize, String> {
    if COUNTS.fetch_add(1, Ordering::Relaxed) == 0 {
        super::counted(action)
    } else {
        Err("not counted".to_owned())
    }
}

#[test]
fn refuses_each_allocation_and_count_where_it_comes() {
    use super::{Seams, check_laws_with};
    let real = Seams::REAL;
    let room = "image 1x1 does not fit in this machine's memory: 16 bytes are needed";
    // Every refusal below comes at the first rate, size and index of the matrix.
    let first = super::place(
        *image_rates().first().expect("a rate"),
        *crate::matrix::image_sizes().first().expect("a size"),
        *crate::matrix::image_indices().first().expect("an index"),
    );
    // No count at all: refused before any law, as without the counting allocator.
    assert_eq!(
        check_laws_with(
            &good,
            Seams {
                count: |_| Err("not counted".to_owned()),
                ..real
            }
        ),
        Err("not counted".to_owned()),
        "the count checked first"
    );
    // The first count taken, the second refused: the first image's render.
    assert_eq!(
        check_laws_with(
            &good,
            Seams {
                count: count_once,
                ..real
            }
        ),
        Err(format!("not counted while rendering at {first}")),
        "the first render's count"
    );
    assert_eq!(
        COUNTS.load(Ordering::Relaxed),
        2,
        "stopped at the second count"
    );
    // No image at all: the first render's.
    assert_eq!(
        check_laws_with(
            &good,
            Seams {
                image: no_room,
                ..real
            }
        ),
        Err(format!("{room} while rendering at {first}")),
        "the first image"
    );
    // The first pass allocates three images an index (the first instance's, the second's,
    // and the image of other values), then the pass of other images first one an index,
    // then the pass jumping between images two an image (once, then an image of other values
    // for twice), then the pass rendering each image alone one an index: the third refused
    // is the first pass's image of other values, the allocation 4n + 1 the jumping pass's,
    // and the allocation 6n the first image rendered alone; then the contexts pass one an
    // index and context (each shutter of the matrix, then the next rate), the allocation 7n its
    // first; then the off-grid instants three an instant, the allocation (7 + c)n its first
    // image, c the contexts an index renders in, (7 + c)n + 1 the second instance's image and
    // (7 + c)n + 2 that instant's image of other values.
    let indices = u32::try_from(crate::matrix::image_indices().len()).expect("a count");
    let contexts = u32::try_from(crate::matrix::shutters().len() + 1).expect("a count");
    let off_grid_first = (7 + contexts) * indices;
    let off_grid = "rate 1/1, size 1x1, instant 1/7";
    for (refused, how, place) in [
        (2, " over other values", first.as_str()),
        (4 * indices + 1, ", the same image again,", first.as_str()),
        (6 * indices, ", alone,", first.as_str()),
        (
            7 * indices,
            ", in the context of rate 1/1, shutter 0/1,",
            first.as_str(),
        ),
        (off_grid_first, "", off_grid),
        (off_grid_first + 1, ", a second instance,", off_grid),
        (off_grid_first + 2, " over other values", off_grid),
    ] {
        ALLOCATIONS.store(0, Ordering::Relaxed);
        REFUSED.store(refused, Ordering::Relaxed);
        assert_eq!(
            check_laws_with(
                &good,
                Seams {
                    image: image_but_the,
                    ..real
                }
            ),
            Err(format!("{room} while rendering{how} at {place}")),
            "allocation {refused}"
        );
        assert_eq!(
            ALLOCATIONS.load(Ordering::Relaxed),
            refused + 1,
            "stopped at allocation {refused}"
        );
    }
}
