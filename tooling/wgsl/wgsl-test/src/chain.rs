//! Kernels chained on buffers that stay on the GPU: buffers made once ([`Buffers`]), bound
//! to each kernel that uses them ([`Bound`]), then several steps ([`Step`]: passes and
//! copies) encoded into one submission, as a renderer chains its passes, with no copy back
//! to the processor between them; any buffer read back or rewritten between submissions.
//!
//! Every check of a one-dispatch run applies to each binding (its size, its scalar, one
//! buffer for it, no buffer where the shader binds none, no more bytes than the device
//! binds), and a buffer a pass writes is never bound twice in it, as WebGPU requires
//! ("Encoder bind groups alias a writable resource"): all before anything reaches the GPU.
//! What a buffer holds changes with what runs, in the order it runs, never with what is
//! bound: so the scalar of each binding is checked again at each dispatch, against what its
//! buffer holds when its pass starts.

use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

use super::{Data, Gpu, Kernel, RunError, Workgroups, misfit, one_for};
use crate::compare::{Inputs, MIXED, Mismatch, Place, Tolerance, Values, comparing};
use crate::layout::{Access, Binding, Scalar};
use crate::tier::Tier;
use crate::validation::UNRUN;

#[cfg(test)]
#[path = "chain_tests.rs"]
mod tests;

/// The next owner given to a set of buffers, so that an id or a binding made by one set is
/// refused by another.
static OWNERS: AtomicU64 = AtomicU64::new(0);

/// The usages of every buffer: bound as storage or uniform, written, copied, read back.
const USAGES: wgpu::BufferUsages = wgpu::BufferUsages::STORAGE
    .union(wgpu::BufferUsages::UNIFORM)
    .union(wgpu::BufferUsages::COPY_SRC)
    .union(wgpu::BufferUsages::COPY_DST);

/// What the values of a buffer are made of, as far as the harness knows: what was last put
/// in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Not known: bytes or zeros written, or nothing a binding writes.
    Unknown,
    /// Values of this scalar the test gave: every binding of a pass that runs over them must
    /// declare that scalar, so that values given as `f32` are never read as `u32` by mistake.
    Given(Scalar),
    /// Values of this scalar a kernel may have written, through a binding that declares it:
    /// read back as such, but free to be bound as another scalar, as WebGPU allows.
    Written(Scalar),
    /// What a kernel may have written through a binding of mixed members or of a layout with
    /// padding: read back as bytes only.
    Mixed,
}

impl Kind {
    /// The kind of `data` put in a buffer: its scalar if it holds values, else unknown.
    const fn of(data: Data<'_>) -> Self {
        match data.scalar() {
            Some(scalar) => Self::Given(scalar),
            None => Self::Unknown,
        }
    }

    /// What a buffer holds once a pass that may write it through `binding` has run: values of
    /// the binding's scalar, or bytes only.
    const fn written(binding: &Binding) -> Self {
        match binding.scalar() {
            Some(scalar) => Self::Written(scalar),
            None => Self::Mixed,
        }
    }

    /// The scalar a buffer of this kind must be bound as, none for any.
    const fn given(self) -> Option<Scalar> {
        match self {
            Self::Given(scalar) => Some(scalar),
            Self::Unknown | Self::Written(_) | Self::Mixed => None,
        }
    }
}

/// One buffer of a set, as its id names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferId {
    /// The set that made it.
    owner: u64,
    /// Its place in the set.
    index: usize,
}

impl BufferId {
    /// Its place in the set, which a check's mismatch names ([`crate::compare::Place`]).
    pub(crate) const fn index(self) -> usize {
        self.index
    }
}

/// Buffers on one device that several kernels share, each kept until the set is dropped.
#[derive(Debug)]
pub struct Buffers<'gpu> {
    /// The device they live on.
    gpu: &'gpu Gpu,
    /// This set, for its ids and bindings.
    owner: u64,
    /// Each buffer, what its values are made of, and what may be said of them
    /// ([`proofs_after`]): exact for values the test put there, none once a kernel that
    /// declares no tier wrote them; by index, so that a buffer and its proof are one place.
    held: Vec<(wgpu::Buffer, Kind, Option<Tier>)>,
}

