//! Tests of running kernels: values in, one dispatch, written buffers out, bit for bit; and
//! each failure as its typed error, on the shared device and on devices of their own.

use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;

use super::{Data, Gpu, Kernel, Limits, Outputs, RunError, Workgroups, Written, answered};
use crate::compare::{Mismatch, Tolerance, Value, Values};
use crate::layout::{Access, Scalar};
use crate::queue::Unfinished;
use crate::validation::validate;

/// A buffer a kernel wrote, of which nothing is said: a kernel that declares no tier.
fn unproven(group: u32, binding: u32, scalar: Option<Scalar>, bytes: Vec<u8>) -> Written {
    Written {
        group,
        binding,
        scalar,
        bytes,
        proof: None,
    }
}

/// Adds one to each value, scaled by a uniform, one invocation per value.
const ADD: &str = "struct Params { scale: f32, count: u32 }
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> input: array<f32>;
@group(0) @binding(2) var<storage, read_write> output: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < params.count {
        output[id.x] = input[id.x] * params.scale + 1.0;
    }
}
";

/// `mismatch`, as a check of the binding `binding` of `group` reports it.
fn at(group: u32, binding: u32, mismatch: Mismatch) -> Mismatch {
    Mismatch::In {
        place: crate::Place::Binding { group, binding },
        mismatch: Box::new(mismatch),
    }
}

/// The APIs the shared device opens on, read from `WGPU_BACKEND` as [`Gpu::shared`] reads it,
/// so that a test's own device is on the same adapter as the shared one (findings A2-2 and
/// D12-n3 of the second deep review of WGSL block 1).
pub(super) fn own_backends() -> wgpu::Backends {
    super::backends(std::env::var("WGPU_BACKEND").ok().as_deref()).expect("APIs wgpu knows")
}

/// A device of the test's own, on the shared device's APIs, under `limits`.
pub(super) fn own_gpu(limits: Limits) -> Gpu {
    Gpu::open(own_backends(), limits).expect("a GPU of its own")
}

/// The shared device, which the machine running the tests must have.
pub(super) fn gpu() -> &'static Gpu {
    crate::tests::live_panics();
    Gpu::shared().expect("a GPU: the tests of the harness need one")
}

/// The kernel `main` of `source` on the shared device.
pub(super) fn kernel(source: &str) -> Kernel<'static> {
    Kernel::new(gpu(), source, "main").expect("a kernel")
}

/// The bytes of a uniform `Params { scale, count }`.
fn params(scale: f32, count: u32) -> Vec<u8> {
    [scale.to_bits(), count]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect()
}

/// The refusal of running `kernel` on `given` over one workgroup.
fn refused(kernel: &Kernel<'_>, given: &[super::Given<'_>]) -> RunError {
    kernel
        .run(given, Workgroups(1, 1, 1))
        .expect_err("a refused run")
}

#[test]
fn runs_a_kernel_and_reads_back_what_it_wrote() {
    let kernel = kernel(ADD);
    assert_eq!(
        kernel
            .bindings()
            .iter()
            .map(|binding| (binding.group(), binding.binding()))
            .collect::<Vec<_>>(),
        [(0, 0), (0, 1), (0, 2)],
        "the buffers its shader binds"
    );
    let input: Vec<f32> = (0..100_u16).map(|value| f32::from(value) * 0.5).collect();
    let uniform = params(3.0, 100);
    let outputs = kernel
        .run(
            &[
                (0, 0, Data::Bytes(&uniform)),
                (0, 1, Data::F32(&input)),
                (0, 2, Data::Zeroed(400)),
            ],
            Workgroups(2, 1, 1),
        )
        .expect("a run");
    let expected: Vec<f32> = (0..100_u16)
        .map(|value| f32::from(value) * 1.5 + 1.0)
        .collect();
    assert_eq!(
        outputs.f32s(0, 2).map(|values| values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()),
        Ok(expected.iter().map(|value| value.to_bits()).collect()),
        "each value scaled, plus one, exactly (every value and product is exact in f32)"
    );
    assert_eq!(
        outputs.bytes(0, 1),
        Err(RunError::NotWritten {
            group: 0,
            binding: 1
        }),
        "a buffer only read is not read back"
    );
    assert_eq!(
        outputs.bytes(0, 0),
        Err(RunError::NotWritten {
            group: 0,
            binding: 0
        }),
        "nor a uniform"
    );
}

#[test]
fn values_the_kernel_does_not_reach_keep_their_bits() {
    let kernel = kernel(ADD);
    let uniform = params(2.0, 2);
    let start = [7.0_f32, 8.0, 9.0, 10.0];
    let outputs = kernel
        .run(
            &[
                (0, 0, Data::Bytes(&uniform)),
                (0, 1, Data::F32(&[1.0, 2.0, 3.0, 4.0])),
                (0, 2, Data::F32(&start)),
            ],
            Workgroups(1, 1, 1),
        )
        .expect("a run");
    assert_eq!(
        outputs
            .f32s(0, 2)
            .map(|values| values.into_iter().map(f32::to_bits).collect::<Vec<_>>()),
        Ok([3.0_f32, 5.0, 9.0, 10.0].map(f32::to_bits).to_vec()),
        "the first two computed, the last two as given"
    );
}

#[test]
fn runs_integers_of_both_signs_across_groups() {
    let kernel = kernel(
        "@group(0) @binding(0) var<storage, read> signed: array<i32>;
@group(2) @binding(1) var<storage, read_write> unsigned: array<u32>;
@group(2) @binding(0) var<storage, read_write> negated: array<i32>;

@compute @workgroup_size(4)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    unsigned[id.x] = bitcast<u32>(signed[id.x]);
    negated[id.x] = -signed[id.x];
}
",
    );
    let signed = [0_i32, -1_i32, i32::MAX, i32::MIN + 1_i32];
    let outputs = kernel
        .run(
            &[
                (2, 1, Data::Zeroed(16)),
                (0, 0, Data::I32(&signed)),
                (2, 0, Data::I32(&[5_i32; 4])),
            ],
            Workgroups(1, 1, 1),
        )
        .expect("a run, an empty group 1 between the two");
    assert_eq!(
        outputs.u32s(2, 1),
        Ok(vec![0, u32::MAX, 0x7fff_ffff, 0x8000_0001]),
        "the bits of each value"
    );
    assert_eq!(
        outputs.i32s(2, 0),
        Ok(vec![0_i32, 1_i32, -i32::MAX, i32::MAX]),
        "each value negated"
    );
}

#[test]
fn dispatches_along_every_dimension() {
    let kernel = kernel(
        "@group(0) @binding(0) var<storage, read_write> seen: array<atomic<u32>>;

@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    atomicAdd(&seen[id.x + 3u * (id.y + 2u * id.z)], 1u);
}
",
    );
    let outputs = kernel
        .run(&[(0, 0, Data::Zeroed(4 * 24))], Workgroups(3, 2, 4))
        .expect("a run");
    assert_eq!(
        outputs.u32s(0, 0),
        Ok(vec![1; 24]),
        "each of the 3 x 2 x 4 invocations once"
    );
}

#[test]
fn a_kernel_binding_nothing_runs() {
    let kernel = kernel("@compute @workgroup_size(1)\nfn main() {}\n");
    assert_eq!(kernel.bindings(), [], "no binding");
    assert_eq!(
        kernel.run(&[], Workgroups(1, 1, 1)),
        Ok(Outputs {
            adapter: gpu().adapter().to_owned(),
            buffers: Vec::new()
        }),
        "nothing written"
    );
}

#[test]
fn dispatches_no_workgroup_and_up_to_the_limit() {
    let limit = gpu().limits().max_compute_workgroups_per_dimension;
    assert_eq!(limit, 65_535, "WebGPU's default limit");
    let counting = Kernel::new(
        gpu(),
        "@group(0) @binding(0) var<storage, read_write> count: atomic<u32>;
@compute @workgroup_size(1)
fn main() { atomicAdd(&count, 1u); }
",
        "main",
    )
    .expect("a kernel");
    // Counted, so that a dispatch of none that ran one workgroup would show (finding A5-4 of
    // the second deep review of WGSL block 1).
    for workgroups in [
        Workgroups(0, 0, 0),
        Workgroups(0, 1, 1),
        Workgroups(1, 0, 1),
        Workgroups(1, 1, 0),
    ] {
        assert_eq!(
            counting
                .run(&[(0, 0, Data::Zeroed(4))], workgroups)
                .map(|outputs| outputs.u32s(0, 0)),
            Ok(Ok(vec![0])),
            "{workgroups:?}: no workgroup runs"
        );
    }
    for workgroups in [
        Workgroups(limit, 1, 1),
        Workgroups(1, limit, 1),
        Workgroups(1, 1, limit),
    ] {
        assert_eq!(
            counting
                .run(&[(0, 0, Data::Zeroed(4))], workgroups)
                .map(|outputs| outputs.u32s(0, 0)),
            Ok(Ok(vec![65_535])),
            "{workgroups:?}: each workgroup runs"
        );
    }
}

#[test]
fn binds_at_most_the_lesser_limit_of_a_binding_and_of_a_buffer() {
    let limits = |uniform, storage, buffer| wgpu::Limits {
        max_uniform_buffer_binding_size: uniform,
        max_storage_buffer_binding_size: storage,
        max_buffer_size: buffer,
        ..wgpu::Limits::default()
    };
    for (access, given, most) in [
        (Access::Uniform, limits(10, 20, 30), 10),
        (Access::Uniform, limits(10, 20, 5), 5),
        (Access::Read, limits(10, 20, 30), 20),
        (Access::Read, limits(10, 20, 15), 15),
        (Access::ReadWrite, limits(10, 20, 30), 20),
        (Access::ReadWrite, limits(10, 20, 15), 15),
    ] {
        assert_eq!(super::binding_limit(access, &given), most, "{access:?}");
    }
}

#[test]
fn refuses_more_workgroups_than_the_device_dispatches() {
    let kernel = kernel(ADD);
    let limit = gpu().limits().max_compute_workgroups_per_dimension;
    let over = limit.checked_add(1).expect("a limit below u32::MAX");
    for asked in [
        Workgroups(over, 1, 1),
        Workgroups(1, over, 1),
        Workgroups(1, 1, over),
    ] {
        assert_eq!(
            kernel.run(&[], asked),
            Err(RunError::TooManyWorkgroups {
                adapter: gpu().adapter().to_owned(),
                asked,
                limit
            }),
            "{asked:?}, checked before the buffers"
        );
    }
}

