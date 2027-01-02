//! Tests of the GPU renderer: the CPU reference's bits at every point of the visual test
//! matrix and at random squares, in bands of any height, and every way it can fail.

use alloc::sync::Arc;
use core::cell::Cell;
use core::convert::Infallible;
use core::fmt::Write as _;
use core::future::Future;
use core::ops::ControlFlow;
use core::pin::{Pin, pin};
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::{Context, Poll};

use visual_boxes::Square;
use visual_core::{
    ALPHA8_THRESHOLDS, DisplayImage, Image, ImageIndex, ImageRange, ImageRate, ImageSize, Instant,
    RenderContext, SRGB8_THRESHOLDS, Seconds, Shutter, VisualBox, VisualError, render_sequence,
};
use visual_testkit::generate::{rate_terms, seconds_terms, side, small_size, u64_edges, wide_size};
use visual_testkit::matrix::{
    SHUTTERS, image_indices, image_rates, image_sizes, instants, shutters,
};
use visual_testkit::proptest::prelude::Rng as _;
use visual_testkit::proptest::prelude::prop_oneof;
use visual_testkit::proptest::test_runner::{RngAlgorithm, TestCaseError, TestRng};
use visual_testkit::runner::runner;

use super::{
    DISPLAY_WORKGROUP, EncodeCost, Footprint, GpuError, GpuSquare, PARAMS_BYTES, PLACEMENT_BYTES,
    RenderCost, SQUARE_WORKGROUP, block_on, display_band, driver_text, encode_band_bytes,
    encode_cost, footprint, render_band_bytes, render_cost,
};

/// The GPU the tests render on: the first of any API, its band asserted to be the one its
/// device's own limits give ([`own_band`]) before any test sizes its work by it.
fn gpu() -> GpuSquare {
    let gpu = GpuSquare::new(wgpu::Backends::all()).expect("a GPU (a software one in CI)");
    assert_eq!(
        gpu.band_bytes,
        own_band(&gpu.device.limits()),
        "the band of the device's own limits"
    );
    gpu
}

/// The bytes of values a band holds on a device of `limits`, written here apart from the
/// code under test: one storage binding, and one buffer that also holds the pass's two
/// timestamps of 8 bytes each after its values.
fn own_band(limits: &wgpu::Limits) -> u64 {
    limits
        .max_storage_buffer_binding_size
        .min(limits.max_buffer_size.saturating_sub(16))
}

/// What a test knows of the band of the renderer it asserts ([`assert_bands`]), never read
/// from the code under test.
#[derive(Clone, Copy)]
pub(crate) enum Band {
    /// The band of its device's own limits ([`own_band`]), asserted exactly.
    Own,
    /// The bytes the test set itself, asserted exactly.
    Set(u64),
    /// The band already asserted where the renderer was made ([`gpu`], or a test that set
    /// it): a shared helper that receives either ([`compare`], [`first_encoding_difference`]).
    Made,
}

/// Asserts the bands that rendering and encoding an image of `size` on `gpu` take, before a
/// test does any of that work, against counts computed here apart from the code under test:
/// a band holds as many whole rows (to render) or pixels (to encode) of
/// [`Image::PIXEL_BYTES`] bytes of values as its bytes allow, at least one, at most the
/// image's. A mutant of the band's size (one pixel or one row a band, which would run a pass
/// a pixel) then fails here at once instead of running the work it sizes. The band itself is
/// asserted first, as `known` says ([`Band`]).
pub(crate) fn assert_bands(gpu: &GpuSquare, size: ImageSize, known: Band) {
    let band = match known {
        Band::Own => own_band(&gpu.device.limits()),
        Band::Set(bytes) => bytes,
        Band::Made => gpu.band_bytes,
    };
    assert_eq!(gpu.band_bytes, band, "the band of {size:?}");
    let row_bytes = u64::from(size.width())
        .checked_mul(Image::PIXEL_BYTES)
        .expect("a row's bytes fit");
    let rows = u32::try_from(band.checked_div(row_bytes).expect("a row holds a pixel"))
        .unwrap_or(u32::MAX)
        .clamp(1, size.height());
    let pixels = size.pixels();
    let per_band = (band / Image::PIXEL_BYTES).clamp(1, pixels);
    let encoded = u32::try_from(pixels.div_ceil(per_band)).expect("a count of bands");
    assert_eq!(
        gpu.cost(size).bands,
        size.height().div_ceil(rows),
        "the bands of rendering {size:?} in bands of {band} bytes"
    );
    assert_eq!(
        gpu.encode_cost(size).bands,
        encoded,
        "the bands of encoding {size:?} in bands of {band} bytes"
    );
}

/// A square driven at a rate, as an output drives it: image `n` is the instant of image `n` at
/// that rate (`spec/visual-design.md`, section 11).
#[derive(Debug, Clone, Copy)]
struct Rated {
    /// The square.
    square: Square,
    /// The rate it is driven at.
    rate: ImageRate,
}

impl Rated {
    /// The live context of its rate, its shutter closed, as a live output's.
    const fn context(&self) -> RenderContext {
        RenderContext::live(self.rate)
    }

    /// The instant of image `index`.
    fn at(&self, index: ImageIndex) -> Instant {
        self.context().instant_of(index)
    }

    /// Renders image `index` on the CPU, the reference, into `output`.
    fn cpu(&self, index: ImageIndex, output: &mut Image) {
        let mut square = self.square;
        square.render(self.at(index), &self.context(), output);
    }
}

/// The square of these terms, driven at `rate`.
fn square(rate: ImageRate, side: u32, cycle: (u32, u32)) -> Rated {
    Rated {
        square: Square::new(side, Seconds::new(cycle.0, cycle.1).expect("a valid cycle"))
            .expect("a valid side"),
        rate,
    }
}

/// The first value whose bits differ between `gpu` and the CPU reference `cpu`, if any.
fn first_difference(gpu: &Image, cpu: &Image) -> Option<(usize, f32, f32)> {
    gpu.values()
        .iter()
        .zip(cpu.values())
        .position(|(ours, theirs)| ours.to_bits() != theirs.to_bits())
        .map(|at| (at, gpu.values()[at], cpu.values()[at]))
}

/// Renders image `index` of `visual` at `size` on `gpu` and on the CPU, and says where they
/// differ, the bands asserted first ([`assert_bands`]; the band itself where `gpu` was made:
/// by [`gpu`], or by the test that set it).
fn compare(
    gpu: &GpuSquare,
    visual: &Rated,
    index: ImageIndex,
    size: ImageSize,
) -> Result<(), String> {
    assert_bands(gpu, size, Band::Made);
    let mut ours = Image::try_new(size)?;
    // Not the value any pixel renders: a band left unwritten shows.
    ours.rows_mut().flatten().for_each(|value| *value = -1.0);
    gpu.render(
        &visual.square,
        visual.at(index),
        &visual.context(),
        &mut ours,
    )
    .map_err(|error| error.to_string())?;
    let mut theirs = Image::try_new(size)?;
    visual.cpu(index, &mut theirs);
    match first_difference(&ours, &theirs) {
        None => Ok(()),
        Some((at, gpu_value, cpu_value)) => Err(format!(
            "{visual:?} image {} at {}x{}: value {at} is {gpu_value:e} on the GPU, \
             {cpu_value:e} on the CPU",
            index.0,
            size.width(),
            size.height()
        )),
    }
}

#[test]
fn gives_the_cpu_references_bits_across_the_matrix() {
    // Every rate, size and index of the visual test matrix, for sides from none to the
    // full height and cycles from a hundredth of a second to a long odd one.
    let gpu = gpu();
    let mut images = 0_u32;
    for rate in image_rates() {
        for side in [0, 1, 39_322, Square::FULL_SIDE - 1, Square::FULL_SIDE] {
            for cycle in [(1, 100), (1001, 1000), (7919, 3)] {
                let visual = square(rate, side, cycle);
                for size in image_sizes() {
                    // Every size of the matrix fits one band on every WebGPU device (a row
                    // or column of the longest side, 256 KiB): one submission an image.
                    assert_eq!(gpu.cost(size).bands, 1, "{size:?} in one band");
                    for index in image_indices() {
                        assert_eq!(compare(&gpu, &visual, index, size), Ok(()));
                        images += 1;
                    }
                }
            }
        }
    }
    assert_eq!(images, 7 * 5 * 3 * 6 * 6, "every image of the matrix");
}

#[test]
fn gives_the_cpu_references_bits_at_the_matrix_instants_on_no_image_grid() {
    // The instants no image of the matrix is at, up to the largest numerator, for the sides
    // and cycles of the matrix test above, at every size of the matrix.
    let gpu = gpu();
    let context = RenderContext::live(ImageRate::new(60, 1).expect("a valid rate"));
    let mut images = 0_u32;
    for at in instants() {
        for side in [0, 1, 39_322, Square::FULL_SIDE - 1, Square::FULL_SIDE] {
            for cycle in [(1, 100), (1001, 1000), (7919, 3)] {
                let mut visual =
                    Square::new(side, Seconds::new(cycle.0, cycle.1).expect("a valid cycle"))
                        .expect("a valid side");
                for size in image_sizes() {
                    assert_bands(&gpu, size, Band::Own);
                    let mut ours = Image::try_new(size).expect("room for the image");
                    // Not the value any pixel renders: a band left unwritten shows.
                    ours.rows_mut().flatten().for_each(|value| *value = -1.0);
                    assert_eq!(
                        gpu.render(&visual, at, &context, &mut ours)
                            .map_err(|error| error.to_string()),
                        Ok(()),
                        "rendered"
                    );
                    let mut theirs = Image::try_new(size).expect("room for the image");
                    visual.render(at, &context, &mut theirs);
                    assert_eq!(
                        first_difference(&ours, &theirs),
                        None,
                        "{}/{} s, side {side}, cycle {cycle:?}, {size:?}",
                        at.numerator(),
                        at.denominator()
                    );
                    images += 1;
                }
            }
        }
    }
    assert_eq!(images, 5 * 5 * 3 * 6, "every instant of the matrix");
}

