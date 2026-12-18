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
/// case, is one entry however long it lasts, its held images logged once ([`ShownLog::record`]);
/// a dropped, repeated or sought image starts the next. A run holds its setup's context, so
/// that a run drained from the log ([`ShownLog::drain`]) says alone what made its images, and
/// what the log lost just before it ([`Run::lost_before`]), so that a replay knows where its
/// gaps are.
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
    /// The images and setups lost between the run before and this one.
    lost_before: u64,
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

    /// The images and setups the log lost between the run before and this one ([`ShownLog::lost`]
    /// counts them all): 0 when none was, so that a replay knows where its gaps are.
    #[must_use]
    pub const fn lost_before(&self) -> u64 {
        self.lost_before
    }

    /// The instant of each image of the run, in the order shown.
    pub fn instants(&self) -> impl Iterator<Item = Instant> {
        let context = self.context;
        (self.first.0..=self.last.0).map(move |index| context.instant_of(ImageIndex(index)))
    }
}

/// What a log gives back of a session, in order ([`ShownLog::images`]): each image shown, and
/// each gap where the log lost images or setups, so that a replay knows not only that it is
/// incomplete but where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Shown {
    /// An image shown.
    Image(ShownImage),
    /// A gap: the number of images and setups the log lost there (one or more).
    Lost(u64),
}

/// An image shown ([`Shown::Image`]): its setup, its context and its instant, what an offline
/// render needs, with the setup's boxes and image size, to give its bits again.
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
/// The log grows only when a run starts ([`ShownLog::record`] says when) or a setup is made, by
/// a fallible reservation, `size_of::<Run>()` bytes a run and `size_of::<(Setup,
/// RenderContext)>()` a setup: at most one run each time the display refreshes. An image or a
/// setup the memory cannot log is counted, never a panic, and the next run says how many were
/// lost before it ([`Run::lost_before`]), so that a replay knows where the log is incomplete;
/// no run spans the gap. A run grows without the heap; a reservation the memory refuses is not
/// tried smaller (each smaller one would copy the whole log on the way to the screen), so that
/// from there each run that starts is counted lost until the host drains the runs
/// ([`ShownLog::drain`], through its view [`View::drain_log`](crate::View::drain_log)). A host
/// bounds the runs by draining them as often as it stores or sends them: draining keeps their
/// room reserved, so a log drained before it fills logs every later run without the heap. The
/// setups' contexts are not drained: the log keeps one per setup for as long as it lives, so a
/// session that sets up often grows by one context each time, however often it is drained.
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
    /// The images and setups lost since the last run started: the next image then starts a run,
    /// which carries the count, so that no run spans what was lost and a replay knows where.
    pending: u64,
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
            pending: 0,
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

    /// Logs image `index` as shown, rendered under setup `setup`. When nothing was lost since the
    /// last run started and the image is of that run's setup, an image held (the run's last one
    /// again) logs nothing more, being the same image, the same bits, and an image that follows
    /// the run's last one grows the run; any other image starts a run. An image of a setup the
    /// log does not hold (never made, or lost) is counted lost.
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
        if self.pending == 0
            && let Some(run) = self.runs.last_mut()
            && run.setup == setup
        {
            // A held image: the same image of the same setup, the same bits, logged once.
            if run.last == index {
                return;
            }
            if run.last.0.checked_add(1) == Some(index.0) {
                run.last = index;
                return;
            }
        }
        match reserve(&mut self.runs) {
            Ok(()) => {
                self.runs.push(Run {
                    setup,
                    context,
                    first: index,
                    last: index,
                    lost_before: self.pending,
                });
                self.pending = 0;
            }
            Err(_) => self.lose(),
        }
    }

    /// Counts something the log could not hold, and keeps the next image from growing a run
    /// across it: the next run carries the count.
    const fn lose(&mut self) {
        self.lost = self.lost.saturating_add(1);
        self.pending = self.pending.saturating_add(1);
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

    /// Each image shown since the last drain, in order, and each gap where the log lost images
    /// or setups ([`Shown`]): a gap before the run it precedes, and one at the end for what was
    /// lost since the last run started.
    pub fn images(&self) -> impl Iterator<Item = Shown> {
        self.runs
            .iter()
            .flat_map(|run| {
                let (setup, context) = (run.setup, run.context);
                gap(run.lost_before).into_iter().chain(
                    run.instants()
                        .map(move |at| Shown::Image(ShownImage { setup, context, at })),
                )
            })
            .chain(gap(self.pending))
    }
}

/// A gap of `lost` images and setups, none when `lost` is 0.
fn gap(lost: u64) -> Option<Shown> {
    (lost > 0).then_some(Shown::Lost(lost))
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