#[test]
fn refuses_a_buffer_the_shader_does_not_bind() {
    let kernel = kernel(ADD);
    for (group, binding) in [(0, 3), (1, 0)] {
        assert_eq!(
            refused(&kernel, &[(group, binding, Data::Zeroed(4))]),
            RunError::BadLayout {
                group,
                binding,
                why: "the shader binds no buffer there".to_owned()
            },
            "group {group} binding {binding}"
        );
    }
}

#[test]
fn refuses_a_binding_given_no_buffer_or_two() {
    let kernel = kernel(ADD);
    let uniform = params(1.0, 1);
    assert_eq!(
        refused(
            &kernel,
            &[(0, 0, Data::Bytes(&uniform)), (0, 2, Data::Zeroed(4))]
        ),
        RunError::BadLayout {
            group: 0,
            binding: 1,
            why: "no buffer given for it".to_owned()
        },
        "the input left out"
    );
    assert_eq!(
        refused(
            &kernel,
            &[
                (0, 0, Data::Bytes(&uniform)),
                (0, 1, Data::F32(&[1.0])),
                (0, 1, Data::F32(&[2.0])),
                (0, 2, Data::Zeroed(4))
            ]
        ),
        RunError::BadLayout {
            group: 0,
            binding: 1,
            why: "given more than once".to_owned()
        },
        "the input given twice"
    );
}

#[test]
fn refuses_a_buffer_that_does_not_fit_its_binding() {
    let kernel = kernel(ADD);
    let uniform = params(1.0, 1);
    let cases = [
        (
            [
                Data::Bytes(&uniform[..4]),
                Data::F32(&[1.0]),
                Data::Zeroed(4),
            ],
            (0, "4 bytes given, 8 expected"),
        ),
        (
            [Data::Bytes(&uniform), Data::U32(&[1]), Data::Zeroed(4)],
            (1, "u32 values given, the shader declares f32"),
        ),
        (
            [Data::Bytes(&uniform), Data::F32(&[]), Data::Zeroed(4)],
            (1, "0 bytes given, 0 then a positive multiple of 4 expected"),
        ),
        (
            [Data::Bytes(&uniform), Data::F32(&[1.0]), Data::Zeroed(6)],
            (2, "6 bytes given, 0 then a positive multiple of 4 expected"),
        ),
        (
            [Data::U32(&[1, 1]), Data::F32(&[1.0]), Data::Zeroed(4)],
            (
                0,
                "u32 values given, the shader declares values of several kinds: give bytes",
            ),
        ),
    ];
    for ([first, second, third], (binding, why)) in cases {
        assert_eq!(
            refused(&kernel, &[(0, 0, first), (0, 1, second), (0, 2, third)]),
            RunError::BadLayout {
                group: 0,
                binding,
                why: why.to_owned()
            },
            "{why}"
        );
    }
}

#[test]
fn refuses_a_buffer_below_its_structure_s_span_before_the_gpu() {
    // wgpu refuses a buffer below a binding's minimum binding size as a device error; the
    // harness names the binding first, and wgpu takes the span itself (finding A1-5 of the
    // second deep review of WGSL block 1).
    let kernel = kernel(
        "struct Data { head: vec4<f32>, rest: array<f32> }
@group(0) @binding(0) var<storage, read_write> data: Data;
@compute @workgroup_size(1)
fn main() { data.rest[0] = data.head.x + 1.0; }
",
    );
    assert_eq!(
        refused(&kernel, &[(0, 0, Data::Zeroed(20))]),
        RunError::BadLayout {
            group: 0,
            binding: 0,
            why: "20 bytes given, at least 32 expected (its size with one element)".to_owned()
        },
        "the header and one element, below the span"
    );
    assert_eq!(
        kernel
            .run(&[(0, 0, Data::Zeroed(32))], Workgroups(1, 1, 1))
            .and_then(|outputs| outputs.bytes(0, 0).map(<[u8]>::to_vec)),
        Ok([[0_u8; 16].as_slice(), &1.0_f32.to_le_bytes(), &[0_u8; 12]].concat()),
        "the span, which wgpu binds: one element written"
    );
}

#[test]
fn says_a_refused_thread_apart_from_an_invalid_shader() {
    // A valid shader, its thread refused: the system's fault, never the shader's.
    let refuse: crate::depth::Spawn = |_, _, _| Err(std::io::Error::other("no\u{1b}room"));
    let source = "@compute @workgroup_size(1)\nfn main() {}\n";
    assert_eq!(validate(source), Ok(()), "a valid shader");
    let refused = Kernel::new_spawned(gpu(), source, "main", refuse).map(|_| ());
    assert_eq!(
        refused,
        Err(RunError::NoThread {
            stack: 2_usize << 20_u32,
            why: "no\u{1b}room".to_owned(),
        }),
        "the refusal and the stack asked: the floor's 2 MiB, for a shallow shader"
    );
    assert_eq!(
        refused.map_err(|error| error.to_string()),
        Err(
            "no thread: the system refused a thread of 2097152 bytes of stack for naga: \
             no\\u{1b}room"
                .to_owned()
        ),
        "said as the system's, on one safe line"
    );
}

#[test]
fn refuses_an_invalid_shader_with_the_validation_s_refusal() {
    let source = "@compute @workgroup_size(1)\nfn main() { let x: u32 = 1.5; }\n";
    let invalid = validate(source).expect_err("an invalid shader");
    assert_eq!(
        Kernel::new(gpu(), source, "main").map(|_| ()),
        Err(RunError::InvalidShader(invalid)),
        "the validation's refusal, whole"
    );
}

#[test]
fn refuses_a_kernel_with_no_such_entry_point() {
    assert_eq!(
        Kernel::new(gpu(), ADD, "other").map(|_| ()),
        Err(RunError::BadKernel(
            "no compute entry point named other".to_owned()
        )),
        "an entry point named other"
    );
}

#[test]
fn says_when_the_device_refuses_a_pipeline() {
    // Valid WGSL, but more invocations per workgroup than any device allows.
    let refusal = Kernel::new(
        gpu(),
        "@compute @workgroup_size(1024, 1024, 64)\nfn main() {}\n",
        "main",
    )
    .map(|_| ())
    .expect_err("a refused pipeline");
    // wgpu-core's words, which its version decides, under the WebGPU limits every device of
    // the tests has (finding A5-10 of the second deep review of WGSL block 1).
    assert_eq!(
        refusal.to_string(),
        format!(
            "the device refused on {}: Validation Error\\u{{a}}\\u{{a}}Caused by:\\u{{a}}  In Device::create_compute_pipeline, label = 'main'\\u{{a}}    Error matching shader requirements against the pipeline\\u{{a}}      Workgroup size [1024, 1024, 64] (67108864 total invocations) must be less or equal to the per-dimension limit `Limits::max_compute_workgroup_size_*` of [256, 256, 64] and the total invocation limit `Limits::max_compute_invocations_per_workgroup` of 256\\u{{a}}",
            gpu().adapter()
        ),
        "the device's reason, whole, naming its adapter"
    );
}

#[test]
fn refuses_a_binding_the_device_cannot_bind_when_it_compiles_the_kernel() {
    // DirectX 12's compiler, FXC, refuses a constant buffer of more than 4,096 16-byte
    // entries (error X4601, the WGSL tools workspace's README, "Measurements"), which is
    // WebGPU's default uniform binding limit, 65,536 bytes; so the harness
    // refuses a binding the device cannot bind before any backend compiles it, the same
    // refusal on every backend, at the limit accepted and one entry past it refused.
    let storage_limit: u64 = 128 << 20_u32;
    for (declared, bytes, limit) in [
        ("var<uniform> table: array<vec4<u32>, 4096>", 65_536, None),
        (
            "var<uniform> table: array<vec4<u32>, 4097>",
            65_552,
            Some(65_536),
        ),
        (
            "var<storage, read> table: array<vec4<u32>, 8388608>",
            storage_limit,
            None,
        ),
        (
            "var<storage, read> table: array<vec4<u32>, 8388609>",
            storage_limit + 16,
            Some(storage_limit),
        ),
    ] {
        let source = format!(
            "@group(0) @binding(0) {declared};
@group(0) @binding(1) var<storage, read_write> output: u32;
@compute @workgroup_size(1)
fn main() {{ output = table[4095].x; }}
"
        );
        let refused = limit.map(|limit| RunError::TooLarge {
            adapter: gpu().adapter().to_owned(),
            group: 0,
            binding: 0,
            bytes,
            limit,
        });
        assert_eq!(
            Kernel::new(gpu(), &source, "main").err(),
            refused,
            "{declared}: {bytes} bytes declared"
        );
    }
}

#[test]
fn refuses_a_source_whose_translation_passes_the_budget_before_any_backend_compiles_it() {
    // naga 30.0.2's HLSL writer makes a chain of named constants of nested arrays grow toward
    // the cube of its length (the WGSL tools workspace's README, "Measurements"), which
    // DirectX 12's backend writes whole into memory before its compiler reads it; so the
    // harness counts that text on every backend and refuses a source past its budget before
    // any backend compiles it. The chain's length is one whose text, counted apart by the
    // test's own sink (`tallied`) up to past the budget, passes it, which is asserted before
    // the kernel is compiled: a budget raised past it fails here, never passes for want of a
    // large text. Both counts stop just past the budget, so that a chain longer than needed
    // costs no more.
    let count = 1_024_u32;
    let source = crate::tests::constants_chain(count);
    let budget = crate::translation::HLSL_BUDGET;
    let counted = crate::tests::tallied(&source, budget);
    assert!(
        counted > budget,
        "{count} constants: {counted} bytes counted, past the budget of {budget}"
    );
    assert_eq!(
        Kernel::new(gpu(), &source, "main").err(),
        Some(RunError::TranslationTooLarge {
            budget: crate::translation::HLSL_BUDGET,
        }),
        "{count} constants on {}: refused by the budget, before the backend compiles it",
        gpu().adapter()
    );
    // One constant: a text far within the budget, compiled and run on every backend.
    assert_eq!(
        Kernel::new(gpu(), &crate::tests::constants_chain(1), "main")
            .and_then(|kernel| kernel.run(&[], Workgroups(1, 1, 1)))
            .map(drop),
        Ok(()),
        "one constant on {}: compiled and run",
        gpu().adapter()
    );
}