#[test]
fn refuses_under_every_open_shutter_before_any_gpu_work() {
    // Every open shutter of the matrix and the smallest open one, 1/(2³² − 1), at every rate of
    // the matrix: the square renders its instant alone, so each refuses it as the CPU does,
    // naming the shutter's own terms, and the image keeps every value it held.
    let gpu = gpu();
    let size = ImageSize::new(4, 3).expect("a valid size");
    assert_bands(&gpu, size, Band::Own);
    let mut refusals = 0_u32;
    for rate in image_rates() {
        for (numerator, denominator) in SHUTTERS
            .into_iter()
            .filter(|&(open, _)| open != 0)
            .chain([(1, u32::MAX)])
        {
            let context = RenderContext::new(
                rate,
                Shutter::new(numerator, denominator).expect("a valid shutter"),
            );
            let visual = square(rate, 39_322, (1001, 1000));
            let mut image = Image::try_new(size).expect("room for the image");
            image.rows_mut().flatten().for_each(|value| *value = 0.25);
            assert_eq!(
                gpu.render(
                    &visual.square,
                    visual.at(ImageIndex(7)),
                    &context,
                    &mut image
                ),
                Err(GpuError::Visual(VisualError::PointUnderOpenShutter {
                    numerator,
                    denominator
                })),
                "{numerator}/{denominator} at {rate:?}"
            );
            assert!(
                image
                    .values()
                    .iter()
                    .all(|value| value.to_bits() == 0.25_f32.to_bits()),
                "the image untouched: {numerator}/{denominator} at {rate:?}"
            );
            refusals += 1;
        }
    }
    assert_eq!(refusals, 7 * 4, "every rate, each open shutter");
}

#[test]
fn renders_or_refuses_each_context_of_the_matrix_as_the_cpu_sequence_does() {
    // The law both renderers are held to: in every context of the matrix (each rate under each
    // shutter), the GPU's render of an image and the CPU reference's sequence of that one image
    // ([`render_sequence`]) refuse alike, with the same error, or give the same bits.
    let gpu = gpu();
    let size = ImageSize::new(5, 3).expect("a valid size");
    assert_bands(&gpu, size, Band::Own);
    let (mut rendered, mut refused) = (0_u32, 0_u32);
    for rate in image_rates() {
        for shutter in shutters() {
            let context = RenderContext::new(rate, shutter);
            for index in [ImageIndex(1), ImageIndex(u64::MAX)] {
                let visual = square(rate, 39_322, (1001, 1000));
                let mut ours = Image::try_new(size).expect("room for the image");
                ours.rows_mut().flatten().for_each(|value| *value = -1.0);
                let mut theirs = Image::try_new(size).expect("room for the image");
                theirs.rows_mut().flatten().for_each(|value| *value = -1.0);
                let gpu_outcome = gpu.render(
                    &visual.square,
                    context.instant_of(index),
                    &context,
                    &mut ours,
                );
                let mut square = visual.square;
                let cpu_outcome = render_sequence(
                    &mut square,
                    &context,
                    ImageRange::new(index, 1).expect("one image"),
                    &mut theirs,
                    |_, _| ControlFlow::<Infallible>::Continue(()),
                )
                .map(drop)
                .map_err(GpuError::Visual);
                assert_eq!(gpu_outcome, cpu_outcome, "{context:?} image {}", index.0);
                assert_eq!(
                    first_difference(&ours, &theirs),
                    None,
                    "{context:?} image {}: the same bits, or both images untouched",
                    index.0
                );
                if gpu_outcome.is_ok() {
                    rendered += 1;
                } else {
                    refused += 1;
                }
            }
        }
    }
    assert_eq!(
        (rendered, refused),
        (7 * 2, 7 * 3 * 2),
        "each rate's closed context rendered, its open ones refused"
    );
}

#[test]
fn gives_the_cpu_references_bits_for_random_squares() {
    let gpu = gpu();
    let cases = (
        rate_terms(),
        side(),
        seconds_terms(),
        prop_oneof![small_size(), wide_size()],
        u64_edges(),
    );
    let verdict = runner(256).run(&cases, |(rate, side, cycle, (width, height), index)| {
        let rate = ImageRate::new(rate.0, rate.1).map_err(|_| TestCaseError::fail("a rate"))?;
        let size = ImageSize::new(width, height).map_err(|_| TestCaseError::fail("a size"))?;
        compare(&gpu, &square(rate, side, cycle), ImageIndex(index), size)
            .map_err(TestCaseError::fail)
    });
    assert_eq!(verdict.map_err(|error| error.to_string()), Ok(()));
}

#[test]
fn keeps_a_band_and_its_timestamps_within_the_largest_buffer() {
    // Buffers of at most 2,176 bytes, eight rows of 17 pixels: a band of eight rows would
    // leave no room for its pass's two timestamps in its readback; the band takes seven.
    let gpu = GpuSquare::open(
        wgpu::Backends::all(),
        |limits| wgpu::Limits {
            max_buffer_size: 17 * 16 * 8,
            max_storage_buffer_binding_size: 17 * 16 * 8,
            ..limits
        },
        true,
    )
    .expect("a GPU (a software one in CI)");
    let size = ImageSize::new(17, 9).expect("a valid size");
    assert_eq!(gpu.cost(size).bands, 2, "seven rows, then two");
    let visual = square(
        ImageRate::new(60, 1).expect("a valid rate"),
        39_322,
        (1001, 1000),
    );
    let mut image = Image::try_new(size).expect("room for the image");
    assert_eq!(
        gpu.render(
            &visual.square,
            visual.at(ImageIndex(7)),
            &visual.context(),
            &mut image
        ),
        Ok(())
    );
    let mut reference = Image::try_new(size).expect("room for the image");
    visual.cpu(ImageIndex(7), &mut reference);
    assert_eq!(first_difference(&image, &reference), None);
}

#[test]
fn times_every_band_of_an_image_beyond_one_binding() {
    // Bindings of eight rows of 17 pixels (the display's thresholds, 2,040 bytes, bound
    // too): the image takes two bands to render and two to encode, each pass timed into
    // the same timestamps buffer, which is cleared before each resolve, so that a band whose
    // timestamps the GPU left unwritten reads 0 (unmeasured), never the band before's. Every
    // band renders and encodes the same bits as the CPU, and the time is some work well under
    // a second, or unmeasured.
    let gpu = GpuSquare::open(
        wgpu::Backends::all(),
        |limits| wgpu::Limits {
            max_storage_buffer_binding_size: 17 * 16 * 8,
            ..limits
        },
        true,
    )
    .expect("a GPU (a software one in CI)");
    let size = ImageSize::new(17, 9).expect("a valid size");
    assert_eq!(
        (gpu.cost(size).bands, gpu.encode_cost(size).bands),
        (2, 2),
        "eight rows then one; 136 pixels then 17"
    );
    let visual = square(
        ImageRate::new(60, 1).expect("a valid rate"),
        39_322,
        (1001, 1000),
    );
    let mut reference = Image::try_new(size).expect("room for the image");
    visual.cpu(ImageIndex(7), &mut reference);
    let mut expected = DisplayImage::try_new(size).expect("room");
    expected.encode(&reference).expect("the same size");
    let work = |took: Option<f64>| {
        took.is_none_or(|nanoseconds| nanoseconds > 0.0_f64 && nanoseconds < 1e9_f64)
    };
    // Repeated: Metal leaves some passes' timestamps unwritten (seen 2026-11-19 on an Apple M2
    // Pro; how many, `spec/gpu-time-runs.txt`), so that a band after a measured one is
    // unmeasured in some of these runs.
    for _ in 0_u32..16 {
        let mut image = Image::try_new(size).expect("room for the image");
        let rendering = gpu
            .timed_render(
                &visual.square,
                visual.at(ImageIndex(7)),
                &visual.context(),
                &mut image,
            )
            .expect("rendered");
        assert!(work(rendering), "rendered in bands: {rendering:?}");
        assert_eq!(
            first_difference(&image, &reference),
            None,
            "rendered in bands"
        );
        let mut display = DisplayImage::try_new(size).expect("room");
        let encoding = gpu.timed_encode(&reference, &mut display).expect("encoded");
        assert!(work(encoding), "encoded in bands: {encoding:?}");
        assert_eq!(display.bytes(), expected.bytes(), "encoded in bands");
    }
}

#[test]
fn renders_the_same_pixels_in_bands_of_any_height() {
    // 17 x 9 pixels, rendered in bands of 1, 2, 4 and 8 rows (the last band shorter), in
    // one band of exactly the image, and in one band larger than it.
    let size = ImageSize::new(17, 9).expect("a valid size");
    let visual = square(
        ImageRate::new(60, 1).expect("a valid rate"),
        39_322,
        (1001, 1000),
    );
    let row = 17 * Image::PIXEL_BYTES;
    for rows in [1, 2, 4, 8, 9, 1000] {
        let mut banded = gpu();
        banded.band_bytes = row * rows;
        for index in image_indices() {
            assert_eq!(
                compare(&banded, &visual, index, size),
                Ok(()),
                "bands of {rows} rows"
            );
        }
    }
    // A band smaller than a row still renders one row at a time.
    let mut thin = gpu();
    thin.band_bytes = row - 1;
    assert_eq!(compare(&thin, &visual, ImageIndex(59), size), Ok(()));
}

