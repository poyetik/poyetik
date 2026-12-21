//! The one way to the queue of a device: submissions, and the wait for the GPU, never at the
//! same time.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;

/// How long a wait polls before it lets a submission pass.
const SLICE: Duration = Duration::from_millis(1);

/// How many slices a wait polls before it gives up unless told otherwise: 60,000, until the
/// longest wait of the tests on CI's lavapipe sets it (roadmap #22 step 10).
pub(crate) const WAIT_SLICES: u64 = 60_000;

/// How long a thread waits for its turn at the queue before the device is given up: as long
/// as a wait's slices last ([`WAIT_SLICES`] of [`SLICE`], held by a test), while each turn's
/// work is one write, one submission or one slice of a wait. So a turn that never comes, a
/// fault of the turns themselves, ends in a refusal after a minute, never in a wait for ever.
pub(crate) const TURN_LIMIT: Duration = Duration::from_secs(60);

/// The queues given up on, kept for the rest of the program: wgpu waits with no limit for the
/// GPU when it drops a queue (read in wgpu 30.0.2), which would wait for what a wait gave up on.
static KEPT: Mutex<Vec<Arc<wgpu::Queue>>> = Mutex::new(Vec::new());

/// The queues of [`KEPT`].
fn kept() -> MutexGuard<'static, Vec<Arc<wgpu::Queue>>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why a wait for the GPU ended before it had finished.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unfinished {
    /// The last slice ended.
    TimedOut,
    /// A wait on the same device had timed out, or a turn at its queue had not come: not
    /// waited for again.
    Abandoned,
    /// The turn at the queue did not come within [`TURN_LIMIT`]: the device is not used again.
    Unturned,
    /// The poll refused, as wgpu says it.
    Refused(String),
}

/// How a device is polled for a submission, for a duration: [`polled`], or what a test puts
/// in its place, which answers `Ok` only once the device was polled to that submission, or
/// a mapping waited for would never be answered ([`Mapped`](crate::mapped::Mapped)).
pub(crate) type Poll =
    fn(&wgpu::Device, &wgpu::SubmissionIndex, Duration) -> Result<(), wgpu::PollError>;

/// The slices that make up at least `limit`, one at least, so that a wait polls at all.
pub(crate) fn slices(limit: Duration) -> u64 {
    u64::try_from(limit.as_nanos().div_ceil(SLICE.as_nanos()).max(1)).unwrap_or(u64::MAX)
}

/// Polls `device` for `slice`, for the submission `index` (and so for every one before it,
/// the queue running them in order).
///
/// # Errors
///
/// Returns wgpu's refusal.
pub(crate) fn polled(
    device: &wgpu::Device,
    index: &wgpu::SubmissionIndex,
    slice: Duration,
) -> Result<(), wgpu::PollError> {
    device.poll(lasting(index, slice)).map(drop)
}

/// The poll that lasts `slice` at most, for the submission `index`: never for a later one,
/// which `None` would ask for (wgpu reads it at each poll as the last submission so far,
/// another thread's included, read in wgpu-core 30.0.2).
fn lasting(index: &wgpu::SubmissionIndex, slice: Duration) -> wgpu::PollType {
    wgpu::PollType::Wait {
        submission_index: Some(index.clone()),
        timeout: Some(slice),
    }
}

/// A device and its queue, which the tests of a program share between threads.
///
/// One thread at a time reaches the queue or polls the device, through this type alone,
/// because two threads of one device meet two faults of wgpu 30.0.2 (measured, "Measurements"
/// of `tooling/wgsl/README.md`; the causes are read in wgpu's source):
///
/// - on Metal, a wait that starts while another thread submits may find no command buffer it
///   expects, the submission forgetting the completed ones before it records its own, and
///   takes the device for lost;
/// - two threads that poll with a timeout may panic, one finding the queue emptied by the
///   other under the number it read before.
///
/// A wait polls a slice at a time, each slice a turn of its own, so that a submission that asks
/// goes between two slices and never waits for another test's kernel.
#[derive(Debug)]
pub(crate) struct Queue {
    /// wgpu's queue.
    raw: Arc<wgpu::Queue>,
    /// The turns of the threads that use it.
    turns: Turns,
    /// How its device is polled.
    poll: Poll,
    /// Whether a wait timed out: the device is not used again.
    abandoned: AtomicBool,
    /// How long a thread waits for its turn: [`TURN_LIMIT`], shortened only by the queue's
    /// tests, for the tests whose turn is not to come.
    turn_limit: Duration,
}