#[test]
fn refuses_a_buffer_larger_than_the_device_binds() {
    let add = kernel(ADD);
    let uniform = params(1.0, 1);
    let storage_limit = 128 << 20_u32;
    for (bytes, refused) in [
        (storage_limit, None),
        (
            storage_limit + 4,
            Some(RunError::TooLarge {
                adapter: gpu().adapter().to_owned(),
                group: 0,
                binding: 1,
                bytes: storage_limit + 4,
                limit: storage_limit,
            }),
        ),
    ] {
        let outcome = add.run(
            &[
                (0, 0, Data::Bytes(&uniform)),
                (0, 1, Data::Zeroed(bytes)),
                (0, 2, Data::Zeroed(4)),
            ],
            Workgroups(0, 0, 0),
        );
        assert_eq!(
            outcome.err(),
            refused,
            "{bytes} bytes of input, never read back, WebGPU's default storage binding limit being 128 MiB"
        );
    }
}

#[test]
fn opens_a_device_under_the_limits_asked() {
    let web = own_gpu(Limits::WebGpu);
    assert_eq!(web.limits(), &wgpu::Limits::default(), "WebGPU's defaults");
    assert_eq!(
        web.limits().max_storage_buffer_binding_size,
        128 << 20_u32,
        "128 MiB"
    );
    let own = own_gpu(Limits::Adapter);
    assert_ne!(
        own.limits(),
        web.limits(),
        "the adapter's own, beyond WebGPU's defaults"
    );
    assert!(
        own.limits().max_compute_workgroups_per_dimension >= 65_535,
        "at least WebGPU's defaults"
    );
}

#[test]
fn says_when_the_written_buffers_cannot_be_read_back() {
    let unmappable = gpu().device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let mut read = Ok(Vec::new());
    let refused = gpu().scoped(&mut || {
        let index = gpu().queue.submit(
            gpu()
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default())
                .finish(),
        );
        let index = index.expect("its turn");
        read = gpu().read_back(core::slice::from_ref(&unmappable), &index);
    });
    assert!(
        matches!(&refused, Err(RunError::Device { .. })),
        "the device refuses to map it: {refused:?}"
    );
    assert_eq!(
        read.map_err(|failure| failure.to_string()),
        Err(format!(
            "read-back failed on {}: Error occurred when trying to async map a buffer",
            gpu().adapter()
        )),
        "the mapping's reason, whole"
    );
}

/// The polls [`never_finished`] answered, one count for each test that polls through it, so
/// that two tests running at once never count each other's polls.
static POLLS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// The count of [`POLLS`] of the test that gives up after a run's polls.
const RUN_POLLS: usize = 0;

/// The count of [`POLLS`] of the test that gives up after a read's polls.
const READ_POLLS: usize = 1;

/// A poll of a GPU that never finishes, counted in `POLLS[TEST]`: any but of a millisecond
/// refused, as is one past every limit of the test.
fn never_finished<const TEST: usize>(
    _device: &wgpu::Device,
    _index: &wgpu::SubmissionIndex,
    slice: Duration,
) -> Result<(), wgpu::PollError> {
    let counted = POLLS.get(TEST).expect("a count of its own");
    if slice == Duration::from_millis(1) && counted.fetch_add(1, Ordering::Relaxed) < 1_000 {
        return Err(wgpu::PollError::Timeout);
    }
    Err(wgpu::PollError::WrongSubmissionIndex(2, 1))
}

/// A device of its own whose waits never finish, limited to `limit`, its polls counted in
/// `POLLS[TEST]`.
fn stuck<const TEST: usize>(limit: u64) -> Gpu {
    Gpu::opening(
        own_backends(),
        |_| wgpu::Limits::default(),
        never_finished::<TEST>,
    )
    .expect("a GPU of its own, its polls never finishing")
    .waiting_at_most(Duration::from_millis(limit))
}

/// Whether a held poll is inside its turn, and whether it was let go: [`held_poll`]'s
/// state, which [`buffers_whose_turn_does_not_come`] sets back for each case.
static HELD: std::sync::Mutex<(bool, bool)> = std::sync::Mutex::new((false, false));

/// Told each time [`HELD`] changes.
static HELD_CHANGED: std::sync::Condvar = std::sync::Condvar::new();

/// A poll that holds its turn at the queue until let go, a minute at most, then polls as the
/// device's own poll does: what keeps every other use of the queue from its turn, and then lets
/// the work it held finish, its callbacks run.
fn held_poll(
    device: &wgpu::Device,
    index: &wgpu::SubmissionIndex,
    slice: Duration,
) -> Result<(), wgpu::PollError> {
    drop(
        HELD_CHANGED
            .wait_timeout_while(
                inside(
                    HELD.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                ),
                Duration::from_secs(60),
                |held| !held.1,
            )
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    crate::queue::polled(device, index, slice)
}

/// `held`, marked inside its turn, and told.
fn inside(
    mut held: std::sync::MutexGuard<'static, (bool, bool)>,
) -> std::sync::MutexGuard<'static, (bool, bool)> {
    held.0 = true;
    HELD_CHANGED.notify_all();
    held
}

/// How long the tests whose turn does not come wait for it: long enough for no turn that comes
/// to miss it, never a minute ([`crate::queue::TURN_LIMIT`]).
const UNTURNED: Duration = Duration::from_millis(200);

#[test]
fn buffers_whose_turn_does_not_come() {
    // Each use of the queue that a buffer makes (a write, a submission), while another thread
    // holds the queue's turn (a run whose wait never lets it go): refused, the device given up,
    // after the turn's limit, then the holder let go.
    for case in ["an added buffer", "a write", "a dispatch", "a read"] {
        let opened = Gpu::opening(own_backends(), |_| wgpu::Limits::default(), held_poll)
            .expect("a GPU of its own, its polls held");
        let gpu = Gpu {
            queue: opened.queue.turning_within(UNTURNED),
            ..opened
        };
        let kernel = Kernel::new(&gpu, ADD, "main").expect("a kernel");
        let mut buffers = super::Buffers::new(&gpu);
        // What each use needs, made while every turn comes.
        let held = buffers.add(Data::F32(&[1.0])).expect("a buffer");
        let (_, bound) = bound_add(&mut buffers, &kernel);
        *HELD.lock().expect("the held state") = (false, false);
        let abandoned = RunError::Abandoned(gpu.adapter().to_owned());
        let (given, holder) = std::thread::scope(|scope| {
            let holder = scope.spawn(|| one_run(&kernel).map(drop));
            let given = holding(|| match case {
                "an added buffer" => buffers.add(Data::F32(&[1.0])).map(drop),
                "a write" => buffers.write(held, Data::F32(&[2.0])),
                "a dispatch" => buffers.dispatch(&[super::Step::Pass(&bound, Workgroups(1, 1, 1))]),
                _ => buffers.bytes(held).map(drop),
            });
            (given, holder.join().expect("the holder returns"))
        });
        assert_eq!(
            (given, holder, gpu.queue.is_abandoned()),
            (Err(abandoned), Ok(()), true),
            "{case}: refused, the device given up, the holder's run, whose turn had come, finished"
        );
    }
}

/// Lets a held poll go when dropped, whatever the work that held it did.
struct LetsGo;

impl Drop for LetsGo {
    fn drop(&mut self) {
        HELD.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .1 = true;
        HELD_CHANGED.notify_all();
    }
}

/// Runs `work` once a held poll is inside its turn, a minute at most, then lets it go.
fn holding<T>(work: impl FnOnce() -> T) -> T {
    let _lets_go = LetsGo;
    let (held, waited) = HELD_CHANGED
        .wait_timeout_while(
            HELD.lock().expect("the held state"),
            Duration::from_secs(60),
            |held| !held.0,
        )
        .expect("the held state");
    drop(held);
    assert!(!waited.timed_out(), "the holder's poll inside its turn");
    work()
}

/// [`ADD`]'s `kernel` run on one value.
fn one_run(kernel: &Kernel<'_>) -> Result<Outputs, RunError> {
    let uniform = params(1.0, 1);
    kernel.run(
        &[
            (0, 0, Data::Bytes(&uniform)),
            (0, 1, Data::F32(&[1.0])),
            (0, 2, Data::Zeroed(4)),
        ],
        Workgroups(1, 1, 1),
    )
}

/// [`ADD`]'s `kernel` bound to buffers of `buffers`, what it bound beside it, the output
/// last.
fn bound_add<'gpu>(
    buffers: &mut super::Buffers<'gpu>,
    kernel: &Kernel<'gpu>,
) -> ([(u32, u32, super::BufferId); 3], super::Bound) {
    let uniform = params(1.0, 1);
    let at = buffers.add(Data::Bytes(&uniform)).expect("the parameters");
    let input = buffers.add(Data::F32(&[1.0])).expect("the input");
    let output = buffers.add(Data::Zeroed(4)).expect("the output");
    let given = [(0, 0, at), (0, 1, input), (0, 2, output)];
    let bound = buffers.bind(kernel, &given).expect("bound");
    (given, bound)
}

#[test]
fn gives_up_after_the_polls_it_is_allowed_and_refuses_every_later_call_at_once() {
    for (limit, polls) in [(0, 1), (1, 1), (7, 7), (20, 20)] {
        let gpu = stuck::<RUN_POLLS>(limit);
        let kernel = Kernel::new(&gpu, ADD, "main").expect("a kernel");
        let mut buffers = super::Buffers::new(&gpu);
        let held = buffers.add(Data::F32(&[1.0])).expect("a buffer");
        let (bound_to, bound) = bound_add(&mut buffers, &kernel);
        let output = bound_to[2].2;
        assert!(!gpu.queue.is_abandoned(), "not before a wait times out");
        POLLS[RUN_POLLS].store(0, Ordering::Relaxed);
        let given = one_run(&kernel);
        assert!(
            matches!(
                &given,
                Err(RunError::TimedOut { adapter, polls: said }) if adapter == gpu.adapter() && *said == polls
            ),
            "{limit} ms: {given:?}"
        );
        assert!(
            gpu.queue.is_abandoned(),
            "kept, as wgpu would wait for it to drop"
        );
        let abandoned = RunError::Abandoned(gpu.adapter().to_owned());
        assert_eq!(one_run(&kernel).map(drop), Err(abandoned.clone()), "a run");
        assert_eq!(
            Kernel::new(&gpu, ADD, "main").map(drop),
            Err(abandoned.clone()),
            "a kernel"
        );
        assert_eq!(
            buffers.add(Data::Zeroed(4)).map(drop),
            Err(abandoned.clone()),
            "a buffer"
        );
        assert_eq!(
            buffers.write(held, Data::F32(&[2.0])),
            Err(abandoned.clone()),
            "a write"
        );
        assert_eq!(buffers.bytes(held), Err(abandoned.clone()), "a read");
        assert_eq!(
            buffers.bind(&kernel, &bound_to).map(drop),
            Err(abandoned.clone()),
            "a bind"
        );
        assert_eq!(
            buffers.dispatch(&[super::Step::Pass(&bound, Workgroups(1, 1, 1))]),
            Err(abandoned.clone()),
            "a dispatch"
        );
        assert_eq!(
            buffers.check(output, Values::F32(&[2.0]), &Tolerance::Exact, None),
            Err(Mismatch::Unread(abandoned)),
            "a check"
        );
        assert_eq!(
            POLLS[RUN_POLLS].load(Ordering::Relaxed),
            polls,
            "{limit} ms: never polled again"
        );
    }
}