#[test]
fn renders_from_several_threads_on_one_gpu() {
    // Threads sharing one device: a thread's poll may run another's mapping callback after
    // that other thread's own poll returned, so each read back waits for its own mapping.
    // Bands of one row: one read back a row, many in flight at once.
    let size = ImageSize::new(17, 9).expect("a valid size");
    let visual = square(
        ImageRate::new(60, 1).expect("a valid rate"),
        39_322,
        (1001, 1000),
    );
    let mut shared = gpu();
    shared.band_bytes = 17 * Image::PIXEL_BYTES;
    let shared = &shared;
    let visual = &visual;
    std::thread::scope(|threads| {
        let workers: Vec<_> = (0..8_u64)
            .map(|thread| {
                threads.spawn(move || {
                    (0..16_u64)
                        .map(|image| {
                            let index = ImageIndex(thread.saturating_mul(16).saturating_add(image));
                            compare(shared, visual, index, size)
                        })
                        .collect::<Result<Vec<()>, String>>()
                })
            })
            .collect();
        for worker in workers {
            assert_eq!(
                worker.join().map_err(|_| "a thread panicked"),
                Ok(Ok(Vec::from([(); 16])))
            );
        }
    });
}

#[test]
fn makes_its_instance_with_every_choice_explicit() {
    for backends in [
        wgpu::Backends::DX12,
        wgpu::Backends::all(),
        wgpu::Backends::VULKAN,
    ] {
        let descriptor = super::described(backends);
        assert_eq!(descriptor.backends, backends, "the backends asked");
        assert_eq!(
            descriptor.flags,
            wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL,
            "a release build's flags, in every build"
        );
        assert!(
            matches!(
                descriptor.backend_options.dx12.shader_compiler,
                wgpu::Dx12Compiler::Fxc
            ),
            "FXC, never `Auto`"
        );
        assert!(descriptor.display.is_none(), "no display");
    }
}

/// On Windows, the checks' tests run on WARP through Direct3D 12, as the Windows job claims:
/// wgpu drops a backend it cannot make without an error, and picks another adapter where one
/// answers, so a test asserts the adapter the shared GPU opened, by the name WARP gives
/// itself and the API, rather than passing on another (the sibling of wgsl-test's, from the
/// review of the fixes of the WGSL proof suite's Windows job, #53 step 2). The checks run on
/// Windows only as CI's Windows part.
#[cfg(windows)]
#[test]
fn runs_on_warp_through_direct3d_12_on_windows() {
    assert_eq!(
        gpu().adapter(),
        "Microsoft Basic Render Driver (dx12)",
        "the shared GPU on WARP, through Direct3D 12"
    );
}

#[test]
fn names_its_gpu() {
    let gpu = gpu();
    assert!(
        gpu.adapter().ends_with(')') && gpu.adapter().contains(" ("),
        "{}",
        gpu.adapter()
    );
    // The first adapter, asked for apart, as `open` asks for it: its name and its driver
    // are the ones the GPU gives.
    let instance = wgpu::Instance::new(super::described(wgpu::Backends::all()));
    let mut info = None;
    block_on(pin!(async {
        info = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .ok()
            .map(|adapter| adapter.get_info());
    }));
    let info = info.expect("the first adapter");
    assert_eq!(
        (gpu.adapter(), gpu.driver()),
        (
            format!("{} ({})", info.name, info.backend).as_str(),
            driver_text(&info.driver, &info.driver_info).as_str()
        )
    );
}

#[test]
fn names_a_driver_as_wgpu_gives_it_and_a_dash_for_none() {
    // Metal gives no driver (its driver is the system's); Vulkan gives one, and its version.
    for (driver, info, text) in [
        ("", "", "-"),
        (" ", "\t", "-"),
        ("llvmpipe", "Mesa 24.0.5", "llvmpipe Mesa 24.0.5"),
        ("llvmpipe", "", "llvmpipe"),
        ("", "Mesa 24.0.5", "Mesa 24.0.5"),
    ] {
        assert_eq!(driver_text(driver, info), text, "{driver:?} {info:?}");
    }
}

#[test]
fn says_when_no_gpu_answers() {
    assert!(matches!(
        GpuSquare::new(wgpu::Backends::empty()),
        Err(GpuError::NoAdapter(_))
    ));
}

#[test]
fn says_when_the_gpu_refuses_a_device() {
    let refused = GpuSquare::open(
        wgpu::Backends::all(),
        |limits| wgpu::Limits {
            max_bind_groups: limits.max_bind_groups.saturating_add(1),
            ..limits
        },
        true,
    );
    assert!(matches!(refused, Err(GpuError::NoDevice(_))), "{refused:?}");
}

#[test]
fn refuses_what_the_gpu_refuses_while_opening_never_panicking() {
    // A buffer limit below the thresholds' table (2,040 bytes): wgpu's default handler of
    // the refusal would panic.
    let refused = GpuSquare::open(
        wgpu::Backends::all(),
        |limits| wgpu::Limits {
            max_buffer_size: 4,
            ..limits
        },
        true,
    );
    assert!(
        matches!(&refused, Err(GpuError::Refused(why)) if !why.is_empty()),
        "{refused:?}"
    );
}

#[test]
fn catches_every_kind_of_gpu_error() {
    let gpu = gpu();
    // A shader the front end refuses: a validation error, caught.
    let invalid = super::scoped(&gpu.device, &mut || {
        drop(GpuSquare::pipeline(&gpu.device, "invalid", "fn main( {"));
    });
    assert!(invalid.is_some_and(|why| !why.is_empty()), "refused");
    assert_eq!(
        super::scoped(&gpu.device, &mut || {}),
        None,
        "nothing refused"
    );
    // A lost device's failure first; then, on a lost device, what the scopes caught as a
    // loss; then a refusal, whatever failed; then the work's own. Every combination of the
    // work's outcome, the scopes' catch and the device's loss (finding K14-2 of the sixth deep
    // review of visual block 2 (#34): work not read back on an intact device was a loss).
    let not_read = || Err(GpuError::NotRead("not read".to_owned()));
    let lost = || Err(GpuError::Lost("not read".to_owned()));
    let why = || Some("why".to_owned());
    let refused = || Err(GpuError::Refused("why".to_owned()));
    let caught_lost = || Err(GpuError::Lost("why".to_owned()));
    for (done, caught, device_lost, outcome, case) in [
        (Ok(Some(3_u64)), None, false, Ok(Some(3)), "done"),
        (
            Ok(Some(3)),
            None,
            true,
            Ok(Some(3)),
            "done, everything given back, then lost",
        ),
        (Ok(Some(3)), why(), false, refused(), "refused"),
        (
            Ok(Some(3)),
            why(),
            true,
            caught_lost(),
            "caught on a lost device: lost, never a refusal",
        ),
        (not_read(), None, false, not_read(), "not read back"),
        (not_read(), None, true, lost(), "lost, nothing caught"),
        (
            not_read(),
            why(),
            false,
            refused(),
            "refused, then not read back",
        ),
        (
            not_read(),
            why(),
            true,
            lost(),
            "lost: its own failure first",
        ),
    ] {
        assert_eq!(
            super::classified(done, caught, device_lost),
            outcome,
            "{case}"
        );
    }
    // Finding H14-2 of the fifth deep review of visual block 2 (#34): scopes that did not
    // answer on a lost device were documented as a refusal without condition; a loss.
    assert_eq!(
        super::classified(Ok(()), Some(super::NOT_ANSWERED.to_owned()), true),
        Err(GpuError::Lost(super::NOT_ANSWERED.to_owned())),
        "unanswered scopes on a lost device"
    );
    // Scopes that did not answer at once: the work taken as refused, saying so.
    let unanswered = super::classified(Ok(()), Some(super::NOT_ANSWERED.to_owned()), false);
    assert_eq!(
        unanswered.map_err(|error| error.to_string()),
        Err("the GPU refused the work: the GPU did not answer at once".to_owned()),
        "unanswered scopes"
    );
    // Every kind of error a scope can catch, among them the back end's own failures
    // (`Internal`): a new kind in a later wgpu fails to compile here.
    for filter in super::ERROR_FILTERS {
        match filter {
            wgpu::ErrorFilter::Validation
            | wgpu::ErrorFilter::OutOfMemory
            | wgpu::ErrorFilter::Internal => {}
        }
    }
    assert_eq!(
        super::ERROR_FILTERS,
        [
            wgpu::ErrorFilter::Validation,
            wgpu::ErrorFilter::OutOfMemory,
            wgpu::ErrorFilter::Internal
        ]
    );
}

#[test]
fn says_when_the_device_is_lost() {
    let gpu = gpu();
    gpu.device.destroy();
    let mut image =
        Image::try_new(ImageSize::new(4, 2).expect("a valid size")).expect("room for it");
    assert_bands(&gpu, image.size(), Band::Own);
    let visual = square(ImageRate::new(1, 1).expect("a valid rate"), 1, (1, 1));
    let lost = gpu.render(
        &visual.square,
        visual.at(ImageIndex(0)),
        &visual.context(),
        &mut image,
    );
    assert!(matches!(lost, Err(GpuError::Lost(_))), "{lost:?}");
}