/// A kernel bound to buffers of one set, ready to be a pass of [`Buffers::dispatch`].
#[derive(Debug)]
pub struct Bound {
    /// The set of the buffers.
    owner: u64,
    /// The kernel's pipeline.
    pipeline: wgpu::ComputePipeline,
    /// The tier the kernel's shader declares, none if it declares none.
    tier: Option<Tier>,
    /// The bind group of each group from 0 to the last the kernel uses.
    groups: Vec<(u32, wgpu::BindGroup)>,
    /// Each binding and the place of its buffer in the set.
    slots: Vec<(Binding, usize)>,
}

/// One step of a submission.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum Step<'bound> {
    /// A pass: a bound kernel dispatched over workgroups.
    Pass(&'bound Bound, Workgroups),
    /// A copy of every byte of a buffer onto another of the same size.
    Copy {
        /// The buffer copied.
        from: BufferId,
        /// The buffer written.
        to: BufferId,
    },
}

impl<'gpu> Buffers<'gpu> {
    /// An empty set of buffers on `gpu`.
    #[must_use]
    pub fn new(gpu: &'gpu Gpu) -> Self {
        Self {
            gpu,
            owner: OWNERS.fetch_add(1, Ordering::Relaxed),
            held: Vec::new(),
        }
    }

    /// What may be said of the values of the buffer `id` names ([`proofs_after`]), none for
    /// an id of another set.
    pub(super) fn proof(&self, id: BufferId) -> Option<Tier> {
        self.held
            .get(id.index)
            .filter(|_| id.owner == self.owner)
            .and_then(|&(_, _, proof)| proof)
    }

    /// The buffer `id` names and its kind.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::BadBuffer`] when `id` was made by another set.
    fn held(&self, id: BufferId) -> Result<(&wgpu::Buffer, Kind), RunError> {
        self.held
            .get(id.index)
            .filter(|_| id.owner == self.owner)
            .map(|(buffer, kind, _)| (buffer, *kind))
            .ok_or_else(foreign)
    }

