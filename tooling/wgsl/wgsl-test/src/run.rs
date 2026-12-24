//! Running a compute kernel from a test: a WGSL shader, buffers given as typed values, one
//! dispatch, and every buffer the kernel may write read back, bit for bit.
//!
//! Every failure wgpu reports is a [`RunError`], never a panic: wgpu's default handler panics
//! on an error, so every call that can raise one runs inside scopes that catch each kind
//! ([`Gpu::scoped`]), and an error outside them is recorded for the next call. Two limits
//! remain, both wgpu's: it panics itself when the device is lost while it waits for the GPU,
//! and on Metal it takes a command buffer the system aborted as completed, so a run the
//! system stops (a kernel that never ends) may be read back as if it had finished.

use alloc::borrow::Cow;
use alloc::sync::Arc;
use core::error::Error;
use core::fmt;
use core::mem;
use core::pin::{Pin, pin};
use core::task::{Context, Waker};
use core::time::Duration;
use std::sync::{Mutex, OnceLock, PoisonError};

use naga::compact::{KeepUnused, compact};

use crate::compare::{Inputs, MIXED, Mismatch, Place, Tolerance, Values};
use crate::depth::{Breadth, Depth, Spawn, on_deep_stack, spawned};
use crate::layout::{self, Access, Binding, Scalar, Size};
use crate::mapped::Mapped;
use crate::queue::{Poll, Queue, Unfinished, WAIT_SLICES, polled, slices};
use crate::safe::safe_message;
use crate::tier::Tier;
use crate::translation::{HLSL_BUDGET, passes};
use crate::validation::{Invalid, UNRUN, naga_checked, scanned, thread_refused};

#[path = "chain.rs"]
mod chain;

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;

pub use chain::{Bound, BufferId, Buffers, Step};

/// Why a kernel could not be built or run.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RunError {
    /// No GPU adapter answered: none, none of the APIs asked for, or wgpu did not answer at
    /// once, as its native futures do.
    NoAdapter(String),
    /// The adapter refused to open a device, or wgpu did not answer at once, as its native
    /// futures do.
    NoDevice {
        /// The adapter's name and API.
        adapter: String,
        /// Its refusal, as wgpu says it.
        why: String,
    },
    /// The shader is not a valid WGSL module ([`validate`](crate::validate)'s refusal).
    InvalidShader(Invalid),
    /// The system refused the thread that naga reads the shader on, of the stack of the levels
    /// the shader reaches, at least 2 MiB.
    NoThread {
        /// The stack asked, in bytes: 64 KiB a level the shader reaches, its constructs added,
        /// at least 2 MiB (about three times the device's depth and 254 levels for braces at most,
        /// [`Depth`]).
        stack: usize,
        /// The system's refusal, as Rust's standard library says it.
        why: String,
    },
    /// The shader has no compute entry point of that name, binds something other than a
    /// buffer, or uses an override constant with no default value.
    BadKernel(String),
    /// A buffer given or read that does not fit its binding (its scalar or its size), a
    /// binding with no buffer or several, or a buffer a pass writes bound twice in it.
    BadLayout {
        /// The bind group (`@group`).
        group: u32,
        /// The binding in the group (`@binding`).
        binding: u32,
        /// What does not fit.
        why: String,
    },
    /// More workgroups asked in one dimension than the device dispatches.
    TooManyWorkgroups {
        /// The adapter's name and API.
        adapter: String,
        /// The workgroups asked, in x, y and z.
        asked: Workgroups,
        /// The most the device dispatches in one dimension.
        limit: u32,
    },
    /// A binding is larger than the device binds: the fewest bytes the shader declares for
    /// it, refused by [`Kernel::new`] before any backend compiles it, or a buffer given for
    /// it. Its limit is the least of the device's largest buffer and its largest binding of
    /// the binding's kind (uniform or storage).
    TooLarge {
        /// The adapter's name and API.
        adapter: String,
        /// The bind group (`@group`).
        group: u32,
        /// The binding in the group (`@binding`).
        binding: u32,
        /// The bytes given, or the fewest the shader declares (all of a fixed size, one
        /// element of a runtime-sized array).
        bytes: u64,
        /// The most the device binds there.
        limit: u64,
    },
    /// The shader's HLSL text passes the most bytes a kernel may translate to: the text naga's
    /// writer makes of it as DirectX 12's backend writes it, whole in memory before its compiler
    /// reads it, and which grows far faster than the source for some sources (a chain of named
    /// constants of nested arrays). Refused by [`Kernel::new`] on every backend, before any
    /// compiles it, so that every backend accepts the same sources.
    TranslationTooLarge {
        /// The most bytes of HLSL text a kernel may translate to.
        budget: u64,
    },
    /// A buffer of a set ([`Buffers`]) larger than the device makes: its largest buffer.
    BufferTooLarge {
        /// The adapter's name and API.
        adapter: String,
        /// The bytes asked.
        bytes: u64,
        /// The most the device makes in one buffer.
        limit: u64,
    },
    /// A buffer of a set ([`Buffers`]) misused: made by another set or for another device,
    /// written or copied with another size, copied onto itself, or not whole 4-byte words.
    BadBuffer(String),
    /// The device refused a call: a validation, out-of-memory or internal error, as wgpu says
    /// it, those raised outside any call since the last one included (each opening with
    /// "outside any call: "), or wgpu did not answer at once, as its native futures do.
    Device {
        /// The adapter's name and API.
        adapter: String,
        /// The refusal.
        why: String,
    },
    /// The device was lost, which wgpu says from the next call on: a driver reset, or a GPU
    /// error it does not recover from.
    Lost {
        /// The adapter's name and API.
        adapter: String,
        /// Why, as wgpu says it.
        why: String,
    },
    /// The GPU had not finished when the wait for it ended ([`Gpu::waiting_at_most`]): a
    /// kernel that never ends, or a GPU at work for others.
    TimedOut {
        /// The adapter's name and API.
        adapter: String,
        /// How many times it was asked, for a millisecond each time.
        polls: u64,
    },
    /// An earlier run on this device was [`RunError::TimedOut`], or a turn at its queue did not
    /// come within a minute, a fault of the crate's own turns (the adapter's name and API):
    /// the device is not used again, so every later call is refused at once. Another device
    /// can be opened.
    Abandoned(String),
    /// A buffer could not be read back: the wait for the GPU or the mapping refused.
    ReadBack {
        /// The adapter's name and API.
        adapter: String,
        /// The failure.
        why: String,
    },
    /// A binding asked of a kernel's outputs that the kernel does not write: none, or one
    /// it only reads, which is never read back.
    NotWritten {
        /// The bind group (`@group`).
        group: u32,
        /// The binding in the group (`@binding`).
        binding: u32,
    },
}