#[test]
fn says_when_the_device_is_lost_while_its_work_is_read() {
    // Destroyed during the wait, after the mapping was asked: wgpu still maps the buffer
    // (its answer is a success), then refuses the view of it, the buffer being destroyed with
    // the device. wgpu's destroy only marks the device invalid (wgpu-core 30.0.2
    // src/device/global.rs:1966), the rest following in its own code, whatever the back end.
    // A device its driver loses in that window is not tested: no test can make a driver
    // lose one.
    let mut gpu = gpu();
    gpu.wait = |device| {
        device.destroy();
        device.poll(wgpu::PollType::wait_indefinitely())
    };
    let mut image =
        Image::try_new(ImageSize::new(4, 2).expect("a valid size")).expect("room for it");
    assert_bands(&gpu, image.size(), Band::Own);
    let visual = square(ImageRate::new(1, 1).expect("a valid rate"), 1, (1, 1));
    let lost = gpu.render(
        &visual.square,
        visual.at(ImageIndex(0)),
        &visual.context(),
        &mut image,
    );
    // wgpu-core's own words, the same on every back end: the view refused by its validation.
    assert_eq!(
        lost,
        Err(GpuError::Lost(
            "Buffer view error: Validation Error\n\nCaused by:\n  Buffer with 'readback' label \
             has been destroyed\n"
                .to_owned()
        ))
    );
}

#[test]
fn says_when_the_wait_for_the_work_runs_out() {
    // The error wgpu itself returns from a wait given a timeout that runs out before the
    // work is done (wgpu-core 30.0.2 src/device/resource.rs:967, then src/device/life.rs:150),
    // here at once: the one error a wait with no submission index can have. The wait every
    // GPU opened makes has no timeout, so it never returns it; how a pass takes it is
    // what is tested.
    let mut gpu = gpu();
    gpu.wait = |_| Err(wgpu::PollError::Timeout);
    let mut image =
        Image::try_new(ImageSize::new(4, 2).expect("a valid size")).expect("room for it");
    assert_bands(&gpu, image.size(), Band::Own);
    let visual = square(ImageRate::new(1, 1).expect("a valid rate"), 1, (1, 1));
    let outcome = gpu.render(
        &visual.square,
        visual.at(ImageIndex(0)),
        &visual.context(),
        &mut image,
    );
    assert_eq!(
        outcome,
        Err(GpuError::NotRead(
            "The requested Wait timed out before the submission was completed.".to_owned()
        )),
        "a wait run out, on an intact device"
    );
}

#[test]
fn answers_every_mapping_whatever_ends_it() {
    // `GpuSquare::map_read` waits for the mapping's answer on a channel, an error only if
    // wgpu dropped the answer uncalled, which it says it never does (wgpu-core 30.0.2
    // src/resource.rs:660). Each way a mapping can end before its wait is tried on the
    // device: it is answered every time, a success or an error, never dropped. A device
    // destroyed once the mapping is asked still maps it (the view of it is then refused:
    // [`says_when_the_device_is_lost_while_its_work_is_read`]).
    for (case, mapped) in [
        ("nothing in the way", true),
        ("the device destroyed before the mapping", false),
        ("the device destroyed before the wait", true),
        ("the buffer destroyed before the wait", false),
        ("the buffer unmapped before the wait", false),
        ("the buffer dropped before the wait", false),
    ] {
        let gpu = gpu();
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapped"),
            size: 64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if case == "the device destroyed before the mapping" {
            gpu.device.destroy();
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |outcome| {
                let _sent = sender.send(outcome.is_ok());
            });
        match case {
            "the device destroyed before the wait" => gpu.device.destroy(),
            "the buffer destroyed before the wait" => buffer.destroy(),
            "the buffer unmapped before the wait" => buffer.unmap(),
            "the buffer dropped before the wait" => drop(buffer),
            _ => {}
        }
        let waited = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        assert_eq!(
            waited.ok(),
            Some(wgpu::PollStatus::QueueEmpty),
            "{case}: the wait"
        );
        assert_eq!(receiver.recv(), Ok(mapped), "{case}: the answer");
    }
}

#[test]
fn shows_each_error_in_one_line() {
    for (error, line) in [
        (
            GpuError::NoAdapter("none".to_owned()),
            "no GPU adapter: none",
        ),
        // The answers preset before each request, which wgpu's native futures replace.
        (
            GpuError::NoAdapter(super::NOT_ANSWERED.to_owned()),
            "no GPU adapter: the GPU did not answer at once",
        ),
        (
            GpuError::NoDevice(super::NOT_ANSWERED.to_owned()),
            "no GPU device: the GPU did not answer at once",
        ),
        (
            GpuError::NoDevice("refused".to_owned()),
            "no GPU device: refused",
        ),
        (
            GpuError::Lost("destroyed".to_owned()),
            "the GPU device was lost: destroyed",
        ),
        (
            GpuError::NotRead("not mapped".to_owned()),
            "the GPU's work could not be read back: not mapped",
        ),
        (
            GpuError::Refused("too large".to_owned()),
            "the GPU refused the work: too large",
        ),
        (
            GpuError::DisplaySizeMismatch {
                width: 17,
                height: 9,
            },
            "the display image is not of the size of the image it encodes, 17x9",
        ),
        (
            GpuError::Visual(VisualError::PointUnderOpenShutter {
                numerator: 1,
                denominator: 3,
            }),
            "a box that renders its instant alone is refused under the open shutter 1/3, whose \
             blur it would drop: a closed shutter or a box that integrates over it is required",
        ),
    ] {
        assert_eq!(error.to_string(), line);
    }
}

/// A future pending at its first poll and ready at the next.
struct PendingOnce<'cell>(&'cell Cell<u32>);

impl Future for PendingOnce<'_> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        self.0.set(self.0.get().saturating_add(1));
        if self.0.get() == 1 {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    }
}

#[test]
fn polls_a_future_once_never_waiting_for_it() {
    // A future still pending is left unfinished: its caller's answer stays the error it set
    // before (`GpuSquare::open`, `scoped`), never a loop with no waker to end it.
    let polls = Cell::new(0);
    block_on(pin!(PendingOnce(&polls)));
    assert_eq!(polls.get(), 1, "polled once");
}

/// The bytes of pixels a band holds on every WebGPU device: the smallest storage binding
/// size WebGPU guarantees, 128 MiB.
const WEBGPU_BAND: u64 = 128 << 20;

#[test]
fn costs_the_same_transfers_on_every_gpu_of_the_same_limits() {
    // The benchmarks' ladder, then the largest image, at the bands every WebGPU device
    // allows: the counts the benchmarks hold on every machine.
    let cost = |width, height| {
        render_cost(
            ImageSize::new(width, height).expect("a valid size"),
            WEBGPU_BAND,
        )
    };
    // Each band's values read back, then its pass's two timestamps.
    let expected = |bands, workgroups, values| RenderCost {
        bands,
        workgroups,
        uploaded: 32 * u64::from(bands),
        read_back: values + 16 * u64::from(bands),
    };
    assert_eq!(cost(64, 36), expected(1, 8 * 5, 64 * 36 * 16));
    assert_eq!(cost(320, 180), expected(1, 40 * 23, 320 * 180 * 16));
    assert_eq!(cost(640, 360), expected(1, 80 * 45, 640 * 360 * 16));
    assert_eq!(cost(1280, 720), expected(1, 160 * 90, 1280 * 720 * 16));
    // 512 rows of 256 KiB a band: four bands of 64 workgroups' rows.
    assert_eq!(
        cost(16_384, 2048),
        expected(4, 2048 * 64 * 4, 16_384 * 2048 * 16)
    );
    // Bands of 2 rows of a 17 x 9 image: four of 2 rows, then one of 1, each one row of
    // three workgroups.
    let small = render_cost(ImageSize::new(17, 9).expect("a valid size"), 17 * 16 * 2);
    assert_eq!(small, expected(5, 3 * 5, 17 * 9 * 16));
    // A band smaller than a row still holds one.
    assert_eq!(
        render_cost(ImageSize::new(17, 9).expect("a valid size"), 1),
        expected(9, 3 * 9, 17 * 9 * 16)
    );
    // The image's own GPU: the bands its buffers allow.
    let gpu = gpu();
    let size = ImageSize::new(1280, 720).expect("a valid size");
    assert_eq!(gpu.cost(size), render_cost(size, gpu.band_bytes));
}

/// The checks run on a GPU that can time its own work: the timed paths, their coverage and
/// their mutants are reached only there. Lavapipe (CI) and Metal have the clock; a GPU
/// without it fails here, naming what it lacks, rather than as missing coverage or as
/// mutants that survive for want of a clock.
#[test]
fn runs_the_checks_on_a_gpu_with_a_clock() {
    assert!(
        gpu().period.is_some(),
        "the checks need a GPU with timestamp queries (wgpu::Features::TIMESTAMP_QUERY)"
    );
}

