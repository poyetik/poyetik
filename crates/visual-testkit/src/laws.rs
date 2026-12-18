//! The laws every visual box must respect.

use visual_core::{
    Image, ImageIndex, ImageRate, ImageSize, Instant, RenderContext, Shutter, SubpixelPoint,
    TemporalSupport, Trace, VisualBox, VisualError,
};

use proptest::collection::vec;
use proptest::prelude::{Strategy, prop_oneof};
use proptest::test_runner::{TestCaseError, TestError};

use crate::generate::{instant_terms, rate_terms, shutter_terms, small_size, u64_edges};
use crate::heap_operations_during;
use crate::matrix::{image_indices, image_rates, image_sizes, instants, shutters};
use crate::runner::runner;

/// The random cases of [`check_laws`] beyond the matrix: each a rate, a size, up to eight
/// indices, a shutter and an instant drawn at random, their edges often.
const RANDOM_CASES: u32 = 64;

/// Creates a fresh instance of the box under test: a box holds no rate, its context does
/// (`spec/visual-design.md`, section 11).
pub type Factory<'make> = dyn Fn() -> Box<dyn VisualBox> + 'make;

/// What the laws allocate their images with and count heap operations with: the machine's
/// ([`Seams::REAL`]), or a test's, through which it refuses an allocation or a count where
/// the machine would not.
#[derive(Clone, Copy)]
struct Seams {
    /// Allocates an image of a size ([`Image::try_new`]).
    image: fn(ImageSize) -> Result<Image, VisualError>,
    /// Runs an action and counts the heap operations it made ([`counted`]).
    count: fn(&mut dyn FnMut()) -> Result<usize, String>,
}

impl Seams {
    /// The machine's allocation and the counting allocator's count.
    const REAL: Self = Self {
        image: Image::try_new,
        count: counted,
    };
}

/// The heap operations `action` made ([`heap_operations_during`]).
///
/// # Errors
///
/// Returns why they cannot be counted: the counting allocator is not installed.
fn counted(action: &mut dyn FnMut()) -> Result<usize, String> {
    heap_operations_during(action)
        .map(|((), operations)| operations)
        .map_err(String::from)
}

/// Where a law was checked: named in every failure.
fn place(rate: ImageRate, size: ImageSize, index: ImageIndex) -> String {
    format!(
        "rate {}/{}, size {}x{}, image {}",
        rate.numerator(),
        rate.denominator(),
        size.width(),
        size.height(),
        index.0
    )
}

/// Whether two images hold the same bits, value for value: floats compared exactly (`-0`
/// and `0` differ, a NaN equals itself), with no allocation.
fn same_bits(left: &Image, right: &Image) -> bool {
    left.values()
        .iter()
        .map(|value| value.to_bits())
        .eq(right.values().iter().map(|value| value.to_bits()))
}

/// Where a law renders and how the pass renders there, for its messages: named fields, so that
/// the two texts cannot be swapped unseen.
#[derive(Clone, Copy)]
struct Pass<'a> {
    /// Where: the rate, the size and the image or instant, as [`place`] and [`place_instant`]
    /// write them.
    place: &'a str,
    /// How the pass renders, after "while rendering" (empty for the first pass).
    how: &'a str,
}

impl<'a> Pass<'a> {
    /// The first pass at `place`, the one "while rendering" says nothing more of.
    const fn at(place: &'a str) -> Self {
        Self { place, how: "" }
    }

    /// The pass `how` at this place.
    const fn with(self, how: &'a str) -> Self {
        Self { how, ..self }
    }
}

/// Renders image `index` of `visual` into `image` in the rate's live context
/// ([`render_instant`]).
fn render_image(
    seams: Seams,
    rate: ImageRate,
    visual: &mut dyn VisualBox,
    image: &mut Image,
    index: ImageIndex,
    pass: Pass<'_>,
) -> Result<(), String> {
    let context = RenderContext::live(rate);
    render_instant(
        seams,
        &context,
        visual,
        image,
        context.instant_of(index),
        pass,
    )
}