impl fmt::Display for RunError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter(why) => write!(formatter, "no GPU adapter: {}", safe_message(why)),
            Self::NoDevice { adapter, why } => write!(
                formatter,
                "no GPU device on {}: {}",
                safe_message(adapter),
                safe_message(why)
            ),
            Self::InvalidShader(invalid) => write!(formatter, "invalid shader: {invalid}"),
            Self::NoThread { stack, why } => {
                write!(formatter, "no thread: {}", thread_refused(*stack, why))
            }
            Self::BadKernel(why) => write!(formatter, "bad kernel: {}", safe_message(why)),
            Self::BadLayout {
                group,
                binding,
                why,
            } => write!(
                formatter,
                "bad layout: group {group} binding {binding}: {}",
                safe_message(why)
            ),
            Self::TooManyWorkgroups {
                adapter,
                asked,
                limit,
            } => write!(
                formatter,
                "too many workgroups on {}: {}x{}x{} asked, at most {limit} per dimension",
                safe_message(adapter),
                asked.0,
                asked.1,
                asked.2
            ),
            Self::TooLarge {
                adapter,
                group,
                binding,
                bytes,
                limit,
            } => write!(
                formatter,
                "too large on {}: group {group} binding {binding}: {bytes} bytes, at most {limit} bound",
                safe_message(adapter)
            ),
            Self::TranslationTooLarge { budget } => write!(
                formatter,
                "translation too large: the shader's HLSL text, which DirectX 12's backend holds \
                 whole before it compiles it, passes {budget} bytes; refused on every backend"
            ),
            Self::BufferTooLarge {
                adapter,
                bytes,
                limit,
            } => write!(
                formatter,
                "too large on {}: {bytes} bytes asked for one buffer, at most {limit} made",
                safe_message(adapter)
            ),
            Self::BadBuffer(why) => write!(formatter, "bad buffer: {}", safe_message(why)),
            Self::Device { adapter, why } => write!(
                formatter,
                "the device refused on {}: {}",
                safe_message(adapter),
                safe_message(why)
            ),
            Self::Lost { adapter, why } => write!(
                formatter,
                "device lost on {}: {}",
                safe_message(adapter),
                safe_message(why)
            ),
            Self::TimedOut { adapter, polls } => write!(
                formatter,
                "the GPU has not finished on {}: gave up after {polls} polls of a millisecond; a \
                 longer wait: `Gpu::waiting_at_most`, on a device of its own",
                safe_message(adapter)
            ),
            Self::Abandoned(adapter) => write!(
                formatter,
                "an earlier run never finished on {}: the device is not used again; open another \
                 (`Gpu::open`)",
                safe_message(adapter)
            ),
            Self::ReadBack { adapter, why } => write!(
                formatter,
                "read-back failed on {}: {}",
                safe_message(adapter),
                safe_message(why)
            ),
            Self::NotWritten { group, binding } => write!(
                formatter,
                "not written: group {group} binding {binding} is no read_write buffer of the kernel"
            ),
        }
    }
}

/// As it is shown: a failed test prints its error's `Debug`.
impl fmt::Debug for RunError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl Error for RunError {}

/// The workgroups of one dispatch, in each dimension: none at all where one of them is 0, as
/// WebGPU allows, so that nothing runs and no buffer is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "a dispatch has the three dimensions WebGPU gives it, and no more"
)]
pub struct Workgroups(
    /// Along x.
    pub u32,
    /// Along y.
    pub u32,
    /// Along z.
    pub u32,
);

/// The values of a buffer given to a kernel, transported as their bits, little-endian: a
/// float keeps its exact bits, the payload of a NaN included.
///
/// They have no equality of their own, which would be the floats' (`-0.0` equal to `0.0`).
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum Data<'values> {
    /// `u32` values, of a binding made of `u32` only (scalars, vectors, arrays of them).
    U32(&'values [u32]),
    /// `i32` values, of a binding made of `i32` only.
    I32(&'values [i32]),
    /// `f32` values, of a binding made of `f32` only.
    F32(&'values [f32]),
    /// Raw bytes, for any binding: a structure of mixed members, a padded `vec3`.
    Bytes(&'values [u8]),
    /// This many zero bytes, for any binding: a buffer the kernel only writes.
    Zeroed(u64),
}

impl<'values> Data<'values> {
    /// The scalar of the values, none for raw or zero bytes.
    const fn scalar(&self) -> Option<Scalar> {
        match self {
            Self::U32(_) => Some(Scalar::U32),
            Self::I32(_) => Some(Scalar::I32),
            Self::F32(_) => Some(Scalar::F32),
            Self::Bytes(_) | Self::Zeroed(_) => None,
        }
    }

    /// The bytes of the values, little-endian, none for zero bytes: a new buffer holds
    /// zeros, so that a large output costs no copy; the bytes given as they are, borrowed,
    /// so that they cost none either.
    fn bytes(&self) -> Option<Cow<'values, [u8]>> {
        Some(match *self {
            Self::U32(values) => Cow::Owned(
                values
                    .iter()
                    .flat_map(|value| value.to_le_bytes())
                    .collect(),
            ),
            Self::I32(values) => Cow::Owned(
                values
                    .iter()
                    .flat_map(|value| value.to_le_bytes())
                    .collect(),
            ),
            Self::F32(values) => Cow::Owned(
                values
                    .iter()
                    .flat_map(|value| value.to_bits().to_le_bytes())
                    .collect(),
            ),
            Self::Bytes(bytes) => Cow::Borrowed(bytes),
            Self::Zeroed(_) => return None,
        })
    }

    /// How many bytes the values hold.
    fn len(&self) -> u64 {
        let bytes = match *self {
            Self::U32(values) => values.len().saturating_mul(4),
            Self::I32(values) => values.len().saturating_mul(4),
            Self::F32(values) => values.len().saturating_mul(4),
            Self::Bytes(bytes) => bytes.len(),
            Self::Zeroed(count) => return count,
        };
        u64::try_from(bytes).unwrap_or(u64::MAX)
    }
}

/// A buffer given to a kernel: its bind group, its binding, its values.
pub type Given<'values> = (u32, u32, Data<'values>);

/// What an error no scope caught opens with, said by the next call: raised outside any call,
/// perhaps by another thread's use of the device.
const OUTSIDE: &str = "outside any call: ";

/// What a call says of a wgpu future that did not answer at its first poll.
const UNANSWERED: &str = "wgpu did not answer at once, as its native futures do";

/// Polls `future` once, and says whether it was ready.
///
/// wgpu's native futures are ready at their first poll: one that is not would be waited for
/// with no waker to say when to poll again, so it is an error of the caller's, which stores
/// what the future gives in the place of [`UNANSWERED`]. Not generic, so that its one
/// instantiation is the one its tests cover: a caller wraps its future in an `async` block
/// that stores the output.
fn answered(future: Pin<&mut dyn Future<Output = ()>>) -> bool {
    future
        .poll(&mut Context::from_waker(Waker::noop()))
        .is_ready()
}

/// The limits a device is opened with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Limits {
    /// WebGPU's default limits ([`wgpu::Limits::default`]), which every browser grants
    /// without asking: a kernel that runs under them fits the limits of the web (a browser's
    /// own WGSL compiler is proven by roadmap #46 step 23).
    WebGpu,
    /// The adapter's own limits: as much as this GPU allows, which a browser may not grant.
    Adapter,
}