    /// Adds a buffer holding `data`: its values, or zeros.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::BadBuffer`] when its bytes are not whole 4-byte words,
    /// [`RunError::BufferTooLarge`] when they exceed the largest buffer the device makes, and
    /// [`RunError::Device`] when the device refuses it.
    /// And, as every call on the device, [`RunError::Abandoned`], doing nothing, once a wait
    /// for it gave up or a turn at its queue did not come, and [`RunError::Lost`] once it is lost.
    pub fn add(&mut self, data: Data<'_>) -> Result<BufferId, RunError> {
        let bytes = data.len();
        let most = self.gpu.limits.max_buffer_size;
        if bytes.checked_rem(4) != Some(0) {
            return Err(RunError::BadBuffer(format!(
                "{bytes} bytes: a buffer holds whole 4-byte words"
            )));
        }
        if bytes > most {
            return Err(RunError::BufferTooLarge {
                adapter: self.gpu.adapter.clone(),
                bytes,
                limit: most,
            });
        }
        let gpu = self.gpu;
        // Replaced by the buffer, as the work `scoped` runs stores it.
        let mut created = Err(gpu.refused(UNRUN.to_owned()));
        let mut turned = Ok(());
        gpu.scoped(&mut || {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: bytes,
                usage: USAGES,
                mapped_at_creation: false,
            });
            if let Some(values) = data.bytes() {
                turned = gpu.queue.write(&buffer, &values);
            }
            created = Ok(buffer);
        })?;
        turned.map_err(|unfinished| gpu.unfinished(unfinished))?;
        let id = BufferId {
            owner: self.owner,
            index: self.held.len(),
        };
        self.held
            .push((created?, Kind::of(data), Some(Tier::Exact)));
        Ok(id)
    }

    /// Writes `data` over the whole buffer `id`, before the next submission: its values, or
    /// zeros.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::BadBuffer`] when `id` was made by another set or when `data` does
    /// not hold the buffer's bytes exactly, and [`RunError::Device`] when the device refuses
    /// the write.
    /// And, as every call on the device, [`RunError::Abandoned`], doing nothing, once a wait
    /// for it gave up or a turn at its queue did not come, and [`RunError::Lost`] once it is lost.
    pub fn write(&mut self, id: BufferId, data: Data<'_>) -> Result<(), RunError> {
        let gpu = self.gpu;
        let owner = self.owner;
        let (buffer, kind, proof) = self
            .held
            .get_mut(id.index)
            .filter(|_| id.owner == owner)
            .ok_or_else(foreign)?;
        let size = buffer.size();
        if data.len() != size {
            return Err(RunError::BadBuffer(format!(
                "{} bytes written to buffer {} of its set, of {size}",
                data.len(),
                id.index
            )));
        }
        let mut turned = Ok(());
        gpu.scoped(&mut || {
            if let Some(values) = data.bytes() {
                turned = gpu.queue.write(buffer, &values);
            } else {
                let mut encoder = gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                encoder.clear_buffer(buffer, 0, None);
                turned = gpu.queue.submit(encoder.finish()).map(drop);
            }
        })?;
        turned.map_err(|unfinished| gpu.unfinished(unfinished))?;
        *kind = Kind::of(data);
        *proof = Some(Tier::Exact);
        Ok(())
    }

    /// Binds `kernel` to buffers of this set: `given` holds one buffer for each of its
    /// bindings, by group and binding. Each is checked against what its buffer holds now; none
    /// of it changes until a pass runs ([`Buffers::dispatch`], which checks the scalars again).
    ///
    /// # Errors
    ///
    /// Returns [`RunError::BadBuffer`] when the kernel was made on another device or a
    /// buffer by another set, [`RunError::BadLayout`] when a buffer names no binding of the
    /// shader, when a binding has none or several, when one does not fit its binding (its
    /// scalar or its size), or when a buffer the kernel writes is bound twice,
    /// [`RunError::TooLarge`] when one is larger than the device binds there, and
    /// [`RunError::Device`] when the device refuses the bind groups.
    /// And, as every call on the device, [`RunError::Abandoned`], doing nothing, once a wait
    /// for it gave up or a turn at its queue did not come, and [`RunError::Lost`] once it is lost.
    pub fn bind(
        &self,
        kernel: &Kernel<'_>,
        given: &[(u32, u32, BufferId)],
    ) -> Result<Bound, RunError> {
        if !ptr::eq(kernel.gpu, self.gpu) {
            return Err(RunError::BadBuffer(
                "a kernel of another device than the buffers'".to_owned(),
            ));
        }
        kernel.unknown(&mut given.iter().map(|(group, binding, _)| (*group, *binding)))?;
        // Each binding with the buffer given for it.
        let mut placed: Vec<(&Binding, BufferId, &wgpu::Buffer)> = Vec::new();
        for binding in kernel.bindings() {
            let id = *one_for(binding, given)?;
            let (buffer, kind) = self.held(id)?;
            kernel.fits(binding, buffer.size(), kind.given())?;
            if let Some((earlier, _, _)) = placed.iter().find(|(earlier, other, _)| {
                *other == id
                    && (earlier.access() == Access::ReadWrite
                        || binding.access() == Access::ReadWrite)
            }) {
                return Err(RunError::BadLayout {
                    group: binding.group(),
                    binding: binding.binding(),
                    why: format!(
                        "its buffer is also bound at group {} binding {}, and the kernel writes one of them",
                        earlier.group(),
                        earlier.binding()
                    ),
                });
            }
            placed.push((binding, id, buffer));
        }
        let buffers: Vec<&wgpu::Buffer> = placed.iter().map(|(_, _, buffer)| *buffer).collect();
        let gpu = self.gpu;
        let mut groups = Vec::new();
        gpu.scoped(&mut || groups = kernel.groups(&buffers))?;
        Ok(Bound {
            owner: self.owner,
            pipeline: kernel.pipeline.clone(),
            tier: kernel.tier,
            groups,
            slots: placed
                .iter()
                .map(|(binding, id, _)| (**binding, id.index))
                .collect(),
        })
    }

    /// Encodes `steps` in order into one submission, and submits it. From then on, a buffer a
    /// pass may write holds values of the scalar its binding declares (bytes only where it
    /// declares none), and a buffer a copy writes holds what its source held, each step after
    /// the ones before it.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::BadBuffer`] when a pass was bound to another set, a buffer copied
    /// was made by another set, a buffer is copied onto itself or onto one of another size,
    /// [`RunError::BadLayout`] when a buffer holds, as a pass starts, values the test gave of
    /// another scalar than the pass's binding declares (rewritten since it was bound, or
    /// brought by a copy), [`RunError::TooManyWorkgroups`] when a pass asks more workgroups in
    /// a dimension than the device dispatches (these three checked before anything is
    /// encoded), and [`RunError::Device`] when the device refuses the submission.
    /// And, as every call on the device, [`RunError::Abandoned`], doing nothing, once a wait
    /// for it gave up or a turn at its queue did not come, and [`RunError::Lost`] once it is lost.
    pub fn dispatch(&mut self, steps: &[Step<'_>]) -> Result<(), RunError> {
        let mut ready = Vec::with_capacity(steps.len());
        let mut effects = Vec::with_capacity(steps.len());
        for step in steps {
            ready.push(match *step {
                Step::Pass(bound, workgroups) => {
                    if bound.owner != self.owner {
                        return Err(RunError::BadBuffer(
                            "a kernel bound to other buffers".to_owned(),
                        ));
                    }
                    self.gpu.dispatchable(workgroups)?;
                    effects.push(Effect::Pass(&bound.slots, bound.tier));
                    Encoded::Pass(bound, workgroups)
                }
                Step::Copy { from, to } => {
                    let (source, _) = self.held(from)?;
                    let (target, _) = self.held(to)?;
                    if from == to {
                        return Err(RunError::BadBuffer(format!(
                            "buffer {} of its set copied onto itself",
                            from.index
                        )));
                    }
                    if source.size() != target.size() {
                        return Err(RunError::BadBuffer(format!(
                            "buffer {} of its set, of {} bytes, copied onto buffer {}, of {}",
                            from.index,
                            source.size(),
                            to.index,
                            target.size()
                        )));
                    }
                    effects.push(Effect::Copy {
                        from: from.index,
                        to: to.index,
                    });
                    Encoded::Copy(source, target)
                }
            });
        }
        let (held_kinds, held_proofs): (Vec<Kind>, Vec<Option<Tier>>) = self
            .held
            .iter()
            .map(|&(_, kind, proof)| (kind, proof))
            .unzip();
        let kinds = kinds_after(held_kinds, &effects)?;
        let proofs = proofs_after(held_proofs, &effects)?;
        let gpu = self.gpu;
        let mut turned = Ok(());
        gpu.scoped(&mut || {
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            for step in &ready {
                match *step {
                    Encoded::Pass(bound, workgroups) => {
                        let mut pass =
                            encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                        pass.set_pipeline(&bound.pipeline);
                        for (group, bind_group) in &bound.groups {
                            pass.set_bind_group(*group, bind_group, &[]);
                        }
                        pass.dispatch_workgroups(workgroups.0, workgroups.1, workgroups.2);
                    }
                    Encoded::Copy(source, target) => {
                        encoder.copy_buffer_to_buffer(source, 0, target, 0, source.size());
                    }
                }
            }
            turned = gpu.queue.submit(encoder.finish()).map(drop);
        })?;
        turned.map_err(|unfinished| gpu.unfinished(unfinished))?;
        drop(ready);
        for ((_, kind, proof), (after, proven)) in
            self.held.iter_mut().zip(kinds.into_iter().zip(proofs))
        {
            *kind = after;
            *proof = proven;
        }
        Ok(())
    }

    /// The bytes of each buffer of `ids`, read back after every submission so far.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::BadBuffer`] when an id was made by another set, and what
    /// [`Gpu::read`] returns.
    pub(crate) fn read(&self, ids: &[BufferId]) -> Result<Vec<Vec<u8>>, RunError> {
        let sources = ids
            .iter()
            .map(|id| self.held(*id).map(|(buffer, _)| buffer))
            .collect::<Result<Vec<_>, _>>()?;
        self.gpu.read(&sources)
    }

    /// The bytes of the buffer `id`, read back after every submission so far.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::BadBuffer`] when `id` was made by another set,
    /// [`RunError::Device`] when the device refuses the copy, and [`RunError::ReadBack`]
    /// when it cannot be read back.
    /// And, as every call on the device, [`RunError::Abandoned`], doing nothing, once a wait
    /// for it gave up or a turn at its queue did not come, [`RunError::Lost`] once it is lost, and [`RunError::TimedOut`] when the
    /// GPU has not finished within the wait
    /// ([`Gpu::waiting_at_most`](crate::Gpu::waiting_at_most)).
    pub fn bytes(&self, id: BufferId) -> Result<Vec<u8>, RunError> {
        self.read(&[id]).map(|read| read.concat())
    }

    /// Compares the buffer `id`, read back after every submission so far, with the
    /// reference `expected`, within `tolerance`, as [`Outputs::check`](crate::Outputs::check)
    /// does: read as the scalar its writes and bindings made it, raw bytes comparing with any
    /// buffer.
    ///
    /// # Errors
    ///
    /// Returns [`Mismatch::Unread`] when the buffer cannot be read back (or was made by
    /// another set), and otherwise, as [`Mismatch::In`] naming the buffer
    /// ([`Place::Buffer`]): [`Mismatch::BadTolerance`] for a tolerance other
    /// than exact on values proven [`Tier::Exact`] (put by the test, or
    /// computed from such values by kernels whose shaders all declare that tier),
    /// [`Mismatch::Kinds`] when the reference is not of the buffer's
    /// scalar, or what [`compare`](crate::compare()) returns, a difference naming the
    /// adapter.
    /// The buffer cannot be read back as [`Buffers::bytes`] says: [`RunError::Abandoned`],
    /// [`RunError::Lost`] and [`RunError::TimedOut`] among the reasons [`Mismatch::Unread`]
    /// carries.
    pub fn check(
        &self,
        id: BufferId,
        expected: Values<'_>,
        tolerance: &Tolerance,
        inputs: Option<Inputs<'_>>,
    ) -> Result<(), Mismatch> {
        let (_, kind) = self.held(id).map_err(Mismatch::Unread)?;
        let bytes = self.bytes(id).map_err(Mismatch::Unread)?;
        checked(
            &bytes,
            self.proof(id),
            kind,
            expected,
            tolerance,
            inputs,
            &self.gpu.adapter,
        )
        .map_err(|mismatch| Mismatch::In {
            place: Place::Buffer(id),
            mismatch: Box::new(mismatch),
        })
    }
}