impl Queue {
    /// The one way to `raw`, its device polled by `poll` ([`polled`], or what a test puts in
    /// its place).
    pub(crate) fn new(raw: wgpu::Queue, poll: Poll) -> Self {
        Self {
            raw: Arc::new(raw),
            turns: Turns::default(),
            poll,
            abandoned: AtomicBool::new(false),
            turn_limit: TURN_LIMIT,
        }
    }

    /// Whether a wait timed out, so that the device is not used again.
    pub(crate) fn is_abandoned(&self) -> bool {
        self.abandoned.load(Ordering::Acquire)
    }

    /// Keeps the queue for the rest of the program, once, and the device from any other use.
    fn abandon(&self) {
        if !self.abandoned.swap(true, Ordering::AcqRel) {
            kept().push(Arc::clone(&self.raw));
        }
    }

    /// Writes `values` over `buffer` before the next submission, in a turn of its own as
    /// every other use of the queue, so that no write meets a poll however wgpu stages it.
    ///
    /// # Errors
    ///
    /// As [`Queue::turn`].
    pub(crate) fn write(&self, buffer: &wgpu::Buffer, values: &[u8]) -> Result<(), Unfinished> {
        self.turn(|| self.raw.write_buffer(buffer, 0, values))
    }

    /// Submits `commands`, and gives the index of the submission, which a wait for it takes.
    ///
    /// # Errors
    ///
    /// As [`Queue::turn`].
    pub(crate) fn submit(
        &self,
        commands: wgpu::CommandBuffer,
    ) -> Result<wgpu::SubmissionIndex, Unfinished> {
        self.turn(|| self.raw.submit(Some(commands)))
    }

    /// Runs `work` in a turn of its own, and gives what it gives.
    ///
    /// # Errors
    ///
    /// Returns [`Unfinished::Abandoned`], running nothing, once the queue was given up, and
    /// [`Unfinished::Unturned`], running nothing and giving the queue up, when the turn has not
    /// come within [`TURN_LIMIT`].
    fn turn<T>(&self, work: impl FnOnce() -> T) -> Result<T, Unfinished> {
        if self.is_abandoned() {
            return Err(Unfinished::Abandoned);
        }
        self.given_up(self.turns.take(self.turn_limit, work))
    }

    /// What `taken` gives, a turn's outcome: the work's value, or [`Unfinished::Unturned`],
    /// the queue given up.
    ///
    /// # Errors
    ///
    /// Returns [`Unfinished::Unturned`] when the turn did not come.
    fn given_up<T>(&self, taken: Result<T, Unturned>) -> Result<T, Unfinished> {
        taken.map_err(|Unturned| {
            self.abandon();
            Unfinished::Unturned
        })
    }

    /// Waits until the GPU has finished the submission `index`, and so every one before it,
    /// polling `slices` times at most: never for a later one, another thread's included.
    ///
    /// # Errors
    ///
    /// Returns [`Unfinished::TimedOut`] when it has not after `slices`, and
    /// [`Unfinished::Unturned`] when a slice's turn has not come within [`TURN_LIMIT`], from
    /// when on every use of the queue is [`Unfinished::Abandoned`], those of other threads that
    /// had begun included; and [`Unfinished::Refused`] when the poll refuses.
    pub(crate) fn wait(
        &self,
        device: &wgpu::Device,
        index: &wgpu::SubmissionIndex,
        slices: u64,
    ) -> Result<(), Unfinished> {
        let waited = waiting(&self.turns, self.turn_limit, slices, &mut || {
            if self.is_abandoned() {
                return Err(Unfinished::Abandoned);
            }
            (self.poll)(device, index, SLICE).map_err(|error| match error {
                wgpu::PollError::Timeout => Unfinished::TimedOut,
                refusal @ wgpu::PollError::WrongSubmissionIndex(..) => {
                    Unfinished::Refused(refusal.to_string())
                }
            })
        });
        if gives_up(&waited) {
            self.abandon();
        }
        waited
    }
}