/// Renders `instant` of `visual` into `image` in `context`, which may be another rate's or have
/// its shutter open, and `instant` on no image grid, refusing any heap operation: the only way
/// the laws render, so that every pass is held to the no-heap law.
fn render_instant(
    seams: Seams,
    context: &RenderContext,
    visual: &mut dyn VisualBox,
    image: &mut Image,
    instant: Instant,
    pass: Pass<'_>,
) -> Result<(), String> {
    let Pass { place, how } = pass;
    let operations = (seams.count)(&mut || visual.render(instant, context, image))
        .map_err(|error| format!("{error} while rendering{how} at {place}"))?;
    if operations == 0 {
        Ok(())
    } else {
        Err(format!(
            "no heap operation: {operations} while rendering{how} at {place}"
        ))
    }
}

/// What `visual` traces at `point` of image `index` at `rate`: the trace at the image's instant in
/// the rate's live context, the one way the laws ask a box for its trace.
fn trace_at_image(
    visual: &dyn VisualBox,
    rate: ImageRate,
    index: ImageIndex,
    point: SubpixelPoint,
) -> Trace {
    let context = RenderContext::live(rate);
    visual.trace(context.instant_of(index), &context, point)
}

/// Renders image `index` of `visual` into a fresh image of `size` ([`render_image`]).
fn render_fresh(
    seams: Seams,
    rate: ImageRate,
    visual: &mut dyn VisualBox,
    size: ImageSize,
    index: ImageIndex,
    pass: Pass<'_>,
) -> Result<Image, String> {
    let mut image = allocated(seams, size, pass)?;
    render_image(seams, rate, visual, &mut image, index, pass)?;
    Ok(image)
}

/// An image of `size` for `pass` to render into, allocated by `seams`.
///
/// # Errors
///
/// Returns why the machine cannot hold it, then the pass and the place, as a law broken
/// names them.
fn allocated(seams: Seams, size: ImageSize, pass: Pass<'_>) -> Result<Image, String> {
    let Pass { place, how } = pass;
    (seams.image)(size).map_err(|error| format!("{error} while rendering{how} at {place}"))
}

/// An image of `size` whose every value is NaN, for `pass` to render into: what rendering
/// leaves unwritten shows.
///
/// # Errors
///
/// As [`allocated`].
fn dirty(seams: Seams, size: ImageSize, pass: Pass<'_>) -> Result<Image, String> {
    let mut image = allocated(seams, size, pass)?;
    for row in image.rows_mut() {
        row.fill(f32::NAN);
    }
    Ok(image)
}

/// `indices` from both ends in turn: the first, the last, the second, the one before the
/// last, and so on, so that every step jumps far forward or back.
fn from_both_ends<T: Copy>(indices: &[T]) -> Vec<T> {
    let mut ends = indices.iter().copied();
    let mut order = Vec::with_capacity(indices.len());
    while let Some(low) = ends.next() {
        order.push(low);
        order.extend(ends.next_back());
    }
    order
}

/// Points to trace in an image of `size`: its first subpixel (the top left corner), its
/// center and its last subpixel (the bottom right corner), every one inside it, as every
/// point is.
fn points(size: ImageSize) -> impl Iterator<Item = SubpixelPoint> {
    let unit = u64::from(visual_core::SUBPIXELS);
    let right = u64::from(size.width()).saturating_mul(unit);
    let bottom = u64::from(size.height()).saturating_mul(unit);
    [
        (0, 0),
        (right / 2, bottom / 2),
        (right.saturating_sub(1), bottom.saturating_sub(1)),
    ]
    .into_iter()
    .filter_map(move |(x, y)| size.point(x, y))
}

/// The bits of -0 as a 32-bit float: its sign bit alone.
const NEGATIVE_ZERO: u32 = 1 << 31_u32;

/// Checks the law of finite values on one rendered image, rendered at `place`: every value
/// finite, none subnormal and none -0, and alpha within `[0, 1]` too.
fn check_values(image: &Image, place: &str) -> Result<(), String> {
    for pixel in image.values().as_chunks::<{ Image::CHANNELS }>().0 {
        let &[red, green, blue, alpha] = pixel;
        if !(red.is_finite() && green.is_finite() && blue.is_finite() && alpha.is_finite()) {
            return Err(format!(
                "finite values: a value is NaN or infinite at {place}"
            ));
        }
        // No subnormal value and no -0 (`spec/visual-design.md`, section 3): a target that
        // flushes subnormals to zero, or signs zero differently, then cannot change an
        // image's bits, nor its hash.
        if pixel.iter().any(|value| value.is_subnormal()) {
            return Err(format!("finite values: a subnormal value at {place}"));
        }
        if pixel.iter().any(|value| value.to_bits() == NEGATIVE_ZERO) {
            return Err(format!("finite values: a negative zero at {place}"));
        }
        if !(0.0..=1.0).contains(&alpha) {
            return Err(format!(
                "finite values: alpha {alpha} outside [0, 1] at {place}"
            ));
        }
    }
    Ok(())
}