/// A GPU device to run kernels on.
#[derive(Debug)]
pub struct Gpu {
    /// The device.
    device: wgpu::Device,
    /// Its queue, which waits for the GPU too.
    queue: Queue,
    /// How many slices a wait for the GPU polls at most.
    slices: u64,
    /// How deep a kernel's source may be.
    depth: Depth,
    /// How broad a kernel's source may be.
    breadth: Breadth,
    /// The limits it was opened with.
    limits: wgpu::Limits,
    /// The adapter's name and API, for the reports.
    adapter: String,
    /// What the device said outside any call of the harness.
    faults: Arc<Faults>,
}

/// What a device said through its callbacks, which wgpu may run on any thread.
#[derive(Debug, Default)]
struct Faults {
    /// The errors no scope caught, until the next call says them: without a handler that
    /// records them, wgpu panics.
    uncaught: Mutex<Vec<String>>,
    /// Why the device was lost, once it is.
    lost: OnceLock<String>,
}

/// The name a report gives an adapter: its name and its API, `(unnamed)` for a name a driver
/// left empty or blank, which no specification forbids.
pub(crate) fn named(name: &str, backend: wgpu::Backend) -> String {
    if name.trim().is_empty() {
        format!("(unnamed) ({backend})")
    } else {
        format!("{name} ({backend})")
    }
}