#[test]
fn gives_up_on_a_read_of_buffers_as_on_a_run() {
    // The first wait that times out is a read, or the read of a check.
    for read in ["bytes", "check"] {
        let gpu = stuck::<READ_POLLS>(3);
        POLLS[READ_POLLS].store(0, Ordering::Relaxed);
        let mut buffers = super::Buffers::new(&gpu);
        let held = buffers.add(Data::F32(&[1.0])).expect("a buffer");
        let timed_out = RunError::TimedOut {
            adapter: gpu.adapter().to_owned(),
            polls: 3,
        };
        if read == "bytes" {
            assert_eq!(buffers.bytes(held), Err(timed_out), "the first read");
        } else {
            assert_eq!(
                buffers.check(held, Values::F32(&[1.0]), &Tolerance::Exact, None),
                Err(Mismatch::Unread(timed_out)),
                "the first check"
            );
        }
        assert_eq!(
            buffers.bytes(held),
            Err(RunError::Abandoned(gpu.adapter().to_owned())),
            "every later call refused, after a {read}"
        );
    }
}

#[test]
fn a_refused_poll_is_said_and_abandons_nothing() {
    let gpu = Gpu::opening(
        own_backends(),
        |_| wgpu::Limits::default(),
        |_, _, _| Err(wgpu::PollError::WrongSubmissionIndex(2, 1)),
    )
    .expect("a GPU of its own, its polls refused");
    let kernel = Kernel::new(&gpu, ADD, "main").expect("a kernel");
    let said = wgpu::PollError::WrongSubmissionIndex(2, 1).to_string();
    for run in ["first", "second"] {
        let given = one_run(&kernel);
        assert!(
            matches!(
                &given,
                Err(RunError::ReadBack { adapter, why }) if adapter == gpu.adapter() && *why == said
            ),
            "the {run} run: {given:?}"
        );
    }
    assert!(!gpu.queue.is_abandoned(), "only a wait that times out");
}

/// The polls [`stuck_for_every_thread`] answered, by the one test that polls through it.
static SHARED_POLLS: AtomicU64 = AtomicU64::new(0);

/// A poll of a GPU that never finishes, refused past a million.
fn stuck_for_every_thread(
    _device: &wgpu::Device,
    _index: &wgpu::SubmissionIndex,
    _slice: Duration,
) -> Result<(), wgpu::PollError> {
    if SHARED_POLLS.fetch_add(1, Ordering::Relaxed) < 1_000_000 {
        return Err(wgpu::PollError::Timeout);
    }
    Err(wgpu::PollError::WrongSubmissionIndex(2, 1))
}

#[test]
fn a_wait_of_another_thread_ends_when_one_times_out() {
    let opened = Gpu::opening(
        own_backends(),
        |_| wgpu::Limits::default(),
        stuck_for_every_thread,
    )
    .expect("a GPU of its own, its polls never finishing");
    let queue = &opened.queue;
    let index = queue
        .submit(
            opened
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default())
                .finish(),
        )
        .expect("its turn");
    std::thread::scope(|scope| {
        let (queue, device, index) = (&queue, &opened.device, &index);
        let waiter = scope.spawn(move || queue.wait(device, index, u64::MAX));
        // Bounded by the poll's own refusal, which would end this loop's wait too.
        for _ in 0..1_000_000_u32 {
            if SHARED_POLLS.load(Ordering::Relaxed) > 0 {
                break;
            }
            std::thread::yield_now();
        }
        // The waiter polled before this thread's wait starts, the case the test is for, not
        // only a wait that met no other (finding A5-5 of the second deep review of WGSL
        // block 1).
        assert_ne!(
            SHARED_POLLS.load(Ordering::Relaxed),
            0,
            "the other thread polled first"
        );
        let first = queue.wait(device, index, 3);
        assert!(matches!(first, Err(Unfinished::TimedOut)), "{first:?}");
        let other = waiter.join().expect("no panic");
        assert!(matches!(other, Err(Unfinished::Abandoned)), "{other:?}");
    });
}

#[test]
fn says_the_device_s_refusal_once_it_is_destroyed() {
    let gpu = own_gpu(Limits::WebGpu);
    let kernel = Kernel::new(&gpu, ADD, "main").expect("a kernel");
    gpu.device.destroy();
    let uniform = params(1.0, 1);
    let refusal = kernel
        .run(
            &[
                (0, 0, Data::Bytes(&uniform)),
                (0, 1, Data::F32(&[1.0])),
                (0, 2, Data::Zeroed(4)),
            ],
            Workgroups(1, 1, 1),
        )
        .expect_err("a destroyed device");
    assert_eq!(
        refusal.to_string(),
        format!(
            "the device refused on {}: Validation Error\\u{{a}}\\u{{a}}Caused by:\\u{{a}}  In Queue::write_buffer\\u{{a}}    Buffer with '' label is invalid\\u{{a}}",
            gpu.adapter()
        ),
        "the device's reason, whole, never a panic, naming its adapter"
    );
}

/// A buffer no device makes: a mapped usage with a storage one.
fn refused_buffer(gpu: &Gpu) {
    drop(gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("refused"),
        size: 4,
        usage: wgpu::BufferUsages::MAP_READ.union(wgpu::BufferUsages::STORAGE),
        mapped_at_creation: false,
    }));
}

#[test]
fn an_error_raised_outside_a_scope_is_the_next_call_s_refusal_never_a_panic() {
    let gpu = own_gpu(Limits::WebGpu);
    refused_buffer(&gpu);
    let refusal = gpu.scoped(&mut || {}).expect_err("recorded, then said");
    assert_eq!(
        refusal.to_string(),
        format!(
            "the device refused on {}: outside any call: Validation Error\\u{{a}}\\u{{a}}Caused by:\\u{{a}}  In Device::create_buffer, label = 'refused'\\u{{a}}    `MAP` usage can only be combined with the opposite `COPY`, requested BufferUsages(MAP_READ | STORAGE)\\u{{a}}",
            gpu.adapter()
        ),
        "the buffer's refusal, whole, naming the adapter"
    );
    assert_eq!(gpu.scoped(&mut || {}), Ok(()), "said once");
}

#[test]
fn says_every_error_of_a_call_on_one_line() {
    let gpu = own_gpu(Limits::WebGpu);
    refused_buffer(&gpu);
    let refusal = gpu
        .scoped(&mut || {
            drop(
                gpu.device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("scoped"),
                        source: wgpu::ShaderSource::Wgsl("fn main( {".into()),
                    }),
            );
        })
        .expect_err("two errors")
        .to_string();
    assert!(
        refusal.contains("scoped") && refusal.contains("refused") && !refusal.contains('\n'),
        "the scope's and the one outside it: {refusal}"
    );
}

#[test]
fn says_an_error_raised_outside_any_call_as_such() {
    // Finding A1-8 of the second deep review of WGSL block 1 (#46): an error no scope caught
    // was said by the next call as if that call had raised it.
    let gpu = own_gpu(Limits::WebGpu);
    gpu.faults
        .uncaught
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .extend(["x".to_owned(), "y".to_owned()]);
    assert_eq!(
        gpu.scoped(&mut || {}),
        Err(RunError::Device {
            adapter: gpu.adapter().to_owned(),
            why: "outside any call: x; outside any call: y".to_owned()
        }),
        "each said as raised outside any call, in its order"
    );
    assert_eq!(gpu.scoped(&mut || {}), Ok(()), "said once");
}

#[test]
fn catches_every_kind_of_error_a_scope_catches() {
    // A new kind in a later wgpu fails to compile here.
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
        ],
        "each kind once"
    );
}

#[test]
fn says_an_error_with_the_cause_it_does_not_show_itself() {
    let cause = || Box::new(std::io::Error::other("no room"));
    for (error, said) in [
        (
            wgpu::Error::OutOfMemory { source: cause() },
            "Out of Memory: no room",
        ),
        (
            wgpu::Error::Validation {
                source: cause(),
                description: "a bad call".to_owned(),
            },
            "a bad call",
        ),
        (
            wgpu::Error::Internal {
                source: cause(),
                description: "a back end".to_owned(),
            },
            "a back end",
        ),
    ] {
        assert_eq!(
            super::said(&error),
            said,
            "whole: a cause its own message holds is not repeated: {error:?}"
        );
    }
}

#[test]
fn says_the_device_is_lost_from_the_first_call_after_it() {
    let gpu = own_gpu(Limits::WebGpu);
    let kept = Kernel::new(&gpu, ADD, "main").expect("a kernel");
    let mut made = super::Buffers::new(&gpu);
    let (bound_to, bound) = bound_add(&mut made, &kept);
    let output = bound_to[2].2;
    gpu.device.destroy();
    let polled = gpu.device.poll(wgpu::PollType::Poll);
    assert!(polled.is_ok(), "the loss told by the poll: {polled:?}");
    let lost = RunError::Lost {
        adapter: gpu.adapter().to_owned(),
        why: "Destroyed".to_owned(),
    };
    let mut buffers = super::Buffers::new(&gpu);
    assert_eq!(
        buffers.add(Data::Zeroed(4)).map(drop),
        Err(lost.clone()),
        "a buffer wgpu itself makes without an error"
    );
    assert_eq!(
        buffers.add(Data::F32(&[1.0])).map(drop),
        Err(lost.clone()),
        "a buffer wgpu refuses: the loss, not the refusal it causes"
    );
    assert_eq!(
        Kernel::new(&gpu, ADD, "main").map(drop),
        Err(lost.clone()),
        "a kernel"
    );
    assert_eq!(gpu.read(&[]), Err(lost.clone()), "a read");
    let uniform = params(1.0, 1);
    assert_eq!(
        refused(
            &kept,
            &[
                (0, 0, Data::Bytes(&uniform)),
                (0, 1, Data::F32(&[1.0])),
                (0, 2, Data::Zeroed(4)),
            ]
        ),
        lost,
        "a run of a kernel made before"
    );
    assert_eq!(
        made.write(output, Data::F32(&[2.0])),
        Err(lost.clone()),
        "a write of a buffer made before"
    );
    assert_eq!(
        made.bind(&kept, &bound_to).map(drop),
        Err(lost.clone()),
        "a bind"
    );
    assert_eq!(
        made.dispatch(&[super::Step::Pass(&bound, Workgroups(1, 1, 1))]),
        Err(lost.clone()),
        "a dispatch"
    );
    assert_eq!(made.bytes(output), Err(lost.clone()), "a read");
    assert_eq!(
        made.check(output, Values::F32(&[1.0]), &Tolerance::Exact, None),
        Err(Mismatch::Unread(lost)),
        "a check"
    );
}

