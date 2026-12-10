//! The log of the images a live host shows (`spec/visual-design.md`, section 11): the instant of
//! each, in the order shown, so that an offline render of a live session gives the same images,
//! bit for bit, whatever the host's clock did (drops, repeats, seeks).

use alloc::collections::TryReserveError;
use alloc::vec::Vec;

use visual_core::{ImageIndex, Instant, RenderContext};

/// Images shown one after the other: every image from `first` to `last`, consecutive, at its
/// context's rate and under its shutter, under one setup.
///
/// A run, not an instant per image, so that a session showing every image in turn, the common
/// case, is one entry however long it lasts; a dropped, repeated or sought image starts the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// The setup the images were shown under ([`ShownLog::restart`]).
    setup: u64,
    /// The context the images were rendered in.
    context: RenderContext,
    /// The first image shown.
    first: ImageIndex,
    /// The last image shown: `first` or after it.
    last: ImageIndex,
}

impl Run {
    /// The setup the images were shown under: how many [`ShownLog::restart`] came before them,
    /// so that a replay renders them with that setup's boxes and image size.
    #[must_use]
    pub const fn setup(&self) -> u64 {
        self.setup
    }

    /// The context the images were rendered in.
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
        let rate = self.context.rate();
        (self.first.0..=self.last.0).map(move |index| Instant::of_image(rate, ImageIndex(index)))
    }
}

/// The images a live host showed, in order, as runs ([`Run`]).
///
/// It holds when each image was shown, and under which setup ([`ShownLog::restart`]), not what
/// the boxes or the image size were: what each setup made, like any change of the patch, is an
/// event, logged with the instant of the image shown when it happened by the events' own log
/// (`spec/visual-design.md`, section 17, #35 step 15), which a replay reads with this one.
///
/// It grows only when a run starts (the first image, or one that does not follow the last in the
/// same context), by a fallible reservation: an image the memory cannot log is counted
/// ([`ShownLog::lost`]), never a panic, so that a replay knows it is incomplete.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ShownLog {
    /// The runs, in the order shown.
    runs: Vec<Run>,
    /// The images shown that the memory could not log.
    lost: u64,
    /// The setups so far ([`ShownLog::restart`]).
    setups: u64,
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
            lost: 0,
            setups: 0,
        }
    }

    /// Starts the next setup: the image size or the boxes may differ from here on, so the next
    /// image logged starts a run, whatever its context.
    pub const fn restart(&mut self) {
        self.setups = self.setups.saturating_add(1);
    }

    /// Logs image `index`, shown in `context`: the last run grows when the image follows its
    /// last one in the same context and setup, else a run starts.
    pub fn record(&mut self, context: RenderContext, index: ImageIndex) {
        self.record_with(context, index, |runs| runs.try_reserve(1));
    }

    /// [`ShownLog::record`], a run's room reserved by `reserve`: the seam through which the
    /// tests refuse it, as a full memory would, which no test machine reaches otherwise.
    fn record_with(
        &mut self,
        context: RenderContext,
        index: ImageIndex,
        reserve: fn(&mut Vec<Run>) -> Result<(), TryReserveError>,
    ) {
        if let Some(run) = self.runs.last_mut()
            && run.setup == self.setups
            && run.context == context
            && run.last.0.checked_add(1) == Some(index.0)
        {
            run.last = index;
            return;
        }
        let run = Run {
            setup: self.setups,
            context,
            first: index,
            last: index,
        };
        match reserve(&mut self.runs) {
            Ok(()) => self.runs.push(run),
            Err(_) => self.lost = self.lost.saturating_add(1),
        }
    }

    /// The runs, in the order shown.
    #[must_use]
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// The images shown that the memory could not log: a replay of a log with any is
    /// incomplete.
    #[must_use]
    pub const fn lost(&self) -> u64 {
        self.lost
    }

    /// Each image shown, in order: its setup ([`Run::setup`]), its context and its instant, what
    /// an offline render needs, with the setup's boxes and image size, to give its bits again.
    pub fn shown(&self) -> impl Iterator<Item = (u64, RenderContext, Instant)> {
        self.runs.iter().flat_map(|run| {
            let (setup, context) = (run.setup, run.context);
            run.instants().map(move |at| (setup, context, at))
        })
    }
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