impl Faults {
    /// The errors no scope caught so far, for the one call that says them.
    fn taken(&self) -> Vec<String> {
        mem::take(&mut *self.uncaught.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The APIs a shared device is opened on, as the value of `WGPU_BACKEND` lists them (wgpu's
/// own reading of it, `Backends::from_comma_list`, its names in any case): all of them when
/// it is not set.
///
/// # Errors
///
/// Returns [`RunError::NoAdapter`], naming the variable, when it is set and lists no API wgpu
/// knows (empty, or only unknown names), where wgpu would look for an adapter among none.
pub(crate) fn backends(value: Option<&str>) -> Result<wgpu::Backends, RunError> {
    let Some(listed) = value else {
        return Ok(wgpu::Backends::all());
    };
    let backends = wgpu::Backends::from_comma_list(listed);
    if backends.is_empty() {
        return Err(RunError::NoAdapter(format!(
            "WGPU_BACKEND lists no API wgpu knows: {listed:?}"
        )));
    }
    Ok(backends)
}

/// The device every test of a program shares, opened at the first call of
/// [`Gpu::shared`].
static SHARED: OnceLock<Result<Gpu, RunError>> = OnceLock::new();

impl Gpu {
    /// The device every test of this program shares: opened once, at the first call, on the
    /// first adapter of the APIs the environment variable `WGPU_BACKEND` lists (wgpu's own
    /// variable), of all of them when it is not set (wgpu's reading of it, any case, a list
    /// naming none refused). Every `cargo xtask` command refuses the variable before it starts
    /// a test (its preflight refuses wgpu's family), so a check, local or in CI, opens on every
    /// API and proves the adapter the machine has (lavapipe on CI's Linux runner, WARP in its
    /// Windows job, no run of which is green yet, #53 step 2): the variable only chooses for a
    /// test run by hand, which records nothing; under WebGPU's default limits
    /// ([`Limits::WebGpu`]), so that a kernel the tests prove fits the limits every browser
    /// grants.
    ///
    /// Its wait ([`Gpu::waiting_at_most`]) and its depth ([`Depth::DEFAULT`],
    /// [`Gpu::reading_at_most`]) are the defaults, and fixed: a test that needs others opens a
    /// device of its own ([`Gpu::open`]), which it may share through a `OnceLock` of its own.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NoAdapter`] when `WGPU_BACKEND` lists no API wgpu knows, and
    /// otherwise the error of opening it, [`Gpu::open`]'s, wgpu not answering at once
    /// included; at every call when it failed.
    pub fn shared() -> Result<&'static Self, RunError> {
        SHARED
            .get_or_init(|| {
                backends(std::env::var("WGPU_BACKEND").ok().as_deref())
                    .and_then(|backends| Self::open(backends, Limits::WebGpu))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Opens the first adapter of `backends` (all of them: [`wgpu::Backends::all`]) under
    /// `limits`.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NoAdapter`] when no adapter of `backends` answers, and
    /// [`RunError::NoDevice`] when it refuses a device (an adapter below WebGPU's default
    /// limits refuses [`Limits::WebGpu`]), each also when wgpu does not answer at once, as its
    /// native futures do.
    pub fn open(backends: wgpu::Backends, limits: Limits) -> Result<Self, RunError> {
        Self::opening(backends, Self::asked(limits), polled)
    }

    /// [`Gpu::open`], asking the device for `limits` applied to the adapter's own, and
    /// polling it by `poll`. Function pointers, not generics, so that the one body the tests
    /// cover is the one shipped.
    fn opening(
        backends: wgpu::Backends,
        limits: fn(wgpu::Limits) -> wgpu::Limits,
        poll: Poll,
    ) -> Result<Self, RunError> {
        let instance = Self::instance(backends);
        // Replaced by the answer.
        let mut adapter = Err(RunError::NoAdapter(UNANSWERED.to_owned()));
        let _ready = answered(pin!(async {
            adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .map_err(|error| RunError::NoAdapter(error.to_string()));
        }));
        Self::on(&adapter?, limits, poll)
    }

    /// A device on each adapter of `backends` (all of them: [`wgpu::Backends::all`]), under
    /// `limits`, in the order wgpu lists them: so that a test can prove its kernels on every
    /// GPU of the machine, its software ones included, rather than the first only.
    ///
    /// Each device is opened on its own, its failure its own: an adapter that refuses a
    /// device is its [`RunError::NoDevice`], beside the devices of the others.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NoAdapter`] when `backends` list no adapter, never an empty list,
    /// over which a test would prove its kernels on nothing, or when wgpu does not answer at
    /// once, as its native futures do.
    pub fn every(
        backends: wgpu::Backends,
        limits: Limits,
    ) -> Result<Vec<Result<Self, RunError>>, RunError> {
        let instance = Self::instance(backends);
        // Replaced by the answer, as `opening`'s.
        let mut adapters = Err(RunError::NoAdapter(UNANSWERED.to_owned()));
        let _ready = answered(pin!(async {
            adapters = Ok(instance.enumerate_adapters(backends).await);
        }));
        let adapters = adapters?;
        if adapters.is_empty() {
            return Err(RunError::NoAdapter(
                "none of the APIs asked for lists one".to_owned(),
            ));
        }
        Ok(adapters
            .iter()
            .map(|adapter| Self::on(adapter, Self::asked(limits), polled))
            .collect())
    }

    /// What a device is asked for under `limits`, from the adapter's own limits.
    fn asked(limits: Limits) -> fn(wgpu::Limits) -> wgpu::Limits {
        match limits {
            Limits::WebGpu => |_| wgpu::Limits::default(),
            Limits::Adapter => |adapter| adapter,
        }
    }

    /// A wgpu instance of `backends`, needing no display ([`described`]).
    fn instance(backends: wgpu::Backends) -> wgpu::Instance {
        wgpu::Instance::new(described(backends))
    }

    /// A device on `adapter`, asking for `limits` applied to the adapter's own, polled by
    /// `poll`.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NoDevice`], naming the adapter, when it refuses a device.
    fn on(
        adapter: &wgpu::Adapter,
        limits: fn(wgpu::Limits) -> wgpu::Limits,
        poll: Poll,
    ) -> Result<Self, RunError> {
        let info = adapter.get_info();
        let name = named(&info.name, info.backend);
        let required_limits = limits(adapter.limits());
        // Replaced by the answer, as the adapter's.
        let mut device = Err(UNANSWERED.to_owned());
        let _ready = answered(pin!(async {
            device = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("wgsl-test"),
                    required_limits: required_limits.clone(),
                    ..wgpu::DeviceDescriptor::default()
                })
                .await
                .map_err(|error| error.to_string());
        }));
        let (device, queue) = device.map_err(|why| RunError::NoDevice {
            adapter: name.clone(),
            why,
        })?;
        let faults = Arc::new(Faults::default());
        let uncaught = Arc::clone(&faults);
        device.on_uncaptured_error(Arc::new(move |error| {
            uncaught
                .uncaught
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(said(&error));
        }));
        let lost = Arc::clone(&faults);
        device.set_device_lost_callback(move |reason, message| {
            let _first = lost.lost.get_or_init(|| loss(reason, &message));
        });
        Ok(Self {
            device,
            queue: Queue::new(queue, poll),
            slices: WAIT_SLICES,
            depth: Depth::DEFAULT,
            breadth: Breadth::DEFAULT,
            limits: required_limits,
            adapter: name,
            faults,
        })
    }

    /// The same device, whose runs end with [`RunError::TimedOut`] when the GPU has not finished
    /// after `limit`, for kernels heavier or lighter than the default allows (60,000 polls of a
    /// millisecond, until roadmap #22 step 10 sets it from CI's lavapipe). From then on every call
    /// on the device is [`RunError::Abandoned`], and its queue is kept until the program ends,
    /// since wgpu would wait for the GPU to drop it: its memory stays held, and a kernel that never
    /// ends keeps the GPU busy, on a software GPU one core of the machine; what that costs on each
    /// software GPU CI runs is measured by roadmap #22 step 10.
    ///
    /// The limit counts the polls of the wait itself, each asked to last a millisecond, at
    /// least one, not the time elapsed: a poll may last longer, and where threads share the
    /// device, the polls of the others come between them.
    #[must_use]
    pub fn waiting_at_most(self, limit: Duration) -> Self {
        Self {
            slices: slices(limit),
            ..self
        }
    }

    /// The same device, whose kernels' sources may be `depth` deep instead of
    /// [`Depth::DEFAULT`]: deeper sources read on a larger stack.
    #[must_use]
    pub fn reading_at_most(self, depth: Depth) -> Self {
        Self { depth, ..self }
    }

    /// The same device, whose kernels' sources may be `breadth` broad instead of
    /// [`Breadth::DEFAULT`]: broader sources validated in a longer time.
    #[must_use]
    pub fn reading_broad_at_most(self, breadth: Breadth) -> Self {
        Self { breadth, ..self }
    }

    /// The adapter's name and API, as the reports show it.
    #[must_use]
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    /// The limits the device was opened with.
    #[must_use]
    pub const fn limits(&self) -> &wgpu::Limits {
        &self.limits
    }

    /// Whether the device dispatches `workgroups`.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::TooManyWorkgroups`] when a dimension exceeds the device's limit.
    fn dispatchable(&self, workgroups: Workgroups) -> Result<(), RunError> {
        let limit = self.limits.max_compute_workgroups_per_dimension;
        if [workgroups.0, workgroups.1, workgroups.2]
            .iter()
            .any(|count| *count > limit)
        {
            return Err(RunError::TooManyWorkgroups {
                adapter: self.adapter.clone(),
                asked: workgroups,
                limit,
            });
        }
        Ok(())
    }

    /// The bytes of each of `sources`, copied to buffers the processor maps, after the
    /// submission of the copies, and so every one before it.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::Device`] when the device refuses the copy, and
    /// [`RunError::ReadBack`] when the copies cannot be read back.
    fn read(&self, sources: &[&wgpu::Buffer]) -> Result<Vec<Vec<u8>>, RunError> {
        // Replaced by the read's, as below for what `scoped` runs.
        let mut outcome = Err(self.refused(UNRUN.to_owned()));
        self.scoped(&mut || {
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            let readbacks: Vec<wgpu::Buffer> = sources
                .iter()
                .map(|source| {
                    let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: None,
                        size: source.size(),
                        usage: wgpu::BufferUsages::MAP_READ.union(wgpu::BufferUsages::COPY_DST),
                        mapped_at_creation: false,
                    });
                    encoder.copy_buffer_to_buffer(source, 0, &readback, 0, source.size());
                    readback
                })
                .collect();
            outcome = self
                .queue
                .submit(encoder.finish())
                .map_err(|unfinished| self.unfinished(unfinished))
                .and_then(|index| self.read_back(&readbacks, &index));
        })?;
        outcome
    }

    /// Waits for the GPU to finish the submission `index`, then reads the whole of each of
    /// `readbacks`.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::TimedOut`] when the GPU has not finished in time,
    /// [`RunError::Abandoned`] when it had not for another thread or a turn at its queue did not
    /// come, and [`RunError::ReadBack`]
    /// when the device cannot be waited for or a buffer cannot be mapped.
    fn read_back(
        &self,
        readbacks: &[wgpu::Buffer],
        index: &wgpu::SubmissionIndex,
    ) -> Result<Vec<Vec<u8>>, RunError> {
        let mappings: Vec<Mapped> = readbacks.iter().map(Mapped::reading).collect();
        self.queue
            .wait(&self.device, index, self.slices)
            .map_err(|error| self.unfinished(error))?;
        reading(readbacks, mappings).map_err(|error| RunError::ReadBack {
            adapter: self.adapter.clone(),
            why: error.to_string(),
        })
    }

    /// The failure of a wait for the GPU.
    pub(crate) fn unfinished(&self, error: Unfinished) -> RunError {
        let adapter = self.adapter.clone();
        match error {
            Unfinished::TimedOut => RunError::TimedOut {
                adapter,
                polls: self.slices,
            },
            Unfinished::Abandoned | Unfinished::Unturned => RunError::Abandoned(adapter),
            Unfinished::Refused(why) => RunError::ReadBack { adapter, why },
        }
    }

    /// The device's refusal `why`, naming its adapter.
    fn refused(&self, why: String) -> RunError {
        RunError::Device {
            adapter: self.adapter.clone(),
            why,
        }
    }

    /// Runs `work` inside a scope of each kind of error ([`ERROR_FILTERS`]). Not generic, as
    /// [`answered`]: `work` stores its own result.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::Abandoned`], running nothing, when a wait for the device timed out,
    /// [`RunError::Lost`] when the device is lost, whatever else it refused since, and
    /// [`RunError::Device`] with every error the device raised, those no scope caught
    /// since the last call included (of another thread's use of the device, perhaps: said
    /// by whichever call comes next, never left out), each of these said as raised outside
    /// any call ([`OUTSIDE`]), so that a call is not taken for their cause.
    fn scoped(&self, work: &mut dyn FnMut()) -> Result<(), RunError> {
        if self.queue.is_abandoned() {
            return Err(RunError::Abandoned(self.adapter.clone()));
        }
        let scopes = ERROR_FILTERS.map(|filter| self.device.push_error_scope(filter));
        work();
        let mut errors: Vec<String> = self
            .faults
            .taken()
            .into_iter()
            .map(|error| format!("{OUTSIDE}{error}"))
            .collect();
        let ready = answered(pin!(async {
            // Popped in reverse order, as wgpu requires.
            for scope in scopes.into_iter().rev() {
                errors.extend(scope.pop().await.as_ref().map(said));
            }
        }));
        // The errors taken and popped kept whatever wgpu answers, its silence one more.
        errors.extend((!ready).then_some(UNANSWERED.to_owned()));
        let raised = errors;
        match self.faults.lost.get() {
            Some(why) => Err(RunError::Lost {
                adapter: self.adapter.clone(),
                why: why.clone(),
            }),
            None if raised.is_empty() => Ok(()),
            None => Err(self.refused(raised.join("; "))),
        }
    }
}

/// The bytes of each of `readbacks`, mapped as `mappings` say, once the GPU has finished.
///
/// # Errors
///
/// Returns why a buffer could not be mapped.
fn reading(
    readbacks: &[wgpu::Buffer],
    mappings: Vec<Mapped>,
) -> Result<Vec<Vec<u8>>, Box<dyn Error>> {
    let mut read = Vec::with_capacity(readbacks.len());
    for (readback, mapped) in readbacks.iter().zip(mappings) {
        mapped.wait()?;
        read.push(readback.get_mapped_range(..)?.to_vec());
        readback.unmap();
    }
    Ok(read)
}

/// Each kind of error a scope catches: all three, so that none reaches wgpu's default
/// handler, which panics.
const ERROR_FILTERS: [wgpu::ErrorFilter; 3] = [
    wgpu::ErrorFilter::Validation,
    wgpu::ErrorFilter::OutOfMemory,
    wgpu::ErrorFilter::Internal,
];

/// `error` as wgpu says it, with its cause where wgpu's message leaves it out.
fn said(error: &wgpu::Error) -> String {
    match error {
        wgpu::Error::OutOfMemory { source } => format!("{error}: {source}"),
        wgpu::Error::Validation { .. } | wgpu::Error::Internal { .. } => error.to_string(),
    }
}

/// Why a device was lost, from wgpu's `reason` and `message`.
fn loss(reason: wgpu::DeviceLostReason, message: &str) -> String {
    if message.is_empty() {
        format!("{reason:?}")
    } else {
        format!("{reason:?}: {message}")
    }
}

/// A compute kernel: a shader's entry point compiled on a device, with the buffers its
/// shader binds.
#[derive(Debug)]
pub struct Kernel<'gpu> {
    /// The device it runs on.
    gpu: &'gpu Gpu,
    /// The compiled entry point.
    pipeline: wgpu::ComputePipeline,
    /// The buffers it binds, in group then binding order.
    bindings: Vec<Binding>,
    /// The tier its shader declares, none if it declares none ([`Kernel::tier`]).
    pub(crate) tier: Option<Tier>,
}

impl<'gpu> Kernel<'gpu> {
    /// Compiles the compute entry point `entry` of the WGSL `source` on `gpu`.
    ///
    /// The source is first validated as [`validate`](crate::validate) does, then the
    /// buffers it binds are read from it: the uniform and storage globals the entry point
    /// uses. The pipeline's layout is wgpu's, derived from the shader too. naga parses the
    /// source twice, for these checks and in wgpu, in a time the device's [`Breadth`] bounds
    /// (the WGSL tools workspace's README, "Measurements"). On every backend, its HLSL text is
    /// then written once as DirectX 12's backend writes it, into a sink that keeps none of it
    /// and stops at the harness's budget, so that a source whose text would pass it is refused
    /// before any backend compiles it, the work and memory of the count within the budget.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::InvalidShader`] when the source is not valid or declares its tier
    /// otherwise than as [`Tier::of`] reads one (a source may declare none),
    /// [`RunError::BadKernel`] when it has no compute entry point named `entry`, binds
    /// something other than a buffer, or uses an override constant with no default value
    /// (setting one is roadmap #46 step 16), [`RunError::TooLarge`] when a binding needs more
    /// bytes than the device binds there, [`RunError::TranslationTooLarge`] when its HLSL text
    /// passes the harness's budget, and [`RunError::Device`] when the device refuses the
    /// shader or its pipeline (a limit of this device exceeded), and [`RunError::NoThread`]
    /// when the system refuses the thread naga reads the shader on.
    /// And, as every call on the device, [`RunError::Abandoned`], doing nothing, once a wait
    /// for it gave up or a turn at its queue did not come, and [`RunError::Lost`] once it is lost.
    pub fn new(gpu: &'gpu Gpu, source: &str, entry: &str) -> Result<Self, RunError> {
        Self::new_spawned(gpu, source, entry, spawned)
    }

