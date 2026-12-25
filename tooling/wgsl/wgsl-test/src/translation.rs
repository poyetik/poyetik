//! A kernel's HLSL text, as DirectX 12's backend writes it, counted under a budget.
//!
//! DirectX 12's backend (wgpu-hal 30.0.2) translates a kernel to HLSL with naga's writer, into
//! one `String` held whole before its compiler reads it, and naga 30.0.2's writer makes the text
//! of some sources grow toward the cube of their size: a chain of named constants of nested
//! arrays, each constant's initializer written whole at every use (the WGSL tools workspace's
//! README, "Measurements"). So [`Kernel::new`](crate::Kernel::new) writes the text once, on every
//! backend, into a sink that keeps none of it and stops past [`HLSL_BUDGET`] ([`passes`]), and
//! refuses a source past it before any backend compiles it, so that one set of sources is
//! accepted everywhere. The count is naga's writer itself, given the options wgpu-hal gives it
//! ([`options`]), never a model of it.

use core::fmt;

use naga::back::hlsl;
use naga::valid::ModuleInfo;
use naga::{Module, ShaderStage};

use crate::layout::{Access, Binding};

#[cfg(test)]
#[path = "translation_tests.rs"]
mod tests;

/// The most bytes of HLSL text a kernel's source may translate to, on every backend
/// ([`passes`]): 512 MiB, derived from memory, since the text is held whole in one allocation
/// (wgpu-hal's `String`) before FXC reads it, and measured on WARP only. The largest text
/// measured to compile there is the corpus's inferred types at its limit, 369,116,934 bytes:
/// FXC compiled it on GitHub's Windows runner and it ran, in 13 min 58 s (CI run 51688106048,
/// the WGSL tools workspace's README, "Measurements"); the budget is that text rounded up to a
/// power of two, a margin of 1.45. A text within the budget likely asks for no larger
/// allocation than the one measured, inferred, not measured: Rust's `String` grows to the
/// larger of twice its capacity and what a write asks, so a text built in small writes reaches
/// a power of two, 512 MiB for the measured one. FXC's own memory is not what it bounds either:
/// FXC may refuse a text within it for want of memory (`X3093`). FXC's time is not what it bounds: in the FXC probe's run
/// (CI run 51702603251) it did not follow the bytes. The corpus's constants, whose text passes
/// 2 GiB (measured by that run, which counted up to 2 GiB) and is about 11.6 GiB
/// (extrapolated from 16 to 256 constants), stay refused
/// (`compiles_each_construct_at_its_limit_as_its_backend_does`).
pub(crate) const HLSL_BUDGET: u64 = 536_870_912;

/// Whether the HLSL text DirectX 12's backend writes for the compute entry point `entry` of a
/// validated `module`, which binds `bindings` on a device of `limits` ([`written`]), passes
/// `budget` bytes: naga's writer, stopped by a sink at the first write past it
/// ([`Counting`]), so that the work and the memory stay within the budget whatever the text's
/// size.
///
/// A text the writer could not finish for another reason (naga's refusal of the overrides
/// or of the translation) does not pass: it is no text DirectX 12's backend compiles either,
/// since its own writer stops at the same refusal, and every other backend is left to judge
/// the source as before.
pub(crate) fn passes(
    module: &Module,
    info: &ModuleInfo,
    entry: &str,
    bindings: &[Binding],
    limits: &wgpu::Limits,
    budget: u64,
) -> bool {
    let mut sink = counting(budget);
    drop(written(module, info, entry, bindings, limits, &mut sink));
    sink.passed()
}

/// Writes into `out` the HLSL text wgpu-hal 30.0.2's DirectX 12 backend writes for the compute
/// entry point `entry` of a validated `module`, which binds `bindings` on a device of `limits`:
/// the module naga's `process_overrides` makes for that entry point with no pipeline constant
/// (wgpu's default compilation options set none), as `load_shader` makes it
/// (`dx12/device.rs`), then naga's writer with [`options`] and that entry point alone.
///
/// # Errors
///
/// Returns naga's refusal, in its words: of the overrides (one with no default value), or of
/// the translation, a write `out` refused included.
pub(crate) fn written(
    module: &Module,
    info: &ModuleInfo,
    entry: &str,
    bindings: &[Binding],
    limits: &wgpu::Limits,
    out: &mut dyn fmt::Write,
) -> Result<(), String> {
    let (module, info) = naga::back::pipeline_constants::process_overrides(
        module,
        info,
        Some((ShaderStage::Compute, entry)),
        &naga::back::PipelineConstants::default(),
    )
    .map_err(|refused| refused.to_string())?;
    let given = options(bindings, limits);
    let pipeline = hlsl::PipelineOptions {
        entry_point: Some((ShaderStage::Compute, entry.to_owned())),
    };
    hlsl::Writer::new(out, &given, &pipeline)
        .write(&module, &info, None)
        .map(drop)
        .map_err(|refused| refused.to_string())
}