/// Checks every law on the box `make` creates over the shared visual matrix, then at the random
/// cases `RANDOM_CASES` counts.
///
/// Over the matrix: at every image rate, size and index, each image's instant also under every
/// shutter of the matrix and at another of its rates, and at the matrix's instants on no image
/// grid.
///
/// The random cases come from a fixed seed: a rate (its terms up to 32 bits), a size (each
/// side up to 64 pixels), from two to eight indices, in the order drawn, a shutter and an
/// instant, the instant rendered under the drawn shutter as in the live context, so that a box
/// right only at the values of the matrix is caught.
///
/// # Errors
///
/// Returns the first law broken, naming it and where: the rate, the size, and the image index
/// or the instant, with the render context when the law renders in another; off the matrix,
/// at the simplest random case found to break it, after "Test failed: ", with the images drawn
/// in their order. Also fails when
/// [`crate::CountingAllocator`] is not installed, since the no-heap law could not be
/// checked, and when the machine cannot hold an image a law renders into (the library's
/// [`visual_core::VisualError::OutOfMemory`]), naming the pass and the place.
pub fn check_laws(make: &Factory<'_>) -> Result<(), String> {
    check_laws_with(make, Seams::REAL)
}

/// [`check_laws`], its images allocated and its heap operations counted by `seams`.
///
/// # Errors
///
/// As [`check_laws`], its images allocated and its heap operations counted by `seams`: the
/// first allocation or count refused, a count named as an allocation is.
fn check_laws_with(make: &Factory<'_>, seams: Seams) -> Result<(), String> {
    let _: usize = (seams.count)(&mut || ())?;
    let indices = image_indices();
    let sizes = image_sizes();
    for rate in image_rates() {
        // The images of every size at each index, in the order of `indices`: the references
        // of the size change law, rendered once by the laws at one size.
        let mut by_index: Vec<Vec<(ImageSize, Image)>> =
            indices.iter().map(|_| Vec::new()).collect();
        for &size in &sizes {
            let images = check_at(make, seams, rate, size, &indices)?;
            for (at_sizes, image) in by_index.iter_mut().zip(images) {
                at_sizes.push((size, image));
            }
        }
        check_sizes(make, seams, rate, &sizes, &indices, &by_index)?;
    }
    let cases = (
        rate_terms().prop_filter_map("a valid rate", |(numerator, denominator)| {
            ImageRate::new(numerator, denominator).ok()
        }),
        prop_oneof![small_size(), (1_u32..=64, 1_u32..=64)]
            .prop_filter_map("a valid size", |(width, height)| {
                ImageSize::new(width, height).ok()
            }),
        vec(u64_edges().prop_map(ImageIndex), 2..=8),
        shutter_terms().prop_filter_map("a valid shutter", |(numerator, denominator)| {
            Shutter::new(numerator, denominator).ok()
        }),
        instant_terms().prop_filter_map("a valid instant", |(numerator, denominator)| {
            Instant::new(numerator, denominator).ok()
        }),
    );
    runner(RANDOM_CASES)
        .run(&cases, |(rate, size, drawn, shutter, instant)| {
            check_at(make, seams, rate, size, &drawn)
                .and_then(|_| {
                    // A shutter and an instant off the matrix: the instant renders as the
                    // matrix's do, and in the context of the drawn shutter as in the live one.
                    let context = RenderContext::new(rate, shutter);
                    check_instants(make, seams, rate, size, &[instant], &[context])
                })
                .map_err(|law| {
                    // The order the images were drawn in, which the random-access and no-heap
                    // laws depend on, said on the same line as the law.
                    let order: Vec<String> =
                        drawn.iter().map(|index| index.0.to_string()).collect();
                    TestCaseError::fail(format!("{law}, images drawn [{}]", order.join(", ")))
                })
        })
        .map_err(|error: TestError<_>| {
            // Its first line says the law, where, and the images drawn in their order; the
            // shrunk case follows in Debug form over many lines, saying nothing more.
            error
                .to_string()
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned()
        })
}