    /// [`Kernel::new`], its thread started by `spawn`.
    ///
    /// # Errors
    ///
    /// Returns what [`Kernel::new`] returns, [`RunError::NoThread`] when `spawn` refuses.
    fn new_spawned(
        gpu: &'gpu Gpu,
        source: &str,
        entry: &str,
        spawn: Spawn,
    ) -> Result<Self, RunError> {
        let reached = scanned(source, gpu.depth, gpu.breadth).map_err(RunError::InvalidShader)?;
        let tier = Tier::declared(source).map_err(RunError::InvalidShader)?;
        // Replaced by the kernel, as the thread's work stores it.
        let mut kernel = Err(RunError::BadKernel(UNRUN.to_owned()));
        on_deep_stack(
            reached,
            &mut || {
                kernel = Self::compiled(gpu, source, entry);
            },
            spawn,
        )
        .map_err(|why| RunError::NoThread {
            stack: reached.bytes(),
            why,
        })?;
        kernel.map(|kernel| Self { tier, ..kernel })
    }

    /// [`Kernel::new`], on the caller's thread: naga's walks, the count of its HLSL text,
    /// wgpu's own parse of the source and its translation for the GPU, and the drop of what
    /// they build and the kernel does not keep, on the thread of [`on_deep_stack`] that runs
    /// it. The kernel keeps its pipeline, which holds wgpu's own copy of the module, dropped
    /// with the kernel on its owner's thread.
    ///
    /// # Errors
    ///
    /// Returns what [`Kernel::new`] returns.
    fn compiled(gpu: &'gpu Gpu, source: &str, entry: &str) -> Result<Self, RunError> {
        let (mut module, info) = naga_checked(source).map_err(RunError::InvalidShader)?;
        let bindings = layout::bindings(&module, &info, entry).map_err(RunError::BadKernel)?;
        // A binding the device cannot bind is refused here, before any backend compiles it,
        // so that every backend refuses it alike (DirectX 12's compiler refuses a uniform
        // past the device's limit itself, others compile it and refuse every buffer).
        if let Some((binding, bytes, limit)) = bindings.iter().find_map(|binding| {
            let bytes = fewest(binding.size());
            let limit = binding_limit(binding.access(), &gpu.limits);
            (bytes > limit).then_some((binding, bytes, limit))
        }) {
            return Err(RunError::TooLarge {
                adapter: gpu.adapter.clone(),
                group: binding.group(),
                binding: binding.binding(),
                bytes,
                limit,
            });
        }
        // A source whose HLSL text passes the budget is refused here, on every backend, before
        // any compiles it: DirectX 12's backend writes the whole text into memory first, and
        // naga's writer makes it grow toward the cube of some sources' size. The count runs on
        // this thread, naga's deep stack, since the writer recurses as naga's parse does, and on
        // the module as validated, which wgpu-hal's writer is given, before the harness's own
        // compaction below. A source naga cannot translate (an override with no default value)
        // is left to the refusals that follow.
        if passes(&module, &info, entry, &bindings, &gpu.limits, HLSL_BUDGET) {
            return Err(RunError::TranslationTooLarge {
                budget: HLSL_BUDGET,
            });
        }
        // Only what the entry point uses, as wgpu keeps when it compiles the pipeline: an
        // override nothing there reads needs no value.
        module
            .entry_points
            .retain(|point| point.name == entry && point.stage == naga::ShaderStage::Compute);
        compact(&mut module, KeepUnused::No);
        if let Some((_, unset)) = module
            .overrides
            .iter()
            .find(|(_, constant)| constant.init.is_none())
        {
            return Err(RunError::BadKernel(format!(
                "override {} has no default value, and the harness sets no override constant",
                unset.name.clone().unwrap_or_default()
            )));
        }
        // Replaced by the pipeline, as the work `scoped` runs stores it.
        let mut pipeline = Err(gpu.refused(UNRUN.to_owned()));
        gpu.scoped(&mut || {
            let shader = gpu
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(entry),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                });
            pipeline = Ok(gpu
                .device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                }));
        })?;
        Ok(Self {
            gpu,
            pipeline: pipeline?,
            bindings,
            tier: None,
        })
    }

    /// The tier its shader declares ([`Tier::of`]), none if it declares none: a kernel
    /// written in a test needs none, a tracked shader file one (the command line's
    /// `validate`).
    #[must_use]
    pub const fn tier(&self) -> Option<Tier> {
        self.tier
    }

    /// The buffers the kernel binds, in group then binding order.
    #[must_use]
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// Whether the shader binds a buffer at each of `keys` (group, binding).
    ///
    /// # Errors
    ///
    /// Returns [`RunError::BadLayout`] for the first it does not.
    fn unknown(&self, mut keys: &mut dyn Iterator<Item = (u32, u32)>) -> Result<(), RunError> {
        Iterator::find(&mut keys, |(group, number)| {
            !self
                .bindings
                .iter()
                .any(|declared| (declared.group(), declared.binding()) == (*group, *number))
        })
        .map_or(Ok(()), |(group, binding)| {
            Err(RunError::BadLayout {
                group,
                binding,
                why: "the shader binds no buffer there".to_owned(),
            })
        })
    }

    /// Whether a buffer of `bytes` bytes, of values of `scalar` (none for bytes), fits
    /// `binding`.
    ///
    /// Exactly the bytes its type holds, for a binding of a fixed size, where WebGPU would
    /// also bind a larger buffer, so that a test says the size its shader declares; and no
    /// more bytes than the device binds there.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::BadLayout`] when it does not fit, and [`RunError::TooLarge`] when
    /// it is larger than the device binds.
    fn fits(&self, binding: &Binding, bytes: u64, scalar: Option<Scalar>) -> Result<(), RunError> {
        if let Some(why) = binding.refuses(bytes, scalar) {
            return Err(misfit(binding, why));
        }
        let limit = binding_limit(binding.access(), &self.gpu.limits);
        if bytes > limit {
            return Err(RunError::TooLarge {
                adapter: self.gpu.adapter.clone(),
                group: binding.group(),
                binding: binding.binding(),
                bytes,
                limit,
            });
        }
        Ok(())
    }

    /// The bind group of each group from 0 to the last the kernel uses, `buffers` holding
    /// the buffer of each binding in the order of [`Kernel::bindings`]; within error scopes.
    fn groups(&self, buffers: &[&wgpu::Buffer]) -> Vec<(u32, wgpu::BindGroup)> {
        let last_group = self.bindings.iter().map(Binding::group).max();
        last_group
            .map_or(0..0, |last| 0..last.saturating_add(1))
            .map(|group| {
                let entries: Vec<wgpu::BindGroupEntry<'_>> = self
                    .bindings
                    .iter()
                    .zip(buffers)
                    .filter(|(binding, _)| binding.group() == group)
                    .map(|(binding, buffer)| wgpu::BindGroupEntry {
                        binding: binding.binding(),
                        resource: buffer.as_entire_binding(),
                    })
                    .collect();
                let bind_group = self
                    .gpu
                    .device
                    .create_bind_group(&wgpu::BindGroupDescriptor {
                        label: None,
                        layout: &self.pipeline.get_bind_group_layout(group),
                        entries: &entries,
                    });
                (group, bind_group)
            })
            .collect()
    }

    /// Runs the kernel once: `given` holds one buffer for each binding of the shader, then
    /// `workgroups` are dispatched, and every buffer the kernel may write
    /// ([`Access::ReadWrite`]) is read back. The one-pass case of [`Buffers`], on the same
    /// path.
    ///
    /// Every buffer is checked against its binding before anything reaches the GPU: exactly
    /// the bytes its type holds, for a binding of a fixed size, where WebGPU would also bind
    /// a larger buffer, so that a test says the size its shader declares; and no more bytes
    /// than the device binds there.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::TooManyWorkgroups`] when a dimension exceeds the device's limit,
    /// [`RunError::BadLayout`] when a buffer given names no binding of the shader, when a
    /// binding has none or several, or when one does not fit its binding (its scalar or its
    /// size), [`RunError::TooLarge`] when one is larger than the device binds,
    /// [`RunError::Device`] when the device refuses a call, and
    /// [`RunError::ReadBack`] when the written buffers cannot be read back.
    /// And, as every call on the device, [`RunError::Abandoned`], doing nothing, once a wait
    /// for it gave up or a turn at its queue did not come, [`RunError::Lost`] once it is lost, and [`RunError::TimedOut`] when the
    /// GPU has not finished within the wait
    /// ([`Gpu::waiting_at_most`](crate::Gpu::waiting_at_most)).
    pub fn run(&self, given: &[Given<'_>], workgroups: Workgroups) -> Result<Outputs, RunError> {
        self.gpu.dispatchable(workgroups)?;
        self.unknown(&mut given.iter().map(|(group, binding, _)| (*group, *binding)))?;
        let data = self
            .bindings
            .iter()
            .map(|binding| {
                let data = *one_for(binding, given)?;
                self.fits(binding, data.len(), data.scalar())?;
                Ok(data)
            })
            .collect::<Result<Vec<_>, RunError>>()?;
        let mut buffers = Buffers::new(self.gpu);
        let ids = data
            .iter()
            .map(|values| buffers.add(*values))
            .collect::<Result<Vec<_>, _>>()?;
        let placed: Vec<(u32, u32, BufferId)> = self
            .bindings
            .iter()
            .zip(&ids)
            .map(|(binding, id)| (binding.group(), binding.binding(), *id))
            .collect();
        let bound = buffers.bind(self, &placed)?;
        buffers.dispatch(&[Step::Pass(&bound, workgroups)])?;
        let written: Vec<(&Binding, BufferId)> = self
            .bindings
            .iter()
            .zip(ids)
            .filter(|(binding, _)| binding.access() == Access::ReadWrite)
            .collect();
        let read = buffers.read(&written.iter().map(|(_, id)| *id).collect::<Vec<_>>())?;
        Ok(Outputs {
            adapter: self.gpu.adapter.clone(),
            buffers: written
                .into_iter()
                .zip(read)
                .map(|((binding, id), bytes)| Written {
                    group: binding.group(),
                    binding: binding.binding(),
                    scalar: binding.scalar(),
                    bytes,
                    proof: buffers.proof(id),
                })
                .collect(),
        })
    }
}

