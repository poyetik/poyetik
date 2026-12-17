//! The log of the images a live host shows (`spec/visual-design.md`, section 11): the instant of
//! each, in the order shown, so that an offline render of a live session gives the same images,
//! bit for bit, whatever the host's clock did (drops, repeats, seeks). It holds the images of
//! an output's grid only, as runs of image indices: an image an event triggers at an instant off
//! every grid is logged from #35 step 25, which extends it.

use alloc::collections::TryReserveError;
use alloc::vec::Vec;

use visual_core::{ImageIndex, Instant, RenderContext};

/// A setup of a log ([`ShownLog::set_up`]), by its number: 1 for the first, each next one more,
/// 0 for none, so that a replay finds the boxes and the image size each image was rendered with.
///
/// A type of its own, not a bare integer, so that a setup and an image index cannot be swapped:
/// [`ShownLog::record`] takes one of each, and a bare number does not compile there.
///
/// ```compile_fail,E0308
/// use visual_core::ImageIndex;
/// use visual_host::ShownLog;
///
/// let mut log = ShownLog::new();
/// log.record(1, ImageIndex(2));
/// ```
///
/// Any number is a setup (one a log never made, or could not hold, is counted lost when an image
/// names it), so a host turns the raw number it was given into one with [`Setup::from`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Setup(u64);

impl Setup {
    /// The setup's number: 1 for the first, 0 for none.
    #[must_use]
    pub const fn number(self) -> u64 {
        self.0
    }

    /// The setup after this one, saturating at 2⁶⁴ − 1, which no host reaches.
    const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

impl From<u64> for Setup {
    fn from(number: u64) -> Self {
        Self(number)
    }
}

/// Images shown one after the other: every image from `first` to `last`, consecutive, at its
/// context's rate and under its shutter, under one setup.
///
/// A run holds images of its context's grid only, each at the instant of its index
/// ([`Instant::of_image`]); an instant off the grid has no run (#35 step 25).
///
/// A run, not an instant per image, so that a session showing every image in turn, the common
/// case, is one entry however long it lasts; a dropped, held, repeated or sought image starts the
/// next. A run holds its setup's context, so that a run drained from the log
/// ([`ShownLog::drain`]) says alone what made its images.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// The setup the images were rendered under ([`ShownLog::set_up`]).
    setup: Setup,
    /// The context the images were rendered in: their setup's.
    context: RenderContext,
    /// The first image shown.
    first: ImageIndex,
    /// The last image shown: `first` or after it.
    last: ImageIndex,
}

impl Run {
    /// The setup the images were rendered under ([`ShownLog::set_up`]), so that a replay renders
    /// them with that setup's boxes and image size.
    #[must_use]
    pub const fn setup(&self) -> Setup {
        self.setup
    }

    /// The context the images were rendered in: their setup's.
    #[must_use]
    pub const fn context(&self) -> RenderContext {
        self.context
    }

    /// The first image shown.
    #[must_use]
    pub const fn first(&self) -> ImageIndex {
        self.first
    }

    /// The last image shown, `first` or after it.
    #[must_use]
    pub const fn last(&self) -> ImageIndex {
        self.last
    }

    /// The instant of each image of the run, in the order shown.
    pub fn instants(&self) -> impl Iterator<Item = Instant> {
        let context = self.context;
        (self.first.0..=self.last.0).map(move |index| context.instant_of(ImageIndex(index)))
    }
}

/// An image shown ([`ShownLog::images`]): its setup, its context and its instant, what an
/// offline render needs, with the setup's boxes and image size, to give its bits again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownImage {
    /// The setup it was rendered under.
    setup: Setup,
    /// The context it was rendered in: its setup's.
    context: RenderContext,
    /// Its instant.
    at: Instant,
}

impl ShownImage {
    /// The setup it was rendered under.
    #[must_use]
    pub const fn setup(&self) -> Setup {
        self.setup
    }

    /// The context it was rendered in: its setup's.
    #[must_use]
    pub const fn context(&self) -> RenderContext {
        self.context
    }

    /// Its instant.
    #[must_use]
    pub const fn at(&self) -> Instant {
        self.at
    }
}

/// Each setup a log holds and the context it renders in, setups increasing.
type Contexts = Vec<(Setup, RenderContext)>;