/// Checks that one instance renders the same bits, and traces the same points of every size,
/// as a fresh one when the size of its output changes from one image to the next: every size
/// of `sizes` in turn, at each index, against `references`, the images of every size at each
/// index [`check_at`] returned, each a fresh instance's bits there.
fn check_sizes(
    make: &Factory<'_>,
    seams: Seams,
    rate: ImageRate,
    sizes: &[ImageSize],
    indices: &[ImageIndex],
    references: &[Vec<(ImageSize, Image)>],
) -> Result<(), String> {
    let mut switching = make();
    for (&index, at_sizes) in indices.iter().zip(references) {
        for (size, reference) in at_sizes {
            let size = *size;
            let location = place(rate, size, index);
            let here = Pass::at(&location);
            let image = render_fresh(
                seams,
                rate,
                switching.as_mut(),
                size,
                index,
                here.with(", after another size,"),
            )?;
            let fresh = make();
            if !same_bits(&image, reference) {
                return Err(format!(
                    "size change: rendering at another size first changes the bits at {location}"
                ));
            }
            // Every size's points, not only this one's: a box answering from the geometry
            // of the image it rendered last is caught too.
            for &traced in sizes {
                for point in points(traced) {
                    if trace_at_image(switching.as_ref(), rate, index, point)
                        != trace_at_image(fresh.as_ref(), rate, index, point)
                    {
                        return Err(format!(
                            "size change: ({}, {}) of size {}x{} traces differently after size {}x{} at {location}",
                            point.x(),
                            point.y(),
                            traced.width(),
                            traced.height(),
                            size.width(),
                            size.height()
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Checks every law at one rate and size, over `indices`, in their order, then the laws of time
/// ([`check_time`]), and returns the images one instance rendered at each index in that order,
/// each the bits a fresh instance renders alone there (the history law): the references of the
/// size change law ([`check_sizes`]).
fn check_at(
    make: &Factory<'_>,
    seams: Seams,
    rate: ImageRate,
    size: ImageSize,
    indices: &[ImageIndex],
) -> Result<Vec<Image>, String> {
    let mut first = make();
    let mut second = make();
    // Renders the same images in the same order as `first`, each into an image filled with
    // NaN first: only what rendering leaves unwritten can differ.
    let mut third = make();
    let mut references = Vec::new();
    for &index in indices {
        let location = place(rate, size, index);
        let here = Pass::at(&location);
        let image = render_fresh(seams, rate, first.as_mut(), size, index, here)?;
        check_values(&image, &location)?;
        let again = render_fresh(
            seams,
            rate,
            second.as_mut(),
            size,
            index,
            here.with(", a second instance,"),
        )?;
        if !same_bits(&again, &image) {
            return Err(format!(
                "determinism: two fresh instances differ at {location}"
            ));
        }
        let mut over = dirty(seams, size, here.with(" over other values"))?;
        render_image(
            seams,
            rate,
            third.as_mut(),
            &mut over,
            index,
            here.with(" over other values"),
        )?;
        if !same_bits(&over, &image) {
            return Err(format!(
                "overwrite: a value kept from before rendering at {location}"
            ));
        }
        references.push((index, image));
    }
    let mut shuffled = make();
    for (index, reference) in references.iter().rev() {
        let location = place(rate, size, *index);
        let here = Pass::at(&location);
        let image = render_fresh(
            seams,
            rate,
            shuffled.as_mut(),
            size,
            *index,
            here.with(", other images first,"),
        )?;
        if !same_bits(&image, reference) {
            return Err(format!(
                "random access: rendering other images first changes the bits at {location}"
            ));
        }
        for point in points(size) {
            let fresh = make();
            let expected: Trace = trace_at_image(fresh.as_ref(), rate, *index, point);
            if trace_at_image(fresh.as_ref(), rate, *index, point) != expected
                || trace_at_image(shuffled.as_ref(), rate, *index, point) != expected
                || trace_at_image(first.as_ref(), rate, *index, point) != expected
            {
                return Err(format!(
                    "pure trace: ({}, {}) traces differently at {location}",
                    point.x(),
                    point.y()
                ));
            }
        }
    }
    // Every image again, jumping between both ends of the matrix, each twice in a row,
    // the second time over other values: random access in any direction, and a box that
    // skips an image it rendered last.
    let mut jumping = make();
    for (index, reference) in from_both_ends(&references.iter().collect::<Vec<_>>()) {
        let location = place(rate, size, *index);
        let here = Pass::at(&location);
        let once = render_fresh(
            seams,
            rate,
            jumping.as_mut(),
            size,
            *index,
            here.with(", jumping between images,"),
        )?;
        let mut twice = dirty(seams, size, here.with(", the same image again,"))?;
        render_image(
            seams,
            rate,
            jumping.as_mut(),
            &mut twice,
            *index,
            here.with(", the same image again,"),
        )?;
        if !same_bits(&once, reference) || !same_bits(&twice, reference) {
            return Err(format!(
                "random access: rendering the images in another order, each twice, changes the bits at {location}"
            ));
        }
    }
    check_alone(make, seams, rate, size, &references)?;
    check_time(make, seams, rate, size, &references)?;
    Ok(references.into_iter().map(|(_, image)| image).collect())
}

/// Checks the laws of time at one rate and size: the temporal support law over the images'
/// instants ([`check_contexts`]), then the laws at the matrix's instants on no image grid
/// ([`check_instants`]), in that order.
fn check_time(
    make: &Factory<'_>,
    seams: Seams,
    rate: ImageRate,
    size: ImageSize,
    references: &[(ImageIndex, Image)],
) -> Result<(), String> {
    check_contexts(make, seams, rate, size, references)?;
    check_instants(make, seams, rate, size, &instants(), &other_contexts(rate))
}

/// The contexts an image's instant is rendered in besides its own: its rate under every shutter
/// of the matrix, and the matrix's next rate (its first after the last, or for a rate it does not
/// hold), its shutter closed, so that over the matrix's rates every neighbor pair is compared.
fn other_contexts(rate: ImageRate) -> Vec<RenderContext> {
    let rates = image_rates();
    let next = rates
        .iter()
        .position(|&held| held == rate)
        .and_then(|at| rates.get(at.saturating_add(1)))
        .or_else(|| rates.first())
        .copied()
        .unwrap_or(rate);
    shutters()
        .into_iter()
        .map(|shutter| RenderContext::new(rate, shutter))
        .chain([RenderContext::live(next)])
        .collect()
}

/// What `context` is, for a law's message: its rate and its shutter.
fn describe(context: &RenderContext) -> String {
    let (rate, shutter) = (context.rate(), context.shutter());
    format!(
        "rate {}/{}, shutter {}/{}",
        rate.numerator(),
        rate.denominator(),
        shutter.numerator(),
        shutter.denominator()
    )
}

/// Checks the temporal support law at one rate and size: every box renders its instant alone (the
/// only temporal support there is, `spec/visual-design.md`, section 11), so a fresh instance per
/// context renders each image's instant in every context of [`other_contexts`] with `references`'
/// bits, rendered in the rate's live context, and traces each point as there, with no heap
/// operation; a box reading the context's rate or shutter is refused. A fresh instance per
/// context renders no more images than the passes before it, so that a box whose bits change
/// with its history is refused by the history laws' names, not this one's.
///
/// It runs after every other law of [`check_at`] on the images, and before [`check_instants`],
/// so that a box breaking another law is refused by that law's name first.
fn check_contexts(
    make: &Factory<'_>,
    seams: Seams,
    rate: ImageRate,
    size: ImageSize,
    references: &[(ImageIndex, Image)],
) -> Result<(), String> {
    for context in other_contexts(rate) {
        let named = describe(&context);
        let how = format!(", in the context of {named},");
        let mut elsewhere = make();
        // The law below is the point support's, the only one there is: a support added later
        // breaks this match, so that it is not checked against the point's law until its own is
        // written.
        match elsewhere.temporal_support() {
            TemporalSupport::Point => {}
        }
        for (index, reference) in references {
            let location = place(rate, size, *index);
            let here = Pass::at(&location);
            let instant = Instant::of_image(rate, *index);
            let mut image = allocated(seams, size, here.with(&how))?;
            render_instant(
                seams,
                &context,
                elsewhere.as_mut(),
                &mut image,
                instant,
                here.with(&how),
            )?;
            if !same_bits(&image, reference) {
                return Err(format!(
                    "temporal support: a box that renders its instant alone renders other bits in the context of {named} than in its own, at {location}, instant {}/{}",
                    instant.numerator(),
                    instant.denominator()
                ));
            }
            for point in points(size) {
                let own = trace_at_image(elsewhere.as_ref(), rate, *index, point);
                if elsewhere.trace(instant, &context, point) != own {
                    return Err(format!(
                        "temporal support: ({}, {}) traces differently in the context of {named} than in its own, at {location}, instant {}/{}",
                        point.x(),
                        point.y(),
                        instant.numerator(),
                        instant.denominator()
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Where instant `instant` is rendered, for a law's message: the rate, the size and the instant.
fn place_instant(rate: ImageRate, size: ImageSize, instant: Instant) -> String {
    format!(
        "rate {}/{}, size {}x{}, instant {}/{}",
        rate.numerator(),
        rate.denominator(),
        size.width(),
        size.height(),
        instant.numerator(),
        instant.denominator()
    )
}

/// Checks the laws at `instants`, on no image grid, at one rate's live context and size: two
/// fresh instances render each with the same bits, finite, with no heap operation, and trace
/// each point alike, the first twice; a third renders each over other values with the same bits
/// (overwrite); other instances render them in other orders, and alone, with the same bits
/// (random access and history off the grid, [`check_instants_orders`]); and a fresh instance
/// per context of `contexts` renders and traces each as in the live context (temporal support
/// off the grid, [`check_instants_elsewhere`]).
/// A stateless box, every box until #35 step 8, renders any instant, not only an image's; a
/// stateful one is asked only the instants of its grid (`spec/visual-design.md`, section 14).
fn check_instants(
    make: &Factory<'_>,
    seams: Seams,
    rate: ImageRate,
    size: ImageSize,
    instants: &[Instant],
    contexts: &[RenderContext],
) -> Result<(), String> {
    let context = RenderContext::live(rate);
    let (mut first, mut second) = (make(), make());
    // Renders the same instants in the same order as `first`, each into an image filled with
    // NaN first: only what rendering leaves unwritten can differ.
    let mut third = make();
    let mut references = Vec::new();
    for &instant in instants {
        let location = place_instant(rate, size, instant);
        let here = Pass::at(&location);
        let mut image = allocated(seams, size, here)?;
        render_instant(seams, &context, first.as_mut(), &mut image, instant, here)?;
        check_values(&image, &location)?;
        let mut again = allocated(seams, size, here.with(", a second instance,"))?;
        render_instant(
            seams,
            &context,
            second.as_mut(),
            &mut again,
            instant,
            here.with(", a second instance,"),
        )?;
        if !same_bits(&again, &image) {
            return Err(format!(
                "determinism: two fresh instances differ at {location}"
            ));
        }
        let mut over = dirty(seams, size, here.with(" over other values"))?;
        render_instant(
            seams,
            &context,
            third.as_mut(),
            &mut over,
            instant,
            here.with(" over other values"),
        )?;
        if !same_bits(&over, &image) {
            return Err(format!(
                "overwrite: a value kept from before rendering at {location}"
            ));
        }
        for point in points(size) {
            // Each instance twice, and the two alike: pure, and the same in every instance.
            let once = first.trace(instant, &context, point);
            if first.trace(instant, &context, point) != once
                || second.trace(instant, &context, point) != once
            {
                return Err(format!(
                    "pure trace: ({}, {}) traces differently at {location}",
                    point.x(),
                    point.y()
                ));
            }
        }
        references.push((instant, image));
    }
    check_instants_orders(make, seams, rate, size, &references)?;
    check_instants_elsewhere(
        make,
        seams,
        rate,
        size,
        &references,
        contexts,
        first.as_ref(),
    )
}

/// Random access and history off the grid, for [`check_instants`], in the rate's live
/// context: an instance renders each instant of `references` in the reverse order; a fresh
/// instance per instant renders it alone; and an instance renders them jumping between both
/// ends, each twice in a row, the second time over other values; each with the bits of
/// `references`, rendered in order.
fn check_instants_orders(
    make: &Factory<'_>,
    seams: Seams,
    rate: ImageRate,
    size: ImageSize,
    references: &[(Instant, Image)],
) -> Result<(), String> {
    let context = RenderContext::live(rate);
    let mut reversed = make();
    for (instant, reference) in references.iter().rev() {
        let location = place_instant(rate, size, *instant);
        let here = Pass::at(&location);
        let how = ", other instants first,";
        let mut image = allocated(seams, size, here.with(how))?;
        render_instant(
            seams,
            &context,
            reversed.as_mut(),
            &mut image,
            *instant,
            here.with(how),
        )?;
        if !same_bits(&image, reference) {
            return Err(format!(
                "random access: rendering other instants first changes the bits at {location}"
            ));
        }
    }
    for (instant, reference) in references {
        let location = place_instant(rate, size, *instant);
        let here = Pass::at(&location);
        let mut alone = make();
        let mut image = allocated(seams, size, here.with(", alone,"))?;
        render_instant(
            seams,
            &context,
            alone.as_mut(),
            &mut image,
            *instant,
            here.with(", alone,"),
        )?;
        if !same_bits(&image, reference) {
            return Err(format!(
                "history: rendering the instants before it changes the bits at {location}"
            ));
        }
    }
    let mut jumping = make();
    for (instant, reference) in from_both_ends(&references.iter().collect::<Vec<_>>()) {
        let location = place_instant(rate, size, *instant);
        let here = Pass::at(&location);
        let mut once = allocated(seams, size, here.with(", jumping between instants,"))?;
        render_instant(
            seams,
            &context,
            jumping.as_mut(),
            &mut once,
            *instant,
            here.with(", jumping between instants,"),
        )?;
        let mut twice = dirty(seams, size, here.with(", the same instant again,"))?;
        render_instant(
            seams,
            &context,
            jumping.as_mut(),
            &mut twice,
            *instant,
            here.with(", the same instant again,"),
        )?;
        if !same_bits(&once, reference) || !same_bits(&twice, reference) {
            return Err(format!(
                "random access: rendering the instants in another order, each twice, changes the bits at {location}"
            ));
        }
    }
    Ok(())
}

/// The temporal support law off the grid, for [`check_instants`]: a fresh instance per context
/// of `contexts` renders each instant of `references` with its bits, rendered in the rate's
/// live context, and traces each point as `first` does there.
fn check_instants_elsewhere(
    make: &Factory<'_>,
    seams: Seams,
    rate: ImageRate,
    size: ImageSize,
    references: &[(Instant, Image)],
    contexts: &[RenderContext],
    first: &dyn VisualBox,
) -> Result<(), String> {
    let context = RenderContext::live(rate);
    for other in contexts {
        let named = describe(other);
        let how = format!(", in the context of {named},");
        let mut elsewhere = make();
        for (instant, reference) in references {
            let location = place_instant(rate, size, *instant);
            let here = Pass::at(&location);
            let mut image = allocated(seams, size, here.with(&how))?;
            render_instant(
                seams,
                other,
                elsewhere.as_mut(),
                &mut image,
                *instant,
                here.with(&how),
            )?;
            if !same_bits(&image, reference) {
                return Err(format!(
                    "temporal support: a box that renders its instant alone renders other bits in the context of {named} than in its own, at {location}"
                ));
            }
            for point in points(size) {
                if elsewhere.trace(*instant, other, point) != first.trace(*instant, &context, point)
                {
                    return Err(format!(
                        "temporal support: ({}, {}) traces differently in the context of {named} than in its own, at {location}",
                        point.x(),
                        point.y()
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Checks the history law at one rate and size: every image of `references`, each rendered
/// by one instance after the ones before it, has the bits a fresh instance renders alone
/// there, so that a box whose bits change once it has rendered anything is caught at an index
/// neither end of the matrix shows (the passes in reverse and jumping render those after
/// other images too).
fn check_alone(
    make: &Factory<'_>,
    seams: Seams,
    rate: ImageRate,
    size: ImageSize,
    references: &[(ImageIndex, Image)],
) -> Result<(), String> {
    for (index, reference) in references {
        let location = place(rate, size, *index);
        let here = Pass::at(&location);
        let mut alone = make();
        let image = render_fresh(
            seams,
            rate,
            alone.as_mut(),
            size,
            *index,
            here.with(", alone,"),
        )?;
        if !same_bits(&image, reference) {
            return Err(format!(
                "history: rendering the images before it changes the bits at {location}"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "laws_tests.rs"]
mod tests;