#[test]
fn says_a_wait_that_ended_and_a_poll_refused_apart() {
    let adapter = gpu().adapter().to_owned();
    assert_eq!(
        gpu().unfinished(Unfinished::TimedOut),
        RunError::TimedOut {
            adapter: adapter.clone(),
            polls: 60_000,
        },
        "the GPU still at work"
    );
    assert_eq!(
        gpu().unfinished(Unfinished::Abandoned),
        RunError::Abandoned(adapter.clone()),
        "given up on by another thread"
    );
    assert_eq!(
        gpu().unfinished(Unfinished::Unturned),
        RunError::Abandoned(adapter.clone()),
        "a turn at the queue that did not come"
    );
    assert!(
        matches!(
            gpu().unfinished(Unfinished::Refused("no".to_owned())),
            RunError::ReadBack { adapter: named, why } if named == adapter && why == "no"
        ),
        "a poll refused"
    );
}

#[test]
fn says_why_a_device_was_lost() {
    use wgpu::DeviceLostReason::{Destroyed, Unknown};
    assert_eq!(super::loss(Destroyed, ""), "Destroyed", "no message");
    assert_eq!(
        super::loss(Unknown, "the driver reset"),
        "Unknown: the driver reset",
        "wgpu's message"
    );
}

#[test]
fn says_when_no_adapter_answers() {
    // wgpu's words, then each API it was built with as not requested: a list that differs
    // with the platform's build, held to that shape.
    assert!(
        matches!(
            Gpu::open(wgpu::Backends::empty(), Limits::WebGpu),
            Err(RunError::NoAdapter(why))
                if why
                    .strip_prefix("No suitable graphics adapter found; ")
                    .is_some_and(|apis| apis
                        .split(", ")
                        .all(|api| api.ends_with(" not requested")))
        ),
        "no API asked for"
    );
}

#[test]
fn says_when_the_adapter_refuses_a_device() {
    let refusal = Gpu::opening(
        own_backends(),
        |limits| wgpu::Limits {
            max_bind_groups: u32::MAX,
            ..limits
        },
        crate::queue::polled,
    )
    .expect_err("limits beyond the adapter's");
    // wgpu-core's words up to the adapter's own limit, which differs by adapter: that part
    // is held to a number.
    assert!(
        matches!(&refusal, RunError::NoDevice { adapter, why }
            if adapter == gpu().adapter()
                && why
                    .strip_prefix("Limit 'max_bind_groups' value 4294967295 is better than allowed ")
                    .is_some_and(|allowed| allowed.parse::<u32>().is_ok())),
        "the adapter's reason, naming it (the shared device's): {refusal}"
    );
}

#[test]
fn shares_one_device() {
    let first = Gpu::shared().expect("a GPU");
    let second = Gpu::shared().expect("a GPU");
    assert!(core::ptr::eq(first, second), "the same device");
    assert_eq!(
        (first.slices, first.depth),
        (super::WAIT_SLICES, crate::Depth::DEFAULT),
        "the default wait and depth, which a test cannot change on it"
    );
}

#[test]
fn opens_the_shared_device_on_the_apis_wgpu_backend_lists() {
    // wgpu's own reading of the variable, its names in any case (finding A5-16 of the second
    // deep review of WGSL block 1); a list of none refused naming it.
    assert_eq!(
        super::backends(None),
        Ok(wgpu::Backends::all()),
        "not set: all of them"
    );
    for (value, apis) in [
        ("vulkan", wgpu::Backends::VULKAN),
        ("VULKAN", wgpu::Backends::VULKAN),
        (
            "metal,vulkan",
            wgpu::Backends::METAL | wgpu::Backends::VULKAN,
        ),
        ("dx12, nope", wgpu::Backends::DX12),
    ] {
        assert_eq!(super::backends(Some(value)), Ok(apis), "{value}");
    }
    for value in ["", "nope", " , "] {
        assert_eq!(
            super::backends(Some(value)),
            Err(RunError::NoAdapter(format!(
                "WGPU_BACKEND lists no API wgpu knows: {value:?}"
            ))),
            "{value:?}"
        );
    }
}

#[test]
fn names_an_adapter_a_driver_left_unnamed() {
    // A driver's name, which no specification requires not empty (findings A1-9 and A13-9 of
    // the second deep review of WGSL block 1).
    for (name, said) in [
        ("Apple M2 Pro", "Apple M2 Pro (metal)"),
        ("", "(unnamed) (metal)"),
        (" \t", "(unnamed) (metal)"),
    ] {
        assert_eq!(super::named(name, wgpu::Backend::Metal), said, "{name:?}");
    }
    assert_eq!(
        super::named("llvmpipe", wgpu::Backend::Vulkan),
        "llvmpipe (vulkan)",
        "the API as wgpu names it"
    );
}

#[test]
fn reads_values_only_as_the_scalar_the_shader_declares() {
    let others = Outputs {
        adapter: "Test GPU (Vulkan)".to_owned(),
        buffers: vec![
            unproven(0, 0, Some(Scalar::I32), vec![0xfe, 0xff, 0xff, 0xff]),
            unproven(0, 1, Some(Scalar::U32), vec![0xfe, 0xff, 0xff, 0xff]),
            unproven(0, 2, None, vec![0; 4]),
        ],
    };
    assert_eq!(others.i32s(0, 0), Ok(vec![-2_i32]), "i32 values");
    assert_eq!(others.u32s(0, 1), Ok(vec![0xffff_fffe]), "u32 values");
    for (found, asked) in [
        (others.f32s(0, 2).map(drop), "f32"),
        (others.i32s(0, 2).map(drop), "i32"),
        (others.u32s(0, 2).map(drop), "u32"),
    ] {
        assert_eq!(
            found,
            Err(RunError::BadLayout {
                group: 0,
                binding: 2,
                why: format!(
                    "{asked} values asked, the shader declares mixed or padded ones: read bytes"
                )
            }),
            "several kinds, or padding"
        );
    }
}

#[test]
fn transports_the_bits_of_every_value() {
    let floats = [
        f32::from_bits(0x7fc0_1234),
        -0.0,
        f32::INFINITY,
        f32::from_bits(1),
    ];
    assert_eq!(
        Data::F32(&floats).bytes().as_deref(),
        Some(
            &[
                0x34, 0x12, 0xc0, 0x7f, 0, 0, 0, 0x80, 0, 0, 0x80, 0x7f, 1, 0, 0, 0
            ][..]
        ),
        "a payload, a negative zero, an infinity, the least subnormal, little-endian"
    );
    assert_eq!(
        Data::U32(&[0x0102_0304]).bytes().as_deref(),
        Some(&[4, 3, 2, 1][..]),
        "little-endian"
    );
    assert_eq!(
        Data::I32(&[-2_i32]).bytes().as_deref(),
        Some(&[0xfe, 0xff, 0xff, 0xff][..]),
        "two's complement"
    );
    let given = [9, 8];
    assert!(
        matches!(
            Data::Bytes(&given).bytes(),
            Some(alloc::borrow::Cow::Borrowed(bytes)) if bytes.as_ptr() == given.as_ptr() && bytes.len() == given.len()
        ),
        "the bytes given themselves, borrowed, never copied"
    );
    assert_eq!(Data::Zeroed(1 << 60_u32).bytes(), None, "nothing to copy");
    let lengths = [
        Data::F32(&floats).len(),
        Data::U32(&[1, 2]).len(),
        Data::I32(&[1_i32, 2_i32, 3_i32]).len(),
        Data::Bytes(&[1]).len(),
        Data::Zeroed(1 << 60_u32).len(),
    ];
    assert_eq!(lengths, [16, 8, 12, 1, 1 << 60_u32], "the bytes of each");
    let outputs = Outputs {
        adapter: "Test GPU (Vulkan)".to_owned(),
        buffers: vec![unproven(
            1,
            2,
            Some(Scalar::F32),
            vec![0x34, 0x12, 0xc0, 0x7f, 0xfe, 0xff, 0xff, 0xff, 7],
        )],
    };
    assert_eq!(
        outputs.f32s(1, 2).map(|values| values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()),
        Ok(vec![0x7fc0_1234, 0xffff_fffe]),
        "the bits back, payloads included; a trailing byte is no value"
    );
    for (found, asked) in [
        (outputs.i32s(1, 2).map(drop), "i32"),
        (outputs.u32s(1, 2).map(drop), "u32"),
    ] {
        assert_eq!(
            found,
            Err(RunError::BadLayout {
                group: 1,
                binding: 2,
                why: format!("{asked} values asked, the shader declares f32")
            }),
            "another scalar than the shader's"
        );
    }
    assert_eq!(outputs.bytes(1, 2).map(<[u8]>::len), Ok(9), "every byte");
    for (group, binding) in [(1, 1), (0, 2), (2, 2)] {
        let missing = RunError::NotWritten { group, binding };
        assert_eq!(
            outputs.bytes(group, binding),
            Err(missing.clone()),
            "{missing}"
        );
        assert_eq!(
            outputs.u32s(group, binding),
            Err(missing.clone()),
            "{missing}"
        );
        assert_eq!(
            outputs.i32s(group, binding),
            Err(missing.clone()),
            "{missing}"
        );
        assert_eq!(
            outputs.f32s(group, binding),
            Err(missing.clone()),
            "{missing}"
        );
    }
}