/// The images a live host showed, in order, as runs ([`Run`]), and its setups.
///
/// It holds when each image was shown, and under which setup it was rendered
/// ([`ShownLog::set_up`]), not what the boxes or the image size were: what each setup made,
/// like any change of the patch, is an event, logged with the instant of the image shown when
/// it happened by the events' own log (`spec/visual-design.md`, section 17, #35 step 15), which
/// a replay reads with this one.
///
/// A host names the setup an image was rendered under when it logs it shown
/// ([`ShownLog::record`]): an image rendered ahead, still queued when the next setup comes, is
/// logged under its own setup and context, not the one current when it reaches the screen.
///
/// # Memory
///
/// The log grows only when a run starts ([`ShownLog::record`] says when) or a setup is made, by a fallible reservation: an image or a
/// setup the memory cannot log is counted ([`ShownLog::lost`]), never a panic, so that a replay
/// knows it is incomplete; and no run then spans the gap. A run takes 40 bytes and a setup 24:
/// a host showing a held or dropped image at every refresh of a 240 Hz display logs at most 240
/// runs a second, 34.6 MB an hour. A host bounds it by draining the runs ([`ShownLog::drain`])
/// as often as it stores or sends them: draining keeps the room reserved, so a log drained
/// before it fills logs every later run without the heap.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ShownLog {
    /// The runs, in the order shown, since the last drain.
    runs: Vec<Run>,
    /// Each setup logged: its number and its context, numbers increasing.
    contexts: Contexts,
    /// The images and setups shown that the memory could not log, or logged under a setup the
    /// log does not hold.
    lost: u64,
    /// The last setup ([`ShownLog::set_up`]); 0 before the first.
    setup: Setup,
    /// Whether something was lost since the last run started: the next image then starts a run,
    /// so that no run spans what was lost.
    broken: bool,
}

impl ShownLog {
    /// An empty log.
    #[must_use]
    pub const fn new() -> Self {
        Self::empty()
    }

    /// [`ShownLog::new`]'s body, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    const fn empty() -> Self {
        Self {
            runs: Vec::new(),
            contexts: Vec::new(),
            lost: 0,
            setup: Setup(0),
            broken: false,
        }
    }

    /// Logs the next setup, which renders in `context` ([`ShownLog::last_setup`], numbered as
    /// [`Setup`] says). The image size or the boxes may differ from here on, so no run spans two
    /// setups.
    pub fn set_up(&mut self, context: RenderContext) {
        self.set_up_with(context, |contexts| contexts.try_reserve(1));
    }

    /// [`ShownLog::set_up`], the setup's room reserved by `reserve`: the seam through which the
    /// tests refuse it, as a full memory would.
    fn set_up_with(
        &mut self,
        context: RenderContext,
        reserve: fn(&mut Contexts) -> Result<(), TryReserveError>,
    ) {
        self.setup = self.setup.next();
        match reserve(&mut self.contexts) {
            Ok(()) => self.contexts.push((self.setup, context)),
            Err(_) => self.lose(),
        }
    }

    /// The last setup ([`ShownLog::set_up`]), 0 before the first: what a host gives
    /// [`ShownLog::record`] for an image it renders now.
    #[must_use]
    pub const fn last_setup(&self) -> Setup {
        self.setup
    }

    /// Logs image `index` as shown, rendered under setup `setup`: the last run grows when the
    /// image follows its last one under the same setup, nothing lost since, else a run starts.
    /// An image of a setup the log does not hold (never made, or lost) is counted lost.
    pub fn record(&mut self, setup: Setup, index: ImageIndex) {
        self.record_with(setup, index, |runs| runs.try_reserve(1));
    }

    /// [`ShownLog::record`], a run's room reserved by `reserve`: the seam through which the
    /// tests refuse it, as a full memory would, which no test machine reaches otherwise.
    fn record_with(
        &mut self,
        setup: Setup,
        index: ImageIndex,
        reserve: fn(&mut Vec<Run>) -> Result<(), TryReserveError>,
    ) {
        let held = self
            .contexts
            .binary_search_by_key(&setup, |&(held, _)| held)
            .ok()
            .and_then(|found| self.contexts.get(found));
        let Some(&(_, context)) = held else {
            self.lose();
            return;
        };
        if !self.broken
            && let Some(run) = self.runs.last_mut()
            && run.setup == setup
            && run.last.0.checked_add(1) == Some(index.0)
        {
            run.last = index;
            return;
        }
        match reserve(&mut self.runs) {
            Ok(()) => {
                self.runs.push(Run {
                    setup,
                    context,
                    first: index,
                    last: index,
                });
                self.broken = false;
            }
            Err(_) => self.lose(),
        }
    }

    /// Counts something the log could not hold, and keeps the next image from growing a run
    /// across it.
    const fn lose(&mut self) {
        self.lost = self.lost.saturating_add(1);
        self.broken = true;
    }

    /// The runs, in the order shown, since the last drain.
    #[must_use]
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// Takes the runs out of the log, in the order shown, for a host to store or send; the room
    /// they took stays reserved, so that the runs logged next need no heap until they outgrow
    /// it. The next image shown starts a run.
    pub fn drain(&mut self) -> impl Iterator<Item = Run> + '_ {
        self.runs.drain(..)
    }

    /// The images and setups the log could not hold (the memory refused them, or an image named
    /// a setup it does not hold): a replay of a log with any is incomplete.
    #[must_use]
    pub const fn lost(&self) -> u64 {
        self.lost
    }

    /// Each image shown since the last drain, in order ([`ShownImage`]).
    pub fn images(&self) -> impl Iterator<Item = ShownImage> {
        self.runs.iter().flat_map(|run| {
            let (setup, context) = (run.setup, run.context);
            run.instants()
                .map(move |at| ShownImage { setup, context, at })
        })
    }
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