/// The most bytes a device of `limits` binds where the kernel reaches a buffer by `access`.
fn binding_limit(access: Access, limits: &wgpu::Limits) -> u64 {
    match access {
        Access::Uniform => limits.max_uniform_buffer_binding_size,
        Access::Read | Access::ReadWrite => limits.max_storage_buffer_binding_size,
    }
    .min(limits.max_buffer_size)
}

/// The fewest bytes a buffer of `size` holds: all of a fixed size, a runtime-sized array's
/// least (one element).
const fn fewest(size: Size) -> u64 {
    match size {
        Size::Fixed(bytes) | Size::Runtime { least: bytes, .. } => bytes,
    }
}

/// The refusal of a buffer that does not fit `binding`, or of a binding with none, for `why`.
const fn misfit(binding: &Binding, why: String) -> RunError {
    RunError::BadLayout {
        group: binding.group(),
        binding: binding.binding(),
        why,
    }
}

/// The one item of `given` for `binding`, by group and binding.
///
/// # Errors
///
/// Returns [`RunError::BadLayout`] when none or several are given.
fn one_for<'given, T>(
    binding: &Binding,
    given: &'given [(u32, u32, T)],
) -> Result<&'given T, RunError> {
    let bad = |why: &str| misfit(binding, why.to_owned());
    let mut matching = given
        .iter()
        .filter(|(group, number, _)| (*group, *number) == (binding.group(), binding.binding()));
    let (_, _, item) = matching
        .next()
        .ok_or_else(|| bad("no buffer given for it"))?;
    if matching.next().is_some() {
        return Err(bad("given more than once"));
    }
    Ok(item)
}