#[test]
fn keeps_a_clock_period_only_when_it_can_time_a_pass() {
    // What the driver reports is kept only if it can time a pass: a period of 0, negative,
    // not a number or infinite would turn every pass into 0 ns or no number at all, which
    // the time gate would read as a time. Such a GPU has no clock its programs can read.
    for (reported, kept) in [
        (1.0_f32, Some(1.0_f32)),
        (41.666_668_f32, Some(41.666_668_f32)),
        // Finding H16-1 of the fifth deep review of visual block 2 (#34): a period no pass can
        // be timed with was kept.
        (f32::from_bits(0x1F00_0000), None),
        (
            f32::from_bits(0x1F00_0001),
            Some(f32::from_bits(0x1F00_0001)),
        ),
        (
            f32::from_bits(0x5F7F_FFFF),
            Some(f32::from_bits(0x5F7F_FFFF)),
        ),
        (f32::from_bits(0x5F80_0000), None),
        (f32::MIN_POSITIVE / 2.0_f32, None),
        (f32::MAX, None),
        (0.0_f32, None),
        (-0.0_f32, None),
        (-1.0_f32, None),
        (f32::NAN, None),
        (f32::INFINITY, None),
        (f32::NEG_INFINITY, None),
    ] {
        assert_eq!(
            super::clock_period(reported).map(f32::to_bits),
            kept.map(f32::to_bits),
            "{reported}"
        );
    }
}

#[test]
fn times_its_work_by_the_gpus_clock_when_it_has_one() {
    let size = ImageSize::new(320, 180).expect("a valid size");
    let visual = square(
        ImageRate::new(60, 1).expect("a valid rate"),
        39_322,
        (1001, 1000),
    );
    let mut image = Image::try_new(size).expect("room for the image");
    let timed = gpu();
    assert_bands(&timed, size, Band::Own);
    let took = timed
        .timed_render(
            &visual.square,
            visual.at(ImageIndex(7)),
            &visual.context(),
            &mut image,
        )
        .expect("rendered");
    assert!(
        took.is_none_or(|nanoseconds| nanoseconds > 0.0_f64 && nanoseconds < 1e9_f64),
        "some work, well under a second: {took:?}"
    );
    let stamps = |start: u64, end: u64| -> [u8; 16] {
        let mut bytes = [0_u8; 16];
        for (slot, word) in bytes.as_chunks_mut::<8>().0.iter_mut().zip([start, end]) {
            *slot = word.to_le_bytes();
        }
        bytes
    };
    assert_eq!(
        super::pass_ticks(&stamps(5, 9)),
        Some(4),
        "the end after the start"
    );
    assert_eq!(
        super::pass_ticks(&stamps(0, 0)),
        None,
        "no timestamp written, as Metal left some, seen 2026-11-19 on an Apple M2 Pro: unmeasured"
    );
    // A pass is measured only when both timestamps are written, neither is Metal's error
    // value (`MTLCounterErrorValue`, all ones) and the end is after the start: a half-written
    // or failed pair would give a timestamp's own count from its clock's origin, about 1.8e19
    // ticks (the error value less a timestamp) or 0, a time the pass did not take. Each
    // marker on each side.
    for (start, end, why) in [
        (0, 9, "the start unwritten"),
        (9, 0, "the end unwritten"),
        (9, 5, "the end before the start"),
        (
            5,
            5,
            "the end at the start: a pass of 0 ticks, which no pass of microseconds takes",
        ),
        (5, u64::MAX, "the end Metal's error value"),
        (u64::MAX, 5, "the start Metal's error value"),
        (u64::MAX, u64::MAX, "both Metal's error value"),
        (0, u64::MAX, "the start unwritten, the end the error value"),
    ] {
        assert_eq!(super::pass_ticks(&stamps(start, end)), None, "{why}");
    }
    let mut reference = Image::try_new(size).expect("room for the image");
    visual.cpu(ImageIndex(7), &mut reference);
    assert_eq!(
        first_difference(&image, &reference),
        None,
        "timed, the same image"
    );
    let untimed = GpuSquare::open(wgpu::Backends::all(), |limits| limits, false)
        .expect("a GPU (a software one in CI)");
    assert_bands(&untimed, size, Band::Own);
    assert_eq!(
        untimed.timed_render(
            &visual.square,
            visual.at(ImageIndex(7)),
            &visual.context(),
            &mut image
        ),
        Ok(None),
        "no time without its clock"
    );
    assert_eq!(first_difference(&image, &reference), None, "the same image");
    assert_eq!(
        super::nanoseconds(3, 2.5).to_bits(),
        7.5_f64.to_bits(),
        "ticks times the period"
    );
    assert_eq!(
        super::exact_f64((1 << 53) - 1).to_bits(),
        0x433F_FFFF_FFFF_FFFF_u64,
        "2^53 - 1, exact below 2^53"
    );
    assert_eq!(
        super::exact_f64(u64::MAX).to_bits(),
        0x43F0_0000_0000_0000_u64,
        "the nearest beyond: 2^64"
    );
}

/// An image holding `pixels` row by row, padded with transparent black: as many rows of 64
/// pixels as they need.
fn image_of(pixels: &[[f32; 4]]) -> Image {
    let rows = u32::try_from(pixels.len().div_ceil(64)).expect("a few rows");
    let mut image =
        Image::try_new(ImageSize::new(64, rows.max(1)).expect("a valid size")).expect("room");
    for (slot, value) in image.rows_mut().flatten().zip(
        pixels
            .iter()
            .flatten()
            .copied()
            .chain(core::iter::repeat(0.0)),
    ) {
        *slot = value;
    }
    image
}

/// The first pixel whose display bytes differ between `gpu`'s encoding of `image` and the
/// CPU's, if any: its index, its values and both pixels; the bands asserted first, as by
/// [`compare`].
fn first_encoding_difference(gpu: &GpuSquare, image: &Image) -> Option<String> {
    assert_bands(gpu, image.size(), Band::Made);
    let mut ours = DisplayImage::try_new(image.size()).expect("room");
    ours.bytes_mut().fill(0xA5);
    gpu.encode(image, &mut ours).expect("encoded");
    let mut theirs = DisplayImage::try_new(image.size()).expect("room");
    theirs.encode(image).expect("the same size");
    ours.bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(theirs.bytes().as_chunks::<4>().0)
        .zip(image.values().as_chunks::<4>().0)
        .position(|((gpu_pixel, cpu_pixel), _)| gpu_pixel != cpu_pixel)
        .map(|at| {
            let values = image.values().as_chunks::<4>().0.get(at).copied();
            let gpu_pixel = ours.bytes().as_chunks::<4>().0.get(at).copied();
            let cpu_pixel = theirs.bytes().as_chunks::<4>().0.get(at).copied();
            format!("pixel {at} {values:?}: {gpu_pixel:?} on the GPU, {cpu_pixel:?} on the CPU")
        })
}

#[test]
fn encodes_for_display_as_the_cpu_at_every_threshold() {
    // Every sRGB threshold over alphas from the faintest to above 1, the colors nearest the
    // exact product and their neighbors; every alpha threshold and its neighbors.
    let alphas = [
        ALPHA8_THRESHOLDS[0],
        f32::from_bits(0x3E00_0001),
        f32::from_bits(0x3EAA_AAAB),
        0.5,
        0.75,
        1.0_f32.next_down(),
        1.0,
        1.5,
    ];
    let mut pixels = Vec::new();
    for &threshold in &SRGB8_THRESHOLDS {
        for alpha in alphas {
            let nearest = threshold * alpha;
            for color in [nearest.next_down(), nearest, nearest.next_up()] {
                pixels.push([color, color.next_down(), color.next_up(), alpha]);
            }
        }
    }
    for &threshold in &ALPHA8_THRESHOLDS {
        for alpha in [threshold.next_down(), threshold, threshold.next_up()] {
            pixels.push([0.5 * alpha, alpha, 0.25 * alpha, alpha]);
        }
    }
    assert_eq!(first_encoding_difference(&gpu(), &image_of(&pixels)), None);
}

#[test]
fn encodes_for_display_as_the_cpu_whatever_the_values() {
    // Not a number, infinities, zeros of both signs, subnormals, negatives and values above
    // 1, in every place of a pixel.
    let specials = [
        f32::NAN,
        -f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        0.0,
        -0.0,
        f32::from_bits(1),
        f32::from_bits(0x007F_FFFF),
        f32::MIN_POSITIVE,
        -0.5,
        0.5,
        1.0,
        2.0,
        f32::MAX,
    ];
    let mut pixels = Vec::new();
    for &color in &specials {
        for &alpha in &specials {
            pixels.push([color, alpha, color, alpha]);
            pixels.push([alpha, color, 0.5, alpha]);
        }
    }
    assert_eq!(first_encoding_difference(&gpu(), &image_of(&pixels)), None);
    // Random bits, half of them among the values an image holds (0 to 2), half any at all:
    // 2^16 pixels of a fixed sequence.
    let mut rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
    let random: Vec<[f32; 4]> = (0..1 << 16_u32)
        .map(|at: u32| {
            [0_u8; 4].map(|_| {
                let bits = rng.next_u32();
                f32::from_bits(if at.is_multiple_of(2) {
                    bits % 0x4000_0001
                } else {
                    bits
                })
            })
        })
        .collect();
    assert_eq!(first_encoding_difference(&gpu(), &image_of(&random)), None);
}

#[test]
fn encodes_the_square_it_renders_as_the_cpu_across_the_matrix() {
    let gpu = gpu();
    for size in image_sizes() {
        assert_bands(&gpu, size, Band::Own);
        let visual = square(
            ImageRate::new(60, 1).expect("a valid rate"),
            39_322,
            (1001, 1000),
        );
        for index in image_indices() {
            let mut image = Image::try_new(size).expect("room");
            gpu.render(
                &visual.square,
                visual.at(index),
                &visual.context(),
                &mut image,
            )
            .expect("rendered");
            assert_eq!(
                first_encoding_difference(&gpu, &image),
                None,
                "{size:?} image {index:?}"
            );
        }
    }
}