#[test]
fn says_a_buffer_larger_than_the_device_makes_as_its_own_error() {
    // One device limit, one kind of error, its fields typed (finding A7-9 of the second deep
    // review of WGSL block 1).
    assert_eq!(
        RunError::BufferTooLarge {
            adapter: "Test\nGPU".to_owned(),
            bytes: 8,
            limit: 4,
        }
        .to_string(),
        "too large on Test\\u{a}GPU: 8 bytes asked for one buffer, at most 4 made",
        "the adapter made safe, the bytes asked and the most made"
    );
}

#[test]
fn says_what_a_test_can_do_once_a_wait_for_the_gpu_gave_up() {
    // The remedy a test can apply, a device of its own (finding A13-7 of the second deep
    // review of WGSL block 1).
    for (error, said) in [
        (
            RunError::TimedOut {
                adapter: "Test\nGPU".to_owned(),
                polls: 7,
            },
            "the GPU has not finished on Test\\u{a}GPU: gave up after 7 polls of a millisecond; a \
             longer wait: `Gpu::waiting_at_most`, on a device of its own",
        ),
        (
            RunError::Abandoned("Test\nGPU".to_owned()),
            "an earlier run never finished on Test\\u{a}GPU: the device is not used again; open \
             another (`Gpu::open`)",
        ),
    ] {
        assert_eq!(error.to_string(), said, "{said}");
    }
}

#[test]
fn says_each_error_on_one_safe_line() {
    let invalid = validate("fn f(").expect_err("a parse error");
    let cases = [
        (
            RunError::NoAdapter("none\nhere".to_owned()),
            "no GPU adapter: none\\u{a}here",
        ),
        (
            RunError::NoDevice {
                adapter: "GPU\u{1b}".to_owned(),
                why: "limits".to_owned(),
            },
            "no GPU device on GPU\\u{1b}: limits",
        ),
        (
            RunError::InvalidShader(invalid.clone()),
            &format!("invalid shader: {invalid}"),
        ),
        (
            RunError::BadKernel("no \u{1b}entry".to_owned()),
            "bad kernel: no \\u{1b}entry",
        ),
        (
            RunError::BadLayout {
                group: 3,
                binding: 4,
                why: "too\rshort".to_owned(),
            },
            "bad layout: group 3 binding 4: too\\u{d}short",
        ),
        (
            RunError::TooManyWorkgroups {
                adapter: "Test\nGPU".to_owned(),
                asked: Workgroups(70_000, 2, 3),
                limit: 65_535,
            },
            "too many workgroups on Test\\u{a}GPU: 70000x2x3 asked, at most 65535 per dimension",
        ),
        (
            RunError::TooLarge {
                adapter: "Test\rGPU".to_owned(),
                group: 0,
                binding: 2,
                bytes: 134_217_732,
                limit: 134_217_728,
            },
            "too large on Test\\u{d}GPU: group 0 binding 2: 134217732 bytes, at most \
             134217728 bound",
        ),
        (
            RunError::NotWritten {
                group: 1,
                binding: 0,
            },
            "not written: group 1 binding 0 is no read_write buffer of the kernel",
        ),
        (
            RunError::TranslationTooLarge { budget: 16 },
            "translation too large: the shader's HLSL text, which DirectX 12's backend holds \
             whole before it compiles it, passes 16 bytes; refused on every backend",
        ),
        (
            RunError::Device {
                adapter: "Test GPU (Metal)".to_owned(),
                why: "out\nof memory".to_owned(),
            },
            "the device refused on Test GPU (Metal): out\\u{a}of memory",
        ),
        (
            RunError::Lost {
                adapter: "Test\u{7}GPU".to_owned(),
                why: "reset\nby the driver".to_owned(),
            },
            "device lost on Test\\u{7}GPU: reset\\u{a}by the driver",
        ),
        (
            RunError::BadBuffer("too\nlarge".to_owned()),
            "bad buffer: too\\u{a}large",
        ),
        (
            RunError::ReadBack {
                adapter: "Test\rGPU".to_owned(),
                why: "lost".to_owned(),
            },
            "read-back failed on Test\\u{d}GPU: lost",
        ),
    ];
    for (error, line) in cases {
        assert_eq!(error.to_string(), line, "shown");
        assert_eq!(
            format!("{error:?}"),
            line,
            "and in a failed test, which prints Debug"
        );
    }
}

#[test]
fn polls_a_future_once_and_says_whether_it_was_ready() {
    let mut polls = 0_u32;
    assert!(
        answered(core::pin::pin!(core::future::poll_fn(|_| {
            polls = polls.saturating_add(1);
            core::task::Poll::Ready(())
        }))),
        "ready"
    );
    assert_eq!(polls, 1, "polled once");
    let mut pending_polls = 0_u32;
    assert!(
        !answered(core::pin::pin!(core::future::poll_fn(|_| {
            pending_polls = pending_polls.saturating_add(1);
            core::task::Poll::Pending
        }))),
        "pending, which wgpu's native futures never are: said, never waited for"
    );
    assert_eq!(pending_polls, 1, "polled once");
}

#[test]
fn checks_a_buffer_written_against_a_reference() {
    let kernel = kernel(ADD);
    let input = [0.5_f32, 1.0_f32, 2.0_f32];
    let uniform = params(3.0, 3);
    let outputs = kernel
        .run(
            &[
                (0, 0, Data::Bytes(&uniform)),
                (0, 1, Data::F32(&input)),
                (0, 2, Data::Zeroed(12)),
            ],
            Workgroups(1, 1, 1),
        )
        .expect("a run");
    let exact = Tolerance::Exact;
    assert_eq!(
        outputs.check(0, 2, Values::F32(&[2.5, 4.0, 7.0]), &exact, None),
        Ok(()),
        "each value exact (every value and product is exact in f32)"
    );
    let describe = |index: usize| format!("input {:?}", input.get(index));
    assert_eq!(
        outputs
            .check(0, 2, Values::F32(&[2.5, 4.0, 7.5]), &exact, Some(&describe))
            .map_err(|mismatch| mismatch.to_string()),
        Err(format!(
            "group 0 binding 2: first difference at index 2 on {}: expected 7.5 (0x40f00000), \
             actual 7.0 (0x40e00000), bit for bit expected; inputs: input Some(2.0)",
            gpu().adapter()
        )),
        "the first difference on the shared device's adapter, its inputs described by the test"
    );
    assert_eq!(
        outputs.check(0, 1, Values::F32(&input), &exact, None),
        Err(Mismatch::NotWritten {
            group: 0,
            binding: 1
        }),
        "an input is not read back"
    );
    assert_eq!(
        outputs.check(0, 2, Values::U32(&[0, 0, 0]), &exact, None),
        Err(at(
            0,
            2,
            Mismatch::Kinds {
                actual: "f32",
                expected: "u32"
            }
        )),
        "the shader declares f32"
    );
}

#[test]
fn checks_each_scalar_and_bytes_against_what_the_shader_declares() {
    let bytes = vec![1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
    let outputs = Outputs {
        adapter: "Test\nGPU (Vulkan)".to_owned(),
        buffers: vec![
            unproven(0, 0, Some(Scalar::U32), bytes.clone()),
            unproven(0, 1, Some(Scalar::I32), bytes.clone()),
            unproven(0, 2, Some(Scalar::F32), bytes.clone()),
            unproven(0, 3, None, bytes.clone()),
        ],
    };
    let exact = Tolerance::Exact;
    assert_eq!(
        outputs.check(0, 0, Values::U32(&[1, u32::MAX]), &exact, None),
        Ok(()),
        "as u32"
    );
    assert_eq!(
        outputs
            .check(0, 0, Values::U32(&[1, 0]), &exact, None)
            .map_err(|mismatch| mismatch.to_string()),
        Err(
            "group 0 binding 0: first difference at index 1 on Test\\u{a}GPU (Vulkan): expected \
             0 (0x00000000), actual 4294967295 (0xffffffff), bit for bit expected"
                .to_owned()
        ),
        "the adapter named, on one line"
    );
    assert_eq!(
        outputs.check(0, 1, Values::I32(&[1_i32, -1_i32]), &exact, None),
        Ok(()),
        "as i32"
    );
    assert_eq!(
        outputs.check(0, 1, Values::I32(&[1_i32, 1_i32]), &exact, None),
        Err(at(
            0,
            1,
            Mismatch::Differs {
                index: 1,
                expected: Value::I32(1),
                actual: Value::I32(-1),
                apart: None,
                inputs: None,
                adapter: Some("Test\nGPU (Vulkan)".to_owned())
            }
        )),
        "as i32, the second differing, on the adapter that computed it"
    );
    assert_eq!(
        outputs
            .check(
                0,
                2,
                Values::F32(&[f32::from_bits(1), f32::from_bits(u32::MAX)]),
                &exact,
                None
            )
            .map_err(|mismatch| mismatch.to_string()),
        Ok(()),
        "as f32, a subnormal and a NaN, bit for bit"
    );
    for at in 0..4_u32 {
        assert_eq!(
            outputs.check(0, at, Values::Bytes(&bytes), &exact, None),
            Ok(()),
            "bytes compare with binding {at}"
        );
    }
    assert_eq!(
        outputs.check(0, 3, Values::U32(&[1, u32::MAX]), &exact, None),
        Err(at(
            0,
            3,
            Mismatch::Kinds {
                actual: "mixed or padded",
                expected: "u32"
            }
        )),
        "mixed members compare as bytes only"
    );
    for (expected, kind) in [
        (Values::I32(&[1_i32, -1_i32]), "i32"),
        (Values::F32(&[1.0, 2.0]), "f32"),
    ] {
        assert_eq!(
            outputs.check(0, 3, expected, &exact, None),
            Err(at(
                0,
                3,
                Mismatch::Kinds {
                    actual: "mixed or padded",
                    expected: kind
                }
            )),
            "{kind} against mixed members"
        );
    }
}

#[test]
fn runs_the_same_kernels_on_every_adapter_of_the_machine() {
    let every = Gpu::every(
        wgpu::Backends::from_env().unwrap_or_default(),
        Limits::WebGpu,
    )
    .expect("an adapter");
    let mut adapters = Vec::new();
    for opened in &every {
        let device = opened.as_ref().expect("a device on each adapter");
        assert_eq!(
            device.limits(),
            &wgpu::Limits::default(),
            "under WebGPU's limits: {}",
            device.adapter()
        );
        let add = Kernel::new(device, ADD, "main").expect("a kernel");
        let uniform = params(3.0, 3);
        let outputs = add
            .run(
                &[
                    (0, 0, Data::Bytes(&uniform)),
                    (0, 1, Data::F32(&[0.5, 1.0, 2.0])),
                    (0, 2, Data::Zeroed(12)),
                ],
                Workgroups(1, 1, 1),
            )
            .expect("a run");
        assert_eq!(
            outputs.check(0, 2, Values::F32(&[2.5, 4.0, 7.0]), &Tolerance::Exact, None),
            Ok(()),
            "the same bits on {} (every value and product is exact in f32)",
            device.adapter()
        );
        adapters.push(device.adapter().to_owned());
    }
    assert!(
        adapters.iter().any(|adapter| adapter == gpu().adapter()),
        "the shared device's adapter among them: {adapters:?}"
    );
    let backends = wgpu::Backends::from_env().unwrap_or_default();
    let instance = wgpu::Instance::new(super::described(backends));
    let mut listed = Vec::new();
    assert!(
        answered(core::pin::pin!(async {
            listed = instance
                .enumerate_adapters(backends)
                .await
                .iter()
                .map(|adapter| {
                    let info = adapter.get_info();
                    format!("{} ({})", info.name, info.backend)
                })
                .collect();
        })),
        "ready"
    );
    assert_eq!(adapters, listed, "every adapter wgpu lists, in its order");
    for device in Gpu::every(
        wgpu::Backends::from_env().unwrap_or_default(),
        Limits::Adapter,
    )
    .expect("an adapter")
    .iter()
    .map(|opened| opened.as_ref().expect("a device on each adapter"))
    {
        assert_ne!(
            device.limits(),
            &wgpu::Limits::default(),
            "the adapter's own limits: {}",
            device.adapter()
        );
    }
}

#[test]
fn refuses_to_open_every_adapter_of_a_machine_that_has_none() {
    assert!(
        matches!(
            Gpu::every(wgpu::Backends::empty(), Limits::WebGpu),
            Err(RunError::NoAdapter(why)) if why == "none of the APIs asked for lists one"
        ),
        "never an empty list, over which a test would prove its kernels on nothing"
    );
}

#[test]
fn refuses_values_given_where_the_layout_has_padding() {
    let kernel = kernel(
        "@group(0) @binding(0) var<storage, read> points: array<vec3<f32>>;
@group(0) @binding(1) var<storage, read_write> heights: array<f32>;
@compute @workgroup_size(4)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&heights) { heights[id.x] = points[id.x].y; }
}
",
    );
    let packed: Vec<f32> = (0..12_u16).map(f32::from).collect();
    assert_eq!(
        refused(
            &kernel,
            &[(0, 0, Data::F32(&packed)), (0, 1, Data::Zeroed(16))]
        ),
        RunError::BadLayout {
            group: 0,
            binding: 0,
            why: "f32 values given, the shader lays its values out with padding between them: give bytes, padding included".to_owned()
        },
        "twelve f32 for four vec3, which would land in three padded elements"
    );
    let padded: Vec<u8> = (0..4_u16)
        .flat_map(|point| {
            [3 * point, 3 * point + 1, 3 * point + 2]
                .into_iter()
                .map(|value| f32::from(value).to_bits())
                .chain([0])
                .flat_map(u32::to_le_bytes)
        })
        .collect();
    let outputs = kernel
        .run(
            &[(0, 0, Data::Bytes(&padded)), (0, 1, Data::Zeroed(16))],
            Workgroups(1, 1, 1),
        )
        .expect("a run");
    assert_eq!(
        outputs.check(
            0,
            1,
            Values::F32(&[1.0, 4.0, 7.0, 10.0]),
            &Tolerance::Exact,
            None
        ),
        Ok(()),
        "each point's y, given as bytes, padding included"
    );
}