/// The buffers a kernel wrote, read back after its dispatch: one for each binding it may
/// write, in group then binding order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outputs {
    /// The adapter's name and API, which every difference found in them names.
    adapter: String,
    /// Each written buffer.
    buffers: Vec<Written>,
}

/// A buffer a kernel wrote, read back ([`Outputs`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    /// Its bind group.
    group: u32,
    /// Its binding.
    binding: u32,
    /// The one scalar its shader declares it made of, none for mixed members.
    scalar: Option<Scalar>,
    /// Its bytes.
    bytes: Vec<u8>,
    /// What may be said of them: the kernel's tier, the test having put every value it read.
    proof: Option<Tier>,
}

impl Outputs {
    /// The scalar and the bytes of the buffer of `binding` in `group`, if the kernel writes
    /// it.
    fn found(&self, group: u32, binding: u32) -> Option<(Option<Scalar>, &[u8], Option<Tier>)> {
        self.buffers
            .iter()
            .find(|written| (written.group, written.binding) == (group, binding))
            .map(|written| (written.scalar, written.bytes.as_slice(), written.proof))
    }

    /// The bytes of the buffer of `binding` in `group`.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NotWritten`] when the kernel does not write that binding.
    pub fn bytes(&self, group: u32, binding: u32) -> Result<&[u8], RunError> {
        self.found(group, binding)
            .map(|(_, bytes, _)| bytes)
            .ok_or(RunError::NotWritten { group, binding })
    }