#[test]
fn encodes_in_bands_of_any_size() {
    let pixels: Vec<[f32; 4]> = (0..300_u16)
        .map(|at| {
            let value = f32::from(at) / 300.0;
            [value * 0.5, value * 0.25, value, value]
        })
        .collect();
    let image = image_of(&pixels);
    for band_pixels in [1, 5, 64, 299, 300, 10_000] {
        let mut banded = gpu();
        banded.band_bytes = band_pixels * Image::PIXEL_BYTES;
        assert_eq!(
            first_encoding_difference(&banded, &image),
            None,
            "bands of {band_pixels} pixels"
        );
    }
}

#[test]
fn encodes_in_rows_of_workgroups_at_any_dispatch_limit() {
    // A GPU's dispatch limit lays a band's workgroups out in rows: at 4, 5 and 6 workgroups a
    // dimension, the 16 groups of 1000 pixels (the last one partial) take 4, 4 and 3 rows,
    // the last row full, then partial; every GPU tested so far takes the whole band in one
    // row. The rows must fit the limit too: a limit below the square root of the groups
    // (3 here) is refused by the device, which no GPU reaches (`display_grid`).
    let size = ImageSize::new(1000, 1).expect("a valid size");
    let mut image = Image::try_new(size).expect("room");
    for (at, pixel) in
        (0..1000_u16).zip(image.rows_mut().flatten().collect::<Vec<_>>().chunks_mut(4))
    {
        let value = f32::from(at) / 1000.0;
        for (slot, given) in pixel
            .iter_mut()
            .zip([value * 0.5, value * 0.25, value, value])
        {
            **slot = given;
        }
    }
    // The device itself is opened at each limit, so that a dispatch beyond it is refused: a
    // dispatch that ignored the limit would fail here, never pass on a GPU allowing more.
    // Non-capturing closures, one a limit, since `open` takes a function pointer.
    let cases: [Limited; 3] = [
        (4, (4, 4), |limits| wgpu::Limits {
            max_compute_workgroups_per_dimension: 4,
            ..limits
        }),
        (5, (5, 4), |limits| wgpu::Limits {
            max_compute_workgroups_per_dimension: 5,
            ..limits
        }),
        (6, (6, 3), |limits| wgpu::Limits {
            max_compute_workgroups_per_dimension: 6,
            ..limits
        }),
    ];
    for (max_groups, grid, limits) in cases {
        let limited = GpuSquare::open(wgpu::Backends::all(), limits, true)
            .expect("a GPU (a software one in CI)");
        assert_eq!(
            (limited.max_groups, super::display_grid(1000, max_groups)),
            (max_groups, grid),
            "the device's limit, and the layout"
        );
        assert_eq!(
            first_encoding_difference(&limited, &image),
            None,
            "at most {max_groups} workgroups a dimension"
        );
    }
}

/// A dispatch limit, the layout of 1000 pixels' workgroups under it (columns, rows), and the
/// device's limits at it.
type Limited = (u32, (u32, u32), fn(wgpu::Limits) -> wgpu::Limits);

#[test]
fn says_when_the_device_is_lost_while_encoding() {
    let gpu = gpu();
    gpu.device.destroy();
    let image = Image::try_new(ImageSize::new(4, 2).expect("a valid size")).expect("room for it");
    assert_bands(&gpu, image.size(), Band::Own);
    let mut display = DisplayImage::try_new(image.size()).expect("room");
    let lost = gpu.encode(&image, &mut display);
    assert!(matches!(lost, Err(GpuError::Lost(_))), "{lost:?}");
}

#[test]
fn refuses_a_display_image_of_another_size() {
    let image = Image::try_new(ImageSize::new(4, 2).expect("a valid size")).expect("room");
    let mut display =
        DisplayImage::try_new(ImageSize::new(2, 4).expect("a valid size")).expect("room");
    assert_eq!(
        gpu().encode(&image, &mut display),
        Err(GpuError::DisplaySizeMismatch {
            width: 4,
            height: 2
        })
    );
    assert!(display.bytes().iter().all(|&byte| byte == 0), "untouched");
}

#[test]
fn encodes_in_bands_of_as_many_pixels_as_fit() {
    // 16 bytes of values a pixel: as many as fit, at least one, at most the image's.
    assert_eq!(display_band(1000, 16 * 300), 300, "300 fit");
    assert_eq!(display_band(1000, 16 * 300 + 15), 300, "whole pixels only");
    assert_eq!(display_band(1000, 15), 1, "one at least");
    assert_eq!(display_band(1000, 16 << 20), 1000, "the image's at most");
    assert_eq!(display_band(1, 0), 1, "one, the image's");
}

#[test]
fn encodes_at_exact_costs_the_same_on_every_gpu_of_the_same_limits() {
    // Recomputed apart (Python's integers, 2026-11-19): bands of 128 MiB of values, as
    // WebGPU allows every device, and dispatches of at most 65 535 workgroups a dimension.
    let cost = |width, height, band, groups| {
        encode_cost(
            ImageSize::new(width, height).expect("a valid size"),
            band,
            groups,
        )
    };
    let expected = |bands, workgroups, uploaded, read_back| EncodeCost {
        bands,
        workgroups,
        uploaded,
        read_back,
    };
    assert_eq!(
        cost(64, 36, WEBGPU_BAND, 65_535),
        expected(1, 36, 36_880, 9232)
    );
    assert_eq!(
        cost(320, 180, WEBGPU_BAND, 65_535),
        expected(1, 900, 921_616, 230_416)
    );
    assert_eq!(
        cost(1280, 720, WEBGPU_BAND, 65_535),
        expected(1, 14_400, 14_745_616, 3_686_416)
    );
    // Four bands of 2²³ pixels, each 131 072 workgroups in rows of 65 535: three rows, the
    // last padded.
    assert_eq!(
        cost(16_384, 2048, WEBGPU_BAND, 65_535),
        expected(4, 786_420, 536_870_976, 134_217_792)
    );
    // Bands of 50 pixels of a 17 × 9 image, one workgroup a row: 50, 50, 50, then 3.
    assert_eq!(cost(17, 9, 16 * 50, 1), expected(4, 4, 2512, 676));
    let gpu = gpu();
    let size = ImageSize::new(1280, 720).expect("a valid size");
    assert_eq!(
        gpu.encode_cost(size),
        encode_cost(size, gpu.band_bytes, gpu.max_groups)
    );
}

#[test]
fn times_its_encoding_by_the_gpus_clock_when_it_has_one() {
    let size = ImageSize::new(320, 180).expect("a valid size");
    let visual = square(
        ImageRate::new(60, 1).expect("a valid rate"),
        39_322,
        (1001, 1000),
    );
    let mut image = Image::try_new(size).expect("room for the image");
    visual.cpu(ImageIndex(7), &mut image);
    let gpu = gpu();
    assert_bands(&gpu, size, Band::Own);
    let mut display = DisplayImage::try_new(size).expect("room for it");
    let took = gpu.timed_encode(&image, &mut display).expect("encoded");
    assert!(
        took.is_none_or(|nanoseconds| nanoseconds > 0.0_f64 && nanoseconds < 1e9_f64),
        "some work, well under a second: {took:?}"
    );
    let mut reference = DisplayImage::try_new(size).expect("room for it");
    reference.encode(&image).expect("the same size");
    assert_eq!(display, reference, "timed, the same bytes");
    let untimed = GpuSquare::open(wgpu::Backends::all(), |limits| limits, false)
        .expect("a GPU (a software one in CI)");
    assert_bands(&untimed, size, Band::Own);
    assert_eq!(
        untimed.timed_encode(&image, &mut display),
        Ok(None),
        "no time without its clock"
    );
    assert_eq!(display, reference, "the same bytes");
}

/// The display corpus every target encodes (`conformance/visual/display.json`, written by
/// `visual-cli bless`): each pixel's values' bits, then its bytes as the native encoding
/// gives them.
const DISPLAY_CORPUS: &str = include_str!("../../../conformance/visual/display.json");

/// The pixels of the display corpus file `text` and their bytes, read only exactly as
/// `visual-cli bless` writes it: each line parsed, then the whole file written again from
/// what was read and required the same, byte for byte (head, tail, commas, line endings
/// and the final newline included), the layout `spec/visual-design.md` (section 9, "Proven
/// across targets") writes out, as the TypeScript reader requires
/// (`@poyetik/visual-wasm/testing/display-corpus`): the specification owns the layout, which
/// `visual-cli`'s writer and each reader follow, none taking it from another.
fn display_corpus(text: &str) -> Result<(Vec<[f32; 4]>, Vec<u8>), String> {
    let mut words = Vec::new();
    for line in text.lines().filter(|line| line.starts_with("    [")) {
        let pixel: Vec<u32> = line
            .split('"')
            .skip(1)
            .step_by(2)
            .map(|word| u32::from_str_radix(word, 16).map_err(|_| format!("not a pixel: {line}")))
            .collect::<Result<_, _>>()?;
        let pixel: [u32; 5] = pixel
            .try_into()
            .map_err(|_| format!("not a pixel: {line}"))?;
        words.push(pixel);
    }
    let last = words.len().saturating_sub(1);
    let mut written = String::new();
    for (at, [red, green, blue, alpha, encoded]) in words.iter().enumerate() {
        let comma = if at == last { "" } else { "," };
        // Writing to a string cannot fail.
        let _: core::fmt::Result = writeln!(
            written,
            "    [\"{red:08x}\", \"{green:08x}\", \"{blue:08x}\", \"{alpha:08x}\", \"{encoded:08x}\"]{comma}"
        );
    }
    if format!("{{\n  \"pixels\": [\n{written}  ]\n}}\n") != text {
        return Err("not as visual-cli bless writes it".to_owned());
    }
    Ok(words
        .iter()
        .map(|&[red, green, blue, alpha, encoded]| {
            (
                [red, green, blue, alpha].map(f32::from_bits),
                encoded.to_be_bytes(),
            )
        })
        .fold(
            (Vec::new(), Vec::new()),
            |(mut pixels, mut bytes), (pixel, encoded)| {
                pixels.push(pixel);
                bytes.extend(encoded);
                (pixels, bytes)
            },
        ))
}