/// Turns given one at a time, in the order they are asked for: a thread that asks again goes
/// after those that wait, as a lock of the standard library does not promise.
#[derive(Debug, Default)]
struct Turns {
    /// The turns asked for and the turns ended.
    count: Mutex<(u64, u64)>,
    /// Told each time a turn ends.
    ended: Condvar,
}

impl Turns {
    /// The turns asked for and the turns ended.
    fn counts(&self) -> MutexGuard<'_, (u64, u64)> {
        self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for a turn, and gives its number.
    fn ask(&self) -> u64 {
        let mut counts = self.counts();
        let turn = counts.0;
        counts.0 = turn.saturating_add(1);
        drop(counts);
        turn
    }

    /// Runs `work` in its turn, and gives what it gives; the next turn starts when it ends,
    /// also by a panic.
    ///
    /// # Errors
    ///
    /// Returns [`Unturned`], running nothing, when its turn has not come within `limit`: a
    /// turn that never ends, and every turn after it then waits its whole limit, so that the
    /// queue holding these turns is given up ([`Queue::turn`]).
    fn take<T>(&self, limit: Duration, work: impl FnOnce() -> T) -> Result<T, Unturned> {
        let turn = self.ask();
        let (counts, waited) = self
            .ended
            .wait_timeout_while(self.counts(), limit, |counts| waits(*counts, turn))
            .unwrap_or_else(PoisonError::into_inner);
        drop(counts);
        if waited.timed_out() {
            return Err(Unturned);
        }
        let _turn = Turn(self);
        Ok(work())
    }
}

/// A turn that did not come within its limit ([`Turns::take`]).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unturned;

/// Whether a wait that ended as `waited` gives its queue up: when it timed out, or a turn of
/// it did not come, so that no later use waits for either again.
const fn gives_up(waited: &Result<(), Unfinished>) -> bool {
    matches!(waited, Err(Unfinished::TimedOut | Unfinished::Unturned))
}

/// Whether `turn` waits, the turns asked for and ended being `counts`: until every turn before
/// it has ended. A function of its own, tested directly, so that a mutant of the condition
/// fails a test at once instead of leaving a turn waiting its whole limit.
const fn waits(counts: (u64, u64), turn: u64) -> bool {
    counts.1 != turn
}

/// A turn taken, ended when dropped.
#[derive(Debug)]
struct Turn<'turns>(&'turns Turns);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut counts = self.0.counts();
        counts.1 = counts.1.saturating_add(1);
        drop(counts);
        self.0.ended.notify_all();
    }
}

/// Polls a slice at a time, each in a turn of its own waited for `limit` at most, until
/// `poll` finishes, at most `slices` times.
///
/// # Errors
///
/// Returns `poll`'s refusal, [`Unfinished::TimedOut`] after the last slice, and
/// [`Unfinished::Unturned`] when a slice's turn has not come within `limit`.
fn waiting(
    turns: &Turns,
    limit: Duration,
    slices: u64,
    poll: &mut dyn FnMut() -> Result<(), Unfinished>,
) -> Result<(), Unfinished> {
    for _ in 0..slices {
        let polled = turns
            .take(limit, &mut *poll)
            .map_err(|Unturned| Unfinished::Unturned)?;
        if !matches!(polled, Err(Unfinished::TimedOut)) {
            return polled;
        }
    }
    Err(Unfinished::TimedOut)
}