    /// Compares the buffer of `binding` in `group` with the reference `expected`, within
    /// `tolerance`, read as the scalar the shader declares, raw bytes comparing with any
    /// binding: see [`compare`](crate::compare()).
    ///
    /// # Errors
    ///
    /// Returns [`Mismatch::NotWritten`] when the kernel does not write that binding, and otherwise,
    /// as [`Mismatch::In`] naming the binding ([`Place::Binding`]): [`Mismatch::BadTolerance`] for
    /// a tolerance other than exact on values proven [`Tier::Exact`] (put by the test, or computed
    /// from such values by kernels whose shaders all declare that tier), [`Mismatch::Kinds`] when
    /// the reference is not of the scalar the shader declares (raw bytes compare with any binding,
    /// and are the only reference of a binding of mixed members), or what
    /// [`compare`](crate::compare()) returns.
    pub fn check(
        &self,
        group: u32,
        binding: u32,
        expected: Values<'_>,
        tolerance: &Tolerance,
        inputs: Option<Inputs<'_>>,
    ) -> Result<(), Mismatch> {
        let (declared, bytes, proof) = self
            .found(group, binding)
            .ok_or(Mismatch::NotWritten { group, binding })?;
        chain::checked(
            bytes,
            proof,
            declared.map_or(chain::Kind::Mixed, chain::Kind::Written),
            expected,
            tolerance,
            inputs,
            &self.adapter,
        )
        .map_err(|mismatch| Mismatch::In {
            place: Place::Binding { group, binding },
            mismatch: Box::new(mismatch),
        })
    }

    /// The buffer of `binding` in `group` as 32-bit words, little-endian, a trailing part of
    /// a word left out, asked as values of `scalar`.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NotWritten`] when the kernel does not write that binding, and
    /// [`RunError::BadLayout`] when its shader declares something else there than values of
    /// `scalar` with no padding between them.
    fn words(&self, group: u32, binding: u32, scalar: Scalar) -> Result<&[[u8; 4]], RunError> {
        let (declared, bytes, _) = self
            .found(group, binding)
            .ok_or(RunError::NotWritten { group, binding })?;
        if declared == Some(scalar) {
            return Ok(bytes.as_chunks::<4>().0);
        }
        let found = declared.map_or_else(
            || format!("{MIXED} ones: read bytes"),
            |other| other.to_string(),
        );
        Err(RunError::BadLayout {
            group,
            binding,
            why: format!("{scalar} values asked, the shader declares {found}"),
        })
    }

    /// The buffer of `binding` in `group` as `u32` values.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NotWritten`] when the kernel does not write that binding, and
    /// [`RunError::BadLayout`] when its shader declares something else there than packed
    /// `u32` values ([`Outputs::bytes`] reads any).
    pub fn u32s(&self, group: u32, binding: u32) -> Result<Vec<u32>, RunError> {
        self.words(group, binding, Scalar::U32)
            .map(|words| words.iter().copied().map(u32::from_le_bytes).collect())
    }

    /// The buffer of `binding` in `group` as `i32` values.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NotWritten`] when the kernel does not write that binding, and
    /// [`RunError::BadLayout`] when its shader declares something else there than packed
    /// `i32` values ([`Outputs::bytes`] reads any).
    pub fn i32s(&self, group: u32, binding: u32) -> Result<Vec<i32>, RunError> {
        self.words(group, binding, Scalar::I32)
            .map(|words| words.iter().copied().map(i32::from_le_bytes).collect())
    }

    /// The buffer of `binding` in `group` as `f32` values, their bits exactly as the kernel
    /// wrote them (the payload of a NaN included).
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NotWritten`] when the kernel does not write that binding, and
    /// [`RunError::BadLayout`] when its shader declares something else there than packed
    /// `f32` values ([`Outputs::bytes`] reads any).
    pub fn f32s(&self, group: u32, binding: u32) -> Result<Vec<f32>, RunError> {
        self.words(group, binding, Scalar::F32).map(|words| {
            words
                .iter()
                .map(|&word| f32::from_bits(u32::from_le_bytes(word)))
                .collect()
        })
    }
}

/// What a wgpu instance of `backends` is made with: no display, and on DirectX 12 the FXC
/// shader compiler, chosen explicitly (`d3dcompiler_47.dll`, part of Windows), so that wgpu
/// never searches the DLL search path for DXC's library, which its default (`Auto`) does,
/// and the compiler is the same on every machine: the descriptor is built without wgpu's
/// `from_env` or `with_env`, so no variable (`WGPU_DX12_COMPILER`) chooses another, and the
/// preflight of the checks refuses wgpu's variables too.
/// DXC, linked statically, would be a later choice, measured first (roadmap #53 step 3).
/// The instance flags are wgpu's release default in every build, `VALIDATION_INDIRECT_CALL`
/// alone, so that a debug test runs the instance a release one does: wgpu's debug default
/// adds `VALIDATION`, which turns on a backend's validation layer where one is installed,
/// and `DEBUG`, which changes the code compiled (FXC's shaders compiled with
/// `D3DCOMPILE_DEBUG` and without optimization, SPIR-V written with its debug information),
/// so that a debug test would run other shaders than a release one. Running the validation
/// layers on purpose is roadmap #46 step 45. The crate's own test helpers make their
/// instances here too, so that every test runs the instance that ships.
pub(crate) fn described(backends: wgpu::Backends) -> wgpu::InstanceDescriptor {
    wgpu::InstanceDescriptor {
        backends,
        backend_options: wgpu::BackendOptions {
            dx12: wgpu::Dx12BackendOptions {
                shader_compiler: wgpu::Dx12Compiler::Fxc,
                ..wgpu::Dx12BackendOptions::default()
            },
            ..wgpu::BackendOptions::default()
        },
        flags: wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    }
}