#[test]
fn reads_the_display_corpus_only_as_visual_cli_writes_it() {
    let line = "    [\"3f800000\", \"3f000000\", \"00000000\", \"3f800000\", \"ffbc00ff\"]";
    let file = |pixels: &str| format!("{{\n  \"pixels\": [\n{pixels}  ]\n}}\n");
    assert_eq!(
        display_corpus(&file(&format!("{line},\n{line}\n"))),
        Ok((
            vec![[1.0, 0.5, 0.0, 1.0]; 2],
            vec![0xff, 0xbc, 0, 0xff, 0xff, 0xbc, 0, 0xff]
        )),
        "two pixels"
    );
    assert_eq!(display_corpus(&file("")), Ok((vec![], vec![])), "none");
    let not_as_written = Err("not as visual-cli bless writes it".to_owned());
    for (text, why) in [
        (
            file(&format!("{line}\n")).replace('\n', "\r\n"),
            "carriage returns",
        ),
        (
            file(&format!("{line}\n")).trim_end().to_owned(),
            "no final newline",
        ),
        (file(&format!("{line},\n")), "a comma after the last pixel"),
        (
            file(&format!("{line}\n{line}\n")),
            "no comma between pixels",
        ),
        (file(&format!("{line}\n")).replace('{', "["), "another head"),
        (
            file(&format!("{}\n", line.replace("3f000000", "3F000000"))),
            "uppercase",
        ),
        (
            file(&format!("{line}\n")).replace("  ]\n}", "  ]\n}\n"),
            "a line past the end",
        ),
    ] {
        assert_eq!(display_corpus(&text), not_as_written, "{why}");
    }
    let sixth = line.replace("\"]", "\", \"00000000\"]");
    assert_eq!(
        display_corpus(&file(&format!("{sixth}\n"))),
        Err(format!("not a pixel: {sixth}")),
        "a sixth field"
    );
    let word = line.replace("3f000000", "3f00000g");
    assert_eq!(
        display_corpus(&file(&format!("{word}\n"))),
        Err(format!("not a pixel: {word}")),
        "not hexadecimal"
    );
}

#[test]
fn encodes_the_display_corpus_to_its_native_bytes() {
    let (pixels, mut bytes) = display_corpus(DISPLAY_CORPUS).expect("as visual-cli writes it");
    assert_eq!(pixels.len(), 3504, "the corpus's pixels");
    let image = image_of(&pixels);
    // The image's rows of 64 end in transparent black past the corpus.
    bytes.resize(image.values().len(), 0);
    // Whole, then in bands of 1000 pixels: the last band's partial workgroup then sits over
    // the bytes the band before left in the GPU's buffer, so that a pixel the shader skips
    // shows stale bytes, never the zeros of a fresh buffer; and the display's own bytes are
    // a sentinel, so that a pixel never read back shows too.
    let mut banded = gpu();
    banded.band_bytes = 1000 * Image::PIXEL_BYTES;
    assert_bands(&banded, image.size(), Band::Set(1000 * Image::PIXEL_BYTES));
    let whole = gpu();
    assert_bands(&whole, image.size(), Band::Own);
    for (encoder, name) in [(whole, "whole"), (banded, "in bands of 1000 pixels")] {
        let mut display = DisplayImage::try_new(image.size()).expect("room");
        display.bytes_mut().fill(0xA5);
        encoder.encode(&image, &mut display).expect("encoded");
        let first = display
            .bytes()
            .iter()
            .zip(&bytes)
            .position(|(gpu_byte, native)| gpu_byte != native);
        assert_eq!(
            (first.map(|at| at / 4), display.bytes().len()),
            (None, bytes.len()),
            "{name}: the first pixel encoded otherwise"
        );
    }
}

/// A shader's entry point's workgroup size and its one uniform's size in bytes, as naga reads
/// them from its source: what the host's constants must match.
fn reflected(source: &str) -> ([u32; 3], u32) {
    let module = wgpu::naga::front::wgsl::parse_str(source).expect("a valid shader");
    let workgroup = module
        .entry_points
        .iter()
        .find(|entry| entry.name == "main")
        .expect("its entry point")
        .workgroup_size;
    let mut layouter = wgpu::naga::proc::Layouter::default();
    layouter.update(module.to_ctx()).expect("laid out");
    let uniforms: Vec<u32> = module
        .global_variables
        .iter()
        .filter(|(_, variable)| variable.space == wgpu::naga::AddressSpace::Uniform)
        .map(|(_, variable)| layouter[variable.ty].size)
        .collect();
    let [uniform] = uniforms[..] else {
        panic!("one uniform, not {}", uniforms.len());
    };
    (workgroup, uniform)
}

#[test]
fn holds_the_shaders_workgroup_and_uniform_sizes_to_its_constants() {
    // The host dispatches and packs by its own constants: a shader whose workgroup or uniform
    // changed without them would be dispatched wrong (too many or too few invocations) or
    // given a uniform too small. Each uniform is padded to 16 bytes, as the host writes it.
    let (square_workgroup, placement) = reflected(visual_boxes::SQUARE_WGSL);
    assert_eq!(
        (
            square_workgroup,
            u32::try_from(PLACEMENT_BYTES).expect("small")
        ),
        (
            [SQUARE_WORKGROUP, SQUARE_WORKGROUP, 1],
            placement.next_multiple_of(16)
        ),
        "the square's shader"
    );
    let (display_workgroup, params) = reflected(visual_core::DISPLAY_WGSL);
    assert_eq!(
        (
            display_workgroup,
            u32::try_from(PARAMS_BYTES).expect("small")
        ),
        ([DISPLAY_WORKGROUP, 1, 1], params.next_multiple_of(16)),
        "the display shader"
    );
}

#[test]
fn says_when_the_gpu_refuses_a_pass_on_an_intact_device() {
    // Bands larger than the device's buffers (its limits lowered to 1 MiB): a refusal of the
    // work, on a device that is not lost, whatever the step that then fails (the render's
    // readback cannot be mapped, the encoding's values cannot be bound).
    let mut over = GpuSquare::open(
        wgpu::Backends::all(),
        |limits| wgpu::Limits {
            max_buffer_size: 1 << 20,
            max_storage_buffer_binding_size: 1 << 20,
            ..limits
        },
        true,
    )
    .expect("a GPU");
    over.band_bytes = 1_u64 << 21_u32;
    let size = ImageSize::new(1024, 256).expect("a valid size");
    assert_bands(&over, size, Band::Set(1_u64 << 21_u32));
    let image = Image::try_new(size).expect("room");
    let mut display = DisplayImage::try_new(size).expect("room");
    // wgpu-core's own words, the same on every back end: the values' buffer refused by its
    // validation, against the limit this device was opened with.
    let refused = Err(GpuError::Refused(
        "Validation Error\n\nCaused by:\n  In Device::create_buffer, label = 'values'\n    Buffer \
         size 2097152 is greater than the maximum buffer size (1048576)\n"
            .to_owned(),
    ));
    assert_eq!(over.encode(&image, &mut display), refused, "encode");
    let square = square(
        ImageRate::new(60, 1).expect("a valid rate"),
        39_322,
        (1001, 1000),
    );
    let mut rendered = Image::try_new(size).expect("room");
    assert_eq!(
        over.render(
            &square.square,
            square.at(ImageIndex(0)),
            &square.context(),
            &mut rendered
        ),
        refused,
        "render"
    );
}

#[test]
fn holds_the_timestamps_as_many_bytes_as_a_length_of_memory() {
    assert_eq!(
        u64::try_from(super::STAMP_LEN).ok(),
        Some(super::STAMP_BYTES),
        "one count of bytes, two types"
    );
}

#[test]
fn holds_wgpu_s_copy_alignment_as_a_length_of_memory() {
    assert_eq!(
        u64::try_from(super::COPY_ALIGNMENT_LEN).ok(),
        Some(wgpu::COPY_BUFFER_ALIGNMENT),
        "one alignment, two types"
    );
}

/// A device and its queue opened by the test itself, as a caller sharing its device with the
/// square opens it: on the first GPU of any API, with `limits` applied to the adapter's own
/// and the adapter's clock if `with_clock` and it has one.
fn given_device(
    limits: fn(wgpu::Limits) -> wgpu::Limits,
    with_clock: bool,
) -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(super::described(wgpu::Backends::all()));
    let mut opened = None;
    block_on(pin!(async {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("a GPU (a software one in CI)");
        let required_features = if with_clock {
            adapter
                .features()
                .intersection(wgpu::Features::TIMESTAMP_QUERY)
        } else {
            wgpu::Features::empty()
        };
        opened = Some(
            adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("given"),
                    required_features,
                    required_limits: limits(adapter.limits()),
                    ..wgpu::DeviceDescriptor::default()
                })
                .await
                .expect("a device"),
        );
    }));
    opened.expect("wgpu's native futures answer at once")
}