#[test]
fn refuses_an_override_constant_with_no_default_value() {
    let source = "override size: u32;
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(1)
fn main() { data[0] = size; }
";
    assert_eq!(
        Kernel::new(gpu(), source, "main").map(drop),
        Err(RunError::BadKernel(
            "override size has no default value, and the harness sets no override constant"
                .to_owned()
        )),
        "a constant the pipeline would lack"
    );
    for (unset, why) in [
        (
            "override unread: u32;
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(1)
fn main() { data[0] = 5u; }
",
            "one nothing reads",
        ),
        (
            "override elsewhere: u32;
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(1)
fn main() { data[0] = 5u; }
@compute @workgroup_size(1)
fn other() { data[0] = elsewhere; }
",
            "one another entry point reads",
        ),
    ] {
        let outputs = kernel(unset)
            .run(&[(0, 0, Data::Zeroed(4))], Workgroups(1, 1, 1))
            .expect("a run");
        assert_eq!(outputs.u32s(0, 0), Ok(vec![5]), "{why}");
    }
    assert_eq!(
        Kernel::new(
            gpu(),
            "override size: u32;
override doubled: u32 = size * 2u;
@compute @workgroup_size(doubled)
fn main() {}
",
            "main"
        )
        .map(drop),
        Err(RunError::BadKernel(
            "override size has no default value, and the harness sets no override constant"
                .to_owned()
        )),
        "one a default and the workgroup size read"
    );
    let defaulted = kernel(
        "override size: u32 = 7u;
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(1)
fn main() { data[0] = size; }
",
    );
    let outputs = defaulted
        .run(&[(0, 0, Data::Zeroed(4))], Workgroups(1, 1, 1))
        .expect("a run");
    assert_eq!(outputs.u32s(0, 0), Ok(vec![7]), "its default value");
}

#[test]
fn compiles_a_kernel_within_the_depth_its_device_reads() {
    let source = |levels: usize| {
        format!(
            "@group(0) @binding(0) var<storage, read_write> o: array<u32>;
@compute @workgroup_size(1) fn main() {{ var x = o[0]; x = x{}; o[0] = x; }}",
            " * x".repeat(levels)
        )
    };
    let opened = own_gpu(Limits::WebGpu);
    let gpu = opened.reading_at_most(crate::Depth::at_most(8).expect("a depth"));
    assert!(Kernel::new(&gpu, &source(8), "main").is_ok(), "at it");
    assert!(
        matches!(
            Kernel::new(&gpu, &source(9), "main"),
            Err(RunError::InvalidShader(invalid)) if invalid.stage() == crate::Stage::Depth
        ),
        "past it"
    );
    let narrow = own_gpu(Limits::WebGpu)
        .reading_broad_at_most(crate::Breadth::at_most(64).expect("a breadth"));
    assert!(
        matches!(
            Kernel::new(&narrow, &source(40), "main"),
            Err(RunError::InvalidShader(invalid)) if invalid.stage() == crate::Stage::Breadth
        ),
        "a body of more than 64 tokens on a device that reads 64"
    );
}

#[test]
fn refuses_a_kernel_with_no_way_out_before_the_gpu() {
    let refused = Kernel::new(
        gpu(),
        "@compute @workgroup_size(1)\nfn main() {\n    loop {}\n}\n",
        "main",
    );
    assert!(
        matches!(
            &refused,
            Err(RunError::InvalidShader(invalid)) if invalid.to_string()
                == "3:5: invalid: a loop with no way out (no break of its own, break if or \
                    return), which WGSL refuses as obviously infinite"
        ),
        "{:?}",
        refused.map(drop)
    );
}

#[test]
fn places_a_tolerance_that_cannot_apply_to_the_binding_checked() {
    let outputs = Outputs {
        adapter: "Test GPU (Vulkan)".to_owned(),
        buffers: vec![unproven(0, 1, Some(Scalar::I32), vec![1, 0, 0, 0])],
    };
    assert_eq!(
        outputs.check(
            0,
            1,
            Values::I32(&[1_i32]),
            &Tolerance::ulps(1, "a unit").expect("a tolerance"),
            None
        ),
        Err(at(
            0,
            1,
            Mismatch::BadTolerance(
                "a tolerance on i32: only f32 values take one, the others are compared bit for bit"
                    .to_owned()
            )
        )),
        "a tolerance that cannot apply, placed (the targeted review of finding A8-4 of the \
         second deep review of WGSL block 1)"
    );
}