/// The options wgpu-hal 30.0.2's DirectX 12 backend gives naga's HLSL writer for a compute
/// kernel binding `bindings` (in group then binding order, as [`crate::layout`] reads them) on
/// a device of `limits`, compiled with FXC: the `naga_options` its pipeline layout stores
/// (`dx12/device.rs`, `create_pipeline_layout`), which `load_shader` keeps, since
/// [`Kernel::new`](crate::Kernel::new) keeps wgpu's runtime checks and its zeroing of workgroup
/// memory. Every field is written out, so that a field naga adds does not compile until it is
/// read in wgpu-hal. The copy is held by review against wgpu-hal 30.0.2's source, and its
/// registers by `writes_the_registers_wgpu_hal_gives_each_binding` at literals; that the text
/// is wgpu-hal's own is to be compared on Windows. The fields a kernel changes:
/// - `binding_map`: the layout wgpu derives from the shader binds every group in space 0, each
///   kind of buffer counted apart across the groups, in group then binding order: a uniform
///   at the next `b` register, a storage buffer only read at the next `t`, one written at the
///   next `u`;
/// - `special_constants_binding`: wgpu-core asks for its special constants in every layout,
///   at the `b` register after the uniforms;
/// - `shader_model`: 5.1, wgpu-hal's under FXC (`dx12/adapter.rs`), with no
///   `force_shader_model`, which [`crate::Gpu::open`] sets none of;
/// - `task_dispatch_limits`: the device's mesh limits, read for task shaders only.
pub(crate) fn options(bindings: &[Binding], limits: &wgpu::Limits) -> hlsl::Options {
    let target = |register| hlsl::BindTarget {
        space: 0_u8,
        register,
        binding_array_size: None,
        dynamic_storage_buffer_offsets_index: None,
        restrict_indexing: false,
    };
    let mut binding_map = hlsl::BindingMap::new();
    let (mut uniforms, mut reads, mut writes) = (0_u32, 0_u32, 0_u32);
    for binding in bindings {
        let next = match binding.access() {
            Access::Uniform => &mut uniforms,
            Access::Read => &mut reads,
            Access::ReadWrite => &mut writes,
        };
        let _ = binding_map.insert(
            naga::ResourceBinding {
                group: binding.group(),
                binding: binding.binding(),
            },
            target(*next),
        );
        *next = next.saturating_add(1);
    }
    hlsl::Options {
        shader_model: hlsl::ShaderModel::V5_1,
        binding_map,
        fake_missing_bindings: false,
        special_constants_binding: Some(target(uniforms)),
        immediates_target: None,
        dynamic_storage_buffer_offsets_targets: hlsl::DynamicStorageBufferOffsetsTargets::new(),
        zero_initialize_workgroup_memory: true,
        restrict_indexing: true,
        sampler_heap_target: hlsl::SamplerHeapBindTargets {
            standard_samplers: target(0_u32),
            comparison_samplers: target(2_048_u32),
        },
        sampler_buffer_binding_map: hlsl::SamplerIndexBufferBindingMap::new(),
        external_texture_binding_map: hlsl::ExternalTextureBindingMap::new(),
        force_loop_bounding: true,
        task_dispatch_limits: Some(naga::back::TaskDispatchLimits {
            max_mesh_workgroups_per_dim: limits.max_mesh_workgroups_per_dimension,
            max_mesh_workgroups_total: limits.max_mesh_workgroup_total_count,
        }),
        mesh_shader_primitive_indices_clamp: true,
        ray_query_initialization_tracking: true,
    }
}

/// A sink of naga's HLSL writer that keeps none of the text: it counts its bytes, and refuses
/// (`fmt::Error`) the first write that would take them past `budget`, and every write after
/// it, an empty one included, which stops the writer there. So a text larger than memory is
/// known only as larger than the budget, never written whole, and never counted short as if it
/// were whole (`passed`).
pub(crate) struct Counting {
    /// The bytes written, at most `budget`.
    bytes: u64,
    /// The most bytes it takes.
    budget: u64,
    /// Whether a write was refused for passing `budget`.
    passed: bool,
}

/// A sink that takes at most `budget` bytes ([`Counting`]), none written yet.
pub(crate) const fn counting(budget: u64) -> Counting {
    Counting {
        bytes: 0,
        budget,
        passed: false,
    }
}

impl Counting {
    /// Whether a write was refused for passing the budget, so that what was written is a cut
    /// text: what [`passes`] reads.
    pub(crate) const fn passed(&self) -> bool {
        self.passed
    }
}

impl fmt::Write for Counting {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let total = u64::try_from(text.len())
            .ok()
            .and_then(|bytes| self.bytes.checked_add(bytes))
            .filter(|&sum| sum <= self.budget && !self.passed);
        self.passed = total.is_none();
        self.bytes = total.unwrap_or(self.bytes);
        total.map(drop).ok_or(fmt::Error)
    }
}