#[test]
fn draws_on_a_given_device_as_on_its_own() {
    // The device given opened as the square opens its own: the same GPU, bands and clock,
    // and the CPU reference's bits, rendered and encoded.
    let own = gpu();
    let (device, queue) = given_device(|limits| limits, true);
    let (given, _loss) = GpuSquare::from_device(&device, &queue).expect("the square on the device");
    let size = ImageSize::new(17, 9).expect("a valid size");
    assert_bands(&given, size, Band::Own);
    assert_eq!(
        (
            given.adapter(),
            given.driver(),
            given.cost(size),
            given.encode_cost(size),
            given.period.map(f32::to_bits),
        ),
        (
            own.adapter(),
            own.driver(),
            own.cost(size),
            own.encode_cost(size),
            own.period.map(f32::to_bits),
        )
    );
    let visual = square(
        ImageRate::new(60, 1).expect("a valid rate"),
        39_322,
        (1001, 1000),
    );
    assert_eq!(compare(&given, &visual, ImageIndex(7), size), Ok(()));
    let mut image = Image::try_new(size).expect("room for the image");
    visual.cpu(ImageIndex(7), &mut image);
    let mut ours = DisplayImage::try_new(size).expect("room for the display image");
    let mut theirs = DisplayImage::try_new(size).expect("room for the display image");
    assert_eq!(given.encode(&image, &mut ours), Ok(()));
    assert_eq!(theirs.encode(&image), Ok(()));
    assert_eq!(ours, theirs);
}

#[test]
fn takes_the_given_devices_limits_and_features() {
    // Bindings of eight rows of 17 pixels and no clock, as the caller opened the device: the
    // image takes two bands, the square has no clock, and it still gives the CPU's bits.
    let (device, queue) = given_device(
        |limits| wgpu::Limits {
            max_storage_buffer_binding_size: 17 * 16 * 8,
            ..limits
        },
        false,
    );
    let (given, _loss) = GpuSquare::from_device(&device, &queue).expect("the square on the device");
    let size = ImageSize::new(17, 9).expect("a valid size");
    assert_eq!(
        (given.cost(size).bands, given.period),
        (2, None),
        "eight rows then one, and no clock"
    );
    let visual = square(
        ImageRate::new(60, 1).expect("a valid rate"),
        39_322,
        (1001, 1000),
    );
    assert_eq!(compare(&given, &visual, ImageIndex(7), size), Ok(()));
}

#[test]
fn refuses_what_a_given_device_refuses_never_panicking() {
    // A buffer limit below the thresholds' table (2,040 bytes), as when the square opens it.
    let (device, queue) = given_device(
        |limits| wgpu::Limits {
            max_buffer_size: 4,
            ..limits
        },
        true,
    );
    let refused = GpuSquare::from_device(&device, &queue).map(|(square, _)| square);
    assert!(
        matches!(&refused, Err(GpuError::Refused(why)) if !why.is_empty()),
        "{refused:?}"
    );
}

#[test]
fn leaves_a_given_devices_loss_to_its_caller() {
    // The caller's device-lost callback, installed before the square, still runs: the square
    // installed none of its own. Its loss unsaid, the square takes its failure on the
    // destroyed device as a refusal or a read that failed, never as success; said through its
    // handle, its failure is a loss. (Not the same words: a destroyed device's next work
    // fails at another step than the work before it did.)
    let (device, queue) = given_device(|limits| limits, true);
    let callers = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&callers);
    device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::SeqCst));
    let (given, loss) = GpuSquare::from_device(&device, &queue).expect("the square on the device");
    device.destroy();
    // wgpu runs the callback when the destroyed device is next polled with its queue empty
    // (wgpu-core 30.0.2 src/device/resource.rs:979), not within `destroy`.
    assert!(
        !callers.load(Ordering::SeqCst),
        "not yet: the device was not polled"
    );
    assert_eq!(
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string()),
        Ok(wgpu::PollStatus::QueueEmpty)
    );
    assert!(callers.load(Ordering::SeqCst), "the caller's callback ran");
    let mut image =
        Image::try_new(ImageSize::new(4, 2).expect("a valid size")).expect("room for it");
    let visual = square(ImageRate::new(1, 1).expect("a valid rate"), 1, (1, 1));
    assert_bands(&given, image.size(), Band::Own);
    let unsaid = given.render(
        &visual.square,
        visual.at(ImageIndex(0)),
        &visual.context(),
        &mut image,
    );
    assert!(
        matches!(unsaid, Err(GpuError::Refused(_) | GpuError::NotRead(_))),
        "{unsaid:?}"
    );
    loss.signal();
    let said = given.render(
        &visual.square,
        visual.at(ImageIndex(0)),
        &visual.context(),
        &mut image,
    );
    assert!(matches!(said, Err(GpuError::Lost(_))), "{said:?}");
}

#[test]
fn hears_a_given_devices_loss_through_the_callers_callback() {
    // The use the handle is for: the caller's own callback keeps it and signals it, and the
    // square's failure on the destroyed device is then a loss at once.
    let (device, queue) = given_device(|limits| limits, true);
    let (given, loss) = GpuSquare::from_device(&device, &queue).expect("the square on the device");
    device.set_device_lost_callback(move |_, _| loss.signal());
    device.destroy();
    let mut image =
        Image::try_new(ImageSize::new(4, 2).expect("a valid size")).expect("room for it");
    let visual = square(ImageRate::new(1, 1).expect("a valid rate"), 1, (1, 1));
    assert_bands(&given, image.size(), Band::Own);
    let outcome = given.render(
        &visual.square,
        visual.at(ImageIndex(0)),
        &visual.context(),
        &mut image,
    );
    assert!(matches!(outcome, Err(GpuError::Lost(_))), "{outcome:?}");
}

#[test]
fn counts_its_footprint_in_exact_bytes() {
    // 17 by 9 pixels of 16 bytes, 2,448 bytes of values, 612 encoded. In one band: a render
    // makes the placement (32), the band's values and their read-back with two timestamps
    // (2,448 twice, 16 twice); an encoding, its parameters (16), the values, the encoded bytes
    // and their read-back with two timestamps (612 twice, 16 twice). The thresholds held: 510
    // of 4 bytes.
    let size = ImageSize::new(17, 9).expect("a valid size");
    assert_eq!(
        footprint(size, u64::MAX),
        Footprint {
            resident: 2040,
            render: 32 + 2448 + 2448 + 32,
            encode: 16 + 2448 + 612 + 612 + 32,
        },
        "one band"
    );
    // Bands of at most 2,176 bytes: eight rows of the render (2,176 bytes), 136 pixels of the
    // encoding (2,176 bytes of values, 544 encoded).
    assert_eq!(
        footprint(size, 17 * 16 * 8),
        Footprint {
            resident: 2040,
            render: 32 + 2176 + 2176 + 32,
            encode: 16 + 2176 + 544 + 544 + 32,
        },
        "bands of eight rows"
    );
}

#[test]
fn reports_the_bytes_of_every_buffer_it_makes() {
    // Each part of the footprint is the sum of wgpu's own record of the buffers the renderer
    // makes (`Buffer::size`), at every size of the matrix, on a GPU whose bands hold the
    // whole image and on one whose bindings cut it into bands of eight rows of 17 pixels.
    let limited = GpuSquare::open(
        wgpu::Backends::all(),
        |limits| wgpu::Limits {
            max_storage_buffer_binding_size: 17 * 16 * 8,
            ..limits
        },
        true,
    )
    .expect("a GPU (a software one in CI)");
    for gpu in [gpu(), limited] {
        // A size whose one row is more than a binding holds cannot be rendered on that GPU at
        // all (the render refuses it); every other size is measured.
        for size in image_sizes()
            .into_iter()
            .filter(|&size| render_band_bytes(size, gpu.band_bytes) <= gpu.band_bytes)
        {
            let held = gpu.footprint(size);
            assert_eq!(
                held,
                footprint(size, gpu.band_bytes),
                "{size:?}: this GPU's bands"
            );
            assert_eq!(held.resident, gpu.thresholds.size(), "{size:?}: resident");
            let band = render_band_bytes(size, gpu.band_bytes);
            let rendered = gpu.band_buffers(band);
            let read = gpu.readback_buffers(band);
            assert_eq!(
                held.render,
                [
                    &rendered.uniform,
                    &rendered.storage,
                    &read.buffer,
                    &read.stamps
                ]
                .iter()
                .map(|buffer| buffer.size())
                .sum::<u64>(),
                "{size:?}: a render's buffers"
            );
            let (values, encoded) = encode_band_bytes(size, gpu.band_bytes);
            let encoding = gpu.encode_buffers(values, encoded);
            let read_encoded = gpu.readback_buffers(encoded);
            assert_eq!(
                held.encode,
                [
                    &encoding.params,
                    &encoding.values,
                    &encoding.pixels,
                    &read_encoded.buffer,
                    &read_encoded.stamps
                ]
                .iter()
                .map(|buffer| buffer.size())
                .sum::<u64>(),
                "{size:?}: an encoding's buffers"
            );
        }
    }
}