#[test]
fn a_check_refuses_as_compare_does_placed_once_and_never_an_unwritten_binding() {
    // The law of `Mismatch::In` (the targeted review of finding A8-4 of the second deep
    // review of WGSL block 1): over every declared scalar, every kind and length of
    // reference and every tolerance, a check refuses exactly as the comparison of what it
    // read refuses, wrapped once with its binding; a binding the kernel does not write is
    // refused unwrapped; and `compare`, which knows no place, never wraps.
    // Shown to fail on a broken variant (2026-11-29): `Outputs::check` wrapping its
    // `NotWritten` too failed the law with "an unwritten binding refused unwrapped", the check
    // saying "group 0 binding 9: not written: group 0 binding 9 is no read_write buffer of
    // the kernel".
    let bytes = vec![1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
    let outputs = Outputs {
        adapter: "Test GPU (Vulkan)".to_owned(),
        buffers: vec![
            unproven(0, 0, Some(Scalar::U32), bytes.clone()),
            unproven(0, 1, Some(Scalar::I32), bytes.clone()),
            unproven(0, 2, Some(Scalar::F32), bytes.clone()),
        ],
    };
    let words = [1_u32, u32::MAX];
    let read = [
        Values::U32(&words),
        Values::I32(&[1_i32, -1_i32]),
        Values::F32(&[f32::from_bits(1), f32::from_bits(u32::MAX)]),
    ];
    let references = [
        Values::U32(&[1, u32::MAX]),
        Values::U32(&[1, 0]),
        Values::U32(&[1]),
        Values::I32(&[1_i32, -1_i32]),
        Values::F32(&[1.0, 2.0]),
        Values::Bytes(&bytes),
        Values::Bytes(&bytes[..4]),
    ];
    let tolerances = [
        Tolerance::Exact,
        Tolerance::ulps(1, "a unit").expect("a tolerance"),
        Tolerance::absolute(0.5, "a half").expect("a tolerance"),
    ];
    let mut refused = 0_u32;
    for (binding, actual) in (0_u32..).zip(read) {
        for expected in references {
            for tolerance in &tolerances {
                let checked = outputs.check(0, binding, expected, tolerance, None);
                let as_bytes = if matches!(expected, Values::Bytes(_)) {
                    Values::Bytes(&bytes)
                } else {
                    actual
                };
                let direct = crate::compare::comparing(
                    as_bytes,
                    expected,
                    tolerance,
                    None,
                    Some("Test GPU (Vulkan)"),
                );
                refused = refused.saturating_add(u32::from(direct != Ok(())));
                assert_eq!(
                    checked,
                    direct.map_err(|mismatch| at(0, binding, mismatch)),
                    "binding {binding}, {expected:?}, {tolerance:?}"
                );
                assert!(
                    !matches!(
                        crate::compare(as_bytes, expected, tolerance, None),
                        Err(Mismatch::In { .. })
                    ),
                    "compare never places a mismatch"
                );
            }
        }
    }
    // 3 bindings × 7 references × 3 tolerances, 5 accepted: each scalar's own values and
    // each binding's 8 bytes, exactly; the f32 values (a subnormal, a NaN) match no float.
    assert_eq!(
        refused, 58,
        "the cases refused: the law reaches its refusals"
    );
    assert_eq!(
        outputs.check(0, 9, Values::U32(&words), &Tolerance::Exact, None),
        Err(Mismatch::NotWritten {
            group: 0,
            binding: 9
        }),
        "an unwritten binding refused unwrapped"
    );
}

#[test]
fn compiles_with_fxc_on_directx_12_and_asks_no_display() {
    // #53 step 3: wgpu's default compiler searches the DLL search path for DXC's library;
    // the harness names FXC, and keeps the backends it is given.
    for backends in [
        wgpu::Backends::DX12,
        wgpu::Backends::all(),
        wgpu::Backends::VULKAN,
    ] {
        let descriptor = super::described(backends);
        assert!(
            matches!(
                descriptor.backend_options.dx12.shader_compiler,
                wgpu::Dx12Compiler::Fxc
            ),
            "FXC, never `Auto`"
        );
        assert_eq!(descriptor.backends, backends, "the backends asked");
        assert!(descriptor.display.is_none(), "no display");
        assert_eq!(
            descriptor.flags,
            wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL,
            "wgpu's release flags, in a debug build as in a release one"
        );
    }
}

/// On Windows, the checks' tests run on WARP through Direct3D 12, as the Windows job claims:
/// wgpu drops a backend it cannot make (FXC not loaded, say) without an error, and picks
/// another adapter where one answers, so a test asserts the adapter the shared device
/// opened, by the name WARP gives itself and the API, rather than passing on another. The
/// checks run on Windows only as CI's Windows part, on a runner with no GPU; that the DLL
/// is the pinned package's, and not System32's, is in the job's log (its hash).
#[cfg(windows)]
#[test]
fn runs_on_warp_through_direct3d_12_on_windows() {
    assert_eq!(
        gpu().adapter(),
        "Microsoft Basic Render Driver (dx12)",
        "the shared device on WARP, through Direct3D 12"
    );
}

#[test]
fn holds_a_kernel_s_exact_outputs_to_bit_for_bit() {
    // A kernel whose shader declares the exact tier, run over values the test gives: its
    // outputs are compared bit for bit, and a tolerance is refused before any comparison; a
    // measured kernel, or one that declares nothing, takes one.
    let uniform = params(3.0, 4);
    let given = [
        (0, 0, Data::Bytes(&uniform)),
        (0, 1, Data::F32(&[0.0, 0.5, 1.0, 1.5])),
        (0, 2, Data::Zeroed(16)),
    ];
    let expected = [1.0, 2.5, 4.0, 5.5];
    let ulp = Tolerance::ulps(1, "a unit").expect("a tolerance");
    for (declared, refused) in [
        ("// tier: exact\n", true),
        ("// tier: measured\n", false),
        ("// tier: not-guaranteed\n", false),
        ("", false),
    ] {
        let outputs = kernel(&format!("{declared}{ADD}"))
            .run(&given, Workgroups(1, 1, 1))
            .expect("a run");
        assert_eq!(
            outputs.check(0, 2, Values::F32(&expected), &ulp, None),
            if refused {
                Err(at(
                    0,
                    2,
                    Mismatch::BadTolerance(
                        "a tolerance for values proven exact, compared bit for bit: put by the \
                         test, or computed from such values by kernels whose shaders all \
                         declare that tier"
                            .to_owned(),
                    ),
                ))
            } else {
                Ok(())
            },
            "{declared:?}"
        );
        assert_eq!(
            outputs.check(0, 2, Values::F32(&expected), &Tolerance::Exact, None),
            Ok(()),
            "{declared:?}: bit for bit"
        );
    }
}

#[test]
fn refuses_a_kernel_whose_tier_is_malformed() {
    // Finding T5 of the review of the WGSL proof suite's proof tier (#46 step 46): the refusal
    // asserted whole, its message included, as the validation gives it.
    let source = format!("// tier: exactly\n{ADD}");
    assert_eq!(
        Kernel::new(gpu(), &source, "main")
            .map(|_| ())
            .map_err(|refused| refused.to_string()),
        Err(
            "invalid shader: 1:1: tier: \"// tier: exactly\" declares no tier: write one line of \
             \"// tier: exact\", \"// tier: measured\" or \"// tier: not-guaranteed\" in the \
             comments that open the file"
                .to_owned()
        ),
        "the tier's refusal, whole"
    );
}

#[test]
fn compiles_a_mixed_kernel_on_the_sum_of_its_constructs_levels() {
    // #46 step 35: a kernel nesting an expression and a chain of `else if` in braces is given
    // the levels of all of them added, never the largest alone (the margins of the mixes
    // measured, each way: `STACK_PER_LEVEL`'s doc and the depth tests that derive them);
    // within the bracket nesting Metal's compiler takes.
    let links = (1..=8_u32)
        .map(|index| format!(" else if x == {index}u {{ x = 2u; }}"))
        .collect::<Vec<_>>()
        .concat();
    let source = format!(
        "@group(0) @binding(0) var<storage, read_write> o: array<u32>;\n\
         @compute @workgroup_size(1) fn main() {{ var x = o[1]; {} x = x{}; \
         if x == 0u {{ x = 1u; }}{links} {} o[0] = x; }}\n",
        "{".repeat(32),
        " * x".repeat(32),
        "}".repeat(32)
    );
    assert_eq!(
        crate::validation::scanned(&source, crate::Depth::DEFAULT, crate::Breadth::DEFAULT)
            .map(|stack| stack.0),
        Ok(136),
        "32 operators, 8 links of four levels, 34 braces (the body's and the else-if blocks' \
         with the 32) of two levels each, and 4 declarations, added"
    );
    assert!(
        Kernel::new(gpu(), &source, "main").is_ok(),
        "compiled on that stack"
    );
}

/// The stack the test below gives naga's thread in its child, in bytes: set by the child
/// before it starts the kernel.
static UNDER: AtomicU64 = AtomicU64::new(0);

/// Starts naga's thread on [`UNDER`]'s stack, whatever the source reaches: the seam through
/// which the test below gives a kernel less than its measured need.
fn spawned_under<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    builder: std::thread::Builder,
    work: &'scope mut (dyn FnMut() + Send),
) -> std::io::Result<std::thread::ScopedJoinHandle<'scope, ()>> {
    let bytes = usize::try_from(UNDER.load(Ordering::SeqCst)).unwrap_or(usize::MAX);
    builder.stack_size(bytes).spawn_scoped(scope, work)
}

/// The variable that makes the test below the child doing one of its two runs.
const STACK_CHILD: &str = "WGSL_TEST_STACK_CHILD";

#[test]
fn holds_a_planted_kernel_on_its_stack_and_overflows_under_its_measured_need() {
    // #46 step 35's failing version (finding C9 of the deep review of the WGSL proof suite's tier
    // and stack sizing (#46 steps 35 and 46)): a kernel of one expression of 250 operators, under
    // Metal's bracket nesting of 256, compiles on the stack its levels give it, and on 90% of the
    // stack the record measured for it (a level of an expression and the most at depth 0, read from
    // `MEASURED`, so that a measurement the record takes resizes it; finding C4b-43 of the fourth
    // deep review of the WGSL proof suite) naga's thread overflows: the need is real, and the
    // bound, at least twice it a construct, is not loose past what the record says. Each run in a
    // child of its own, since an overflow aborts the process.
    let levels = 250_u64;
    let source = format!(
        "@group(0) @binding(0) var<storage, read_write> o: array<u32>;\n\
         @compute @workgroup_size(1) fn main() {{ var x = o[0]; x = x{}; o[0] = x; }}\n",
        " * x".repeat(250)
    );
    match std::env::var(STACK_CHILD).as_deref() {
        Ok("bound") => {
            assert!(
                Kernel::new(gpu(), &source, "main").is_ok(),
                "compiled on its bound"
            );
            return;
        }
        Ok("under") => {
            let [(level, expression), .., (fixed, depth_0)] = crate::tests::MEASURED;
            assert_eq!(
                (level, fixed),
                ("expression", "depth 0"),
                "the record's ends"
            );
            UNDER.store((expression * levels + depth_0) * 9 / 10, Ordering::SeqCst);
            drop(Kernel::new_spawned(gpu(), &source, "main", spawned_under));
            return;
        }
        _ => {}
    }
    let child = |run: &str| {
        let output = std::process::Command::new(std::env::current_exe().expect("the test program"))
            .args([
                "run::tests::holds_a_planted_kernel_on_its_stack_and_overflows_under_its_measured_need",
                "--exact",
                "--test-threads=1",
            ])
            .env(STACK_CHILD, run)
            .output()
            .expect("the child runs");
        // The child ran this test, not none: a renamed test would leave it running nothing and
        // passing (the light review of the fixes of the fourth deep review of the WGSL proof suite,
        // a sibling of `tests/depth.rs`'s).
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            said.contains("\nrunning 1 test\n"),
            "the {run} child ran no test of this name: {said:?}"
        );
        output
    };
    let bound = child("bound");
    assert!(
        bound.status.success(),
        "on its bound: {}",
        String::from_utf8_lossy(&bound.stderr)
    );
    // The record was measured on an Apple M2 Pro through Metal, in a debug build: the run
    // under it holds there only, in the debug builds the checks test in (no check tests a
    // release build, which needs less, as the light review of the fixes of the fourth deep
    // review of the WGSL proof suite found); on Linux and Windows, #46 step 48
    // measures it.
    if gpu().adapter().ends_with("(metal)") && cfg!(target_arch = "aarch64") {
        let under = child("under");
        let said = String::from_utf8_lossy(&under.stderr);
        assert!(!under.status.success(), "under its need: {said}");
        assert!(
            said.contains("thread 'wgsl-test naga'") && said.contains("has overflowed its stack"),
            "a stack overflow of naga's thread, not another failure: {said}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt as _;
            assert_eq!(under.status.signal(), Some(6_i32), "aborted (SIGABRT)");
        }
    }
}