/// A step checked, its buffers found.
#[derive(Debug, Clone, Copy)]
enum Encoded<'step> {
    /// A pass.
    Pass(&'step Bound, Workgroups),
    /// A copy of the first buffer onto the second.
    Copy(&'step wgpu::Buffer, &'step wgpu::Buffer),
}

/// What a step does to what the buffers of its set hold, each buffer by its place in the set.
#[derive(Debug, Clone, Copy)]
enum Effect<'step> {
    /// A pass, over the buffer of each binding, of a kernel of that tier (none if its shader
    /// declares none).
    Pass(&'step [(Binding, usize)], Option<Tier>),
    /// A copy.
    Copy {
        /// The buffer copied.
        from: usize,
        /// The buffer written.
        to: usize,
    },
}

/// What buffers that hold `kinds` hold once `effects` have run in order. A buffer is bound
/// once in a pass that writes it ([`Buffers::bind`] refuses another binding of it), so the
/// order of a pass's bindings changes nothing.
///
/// # Errors
///
/// Returns [`RunError::BadLayout`] for the first binding of a pass over values the test gave
/// of another scalar than it declares, and [`RunError::BadBuffer`] for a place that is none
/// of `kinds`: never reached from [`Buffers::dispatch`], whose steps are checked against the
/// set first, but kept so that indexing `kinds` never panics.
fn kinds_after(mut kinds: Vec<Kind>, effects: &[Effect<'_>]) -> Result<Vec<Kind>, RunError> {
    for effect in effects {
        match *effect {
            Effect::Pass(slots, _) => {
                for (binding, place) in slots {
                    let kind = kinds.get_mut(*place).ok_or_else(foreign)?;
                    binding
                        .refuses_scalar(kind.given())
                        .map_or(Ok(()), |why| Err(misfit(binding, why)))?;
                    if binding.access() == Access::ReadWrite {
                        *kind = Kind::written(binding);
                    }
                }
            }
            Effect::Copy { from, to } => {
                let carried = *kinds.get(from).ok_or_else(foreign)?;
                *kinds.get_mut(to).ok_or_else(foreign)? = carried;
            }
        }
    }
    Ok(kinds)
}

/// What may be said of the values of buffers proven `proofs` once `effects` have run in
/// order: a pass writes, through each binding it may write, what may be said of its kernel
/// and of every buffer it binds, the weakest ([`Tier::of_values`]), as its results are
/// computed from them; a copy carries its source's.
///
/// # Errors
///
/// Returns [`RunError::BadBuffer`] for a place that is none of `proofs`: never reached from
/// [`Buffers::dispatch`], whose steps are checked against the set first, but kept so that
/// indexing `proofs` never panics.
fn proofs_after(
    mut proofs: Vec<Option<Tier>>,
    effects: &[Effect<'_>],
) -> Result<Vec<Option<Tier>>, RunError> {
    for effect in effects {
        match *effect {
            Effect::Pass(slots, tier) => {
                let mut proof = tier;
                for (_, place) in slots {
                    proof = Tier::of_values(proof, *proofs.get(*place).ok_or_else(foreign)?);
                }
                for (binding, place) in slots {
                    if binding.access() == Access::ReadWrite {
                        *proofs.get_mut(*place).ok_or_else(foreign)? = proof;
                    }
                }
            }
            Effect::Copy { from, to } => {
                let carried = *proofs.get(from).ok_or_else(foreign)?;
                *proofs.get_mut(to).ok_or_else(foreign)? = carried;
            }
        }
    }
    Ok(proofs)
}

/// The refusal of a buffer made by another set.
fn foreign() -> RunError {
    RunError::BadBuffer("a buffer of another set of buffers".to_owned())
}

/// Compares `bytes`, values of `kind` of which `proof` may be said, with the reference
/// `expected` within `tolerance`, read as the reference's kind where the bytes' own is not
/// known, a difference naming `adapter`.
///
/// # Errors
///
/// Returns [`Mismatch::BadTolerance`] for a tolerance other than exact on values proven
/// [`Tier::Exact`], [`Mismatch::Kinds`] when the reference is not of the bytes' scalar (raw bytes
/// compare with any, and are the only reference of mixed members), and otherwise what
/// [`compare`](crate::compare()) returns.
pub(super) fn checked(
    bytes: &[u8],
    proof: Option<Tier>,
    kind: Kind,
    expected: Values<'_>,
    tolerance: &Tolerance,
    inputs: Option<Inputs<'_>>,
    adapter: &str,
) -> Result<(), Mismatch> {
    let words = bytes.as_chunks::<4>().0;
    let u32s: Vec<u32>;
    let i32s: Vec<i32>;
    let f32s: Vec<f32>;
    let actual = match (expected, kind) {
        (Values::Bytes(_), _) => Values::Bytes(bytes),
        (Values::U32(_) | Values::I32(_) | Values::F32(_), Kind::Mixed) => {
            return Err(Mismatch::Kinds {
                actual: MIXED,
                expected: expected.kind(),
            });
        }
        (Values::U32(_), Kind::Unknown)
        | (_, Kind::Given(Scalar::U32) | Kind::Written(Scalar::U32)) => {
            u32s = words.iter().copied().map(u32::from_le_bytes).collect();
            Values::U32(&u32s)
        }
        (Values::I32(_), Kind::Unknown)
        | (_, Kind::Given(Scalar::I32) | Kind::Written(Scalar::I32)) => {
            i32s = words.iter().copied().map(i32::from_le_bytes).collect();
            Values::I32(&i32s)
        }
        (Values::F32(_), Kind::Unknown)
        | (_, Kind::Given(Scalar::F32) | Kind::Written(Scalar::F32)) => {
            f32s = words
                .iter()
                .map(|word| f32::from_bits(u32::from_le_bytes(*word)))
                .collect();
            Values::F32(&f32s)
        }
    };
    // After the refusals of a tolerance that applies to no such values, which come first.
    if proof == Some(Tier::Exact)
        && !matches!(tolerance, Tolerance::Exact)
        && tolerance.refuses(expected).is_none()
    {
        return Err(Mismatch::BadTolerance(format!(
            "a tolerance for values proven {}, compared bit for bit: put by the test, or \
             computed from such values by kernels whose shaders all declare that tier",
            Tier::Exact.name()
        )));
    }
    comparing(actual, expected, tolerance, inputs, Some(adapter))
}
