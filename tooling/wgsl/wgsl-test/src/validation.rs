//! Validation of a WGSL source with naga: parsed, then validated as a module, the first
//! problem reported as one line with its position.
//!
//! A thin layer: naga parses and validates; this module only chooses its settings (every
//! rule, naga's default capabilities), picks naga's narrowest position, and shapes its
//! message into one escaped, bounded line.

use core::error::Error;
use core::fmt;

use naga::valid::{Capabilities, ModuleInfo, ValidationFlags, Validator};
use naga::{Block, Module, Span, Statement};

use crate::depth::{
    Breadth, Construct, Counted, Deep, Depth, Spawn, Stack, counted, on_deep_stack, spawned,
};
use crate::safe::safe_message;

#[cfg(test)]
#[path = "validation_tests.rs"]
mod tests;

/// Where a problem lies in a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    /// The line, from 1, counted at each line feed (`\n`), as naga counts them: a carriage
    /// return alone starts no line.
    line: u32,
    /// The column, from 1, counted in bytes of UTF-8 (naga's unit).
    column: u32,
}

impl Location {
    /// The place at `line` and `column`.
    pub(crate) const fn at(line: u32, column: u32) -> Self {
        Self { line, column }
    }

    /// The line, from 1, counted at each line feed (`\n`), as naga counts them: a carriage
    /// return alone starts no line.
    #[must_use]
    pub const fn line(self) -> u32 {
        self.line
    }

    /// The column, from 1, counted in bytes of UTF-8 from the start of the line (naga's
    /// unit), so that a character beyond ASCII before it counts for each of its bytes.
    #[must_use]
    pub const fn column(self) -> u32 {
        self.column
    }
}

impl From<naga::SourceLocation> for Location {
    fn from(location: naga::SourceLocation) -> Self {
        Self {
            line: location.line_number,
            column: location.line_position,
        }
    }
}

/// What refused a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    /// The source is longer than naga can address: its positions are 32-bit offsets.
    Size,
    /// The source is deeper than naga can read without exhausting its stack, refused before
    /// naga reads it: an expression, a chain of `else if`, or declarations and type
    /// constructors past their limit.
    Depth,
    /// The source is broader than naga reads in a bounded time, refused before naga reads it:
    /// more functions, or more tokens in one function's body or in the module outside every
    /// function, than its [`Breadth`] allows.
    Breadth,
    /// The system refused the thread naga reads a source on, whose stack the levels the source
    /// reaches size ([`Depth::stack`](crate::Depth::stack) gives the most a source within its
    /// depth is given).
    Thread,
    /// The source is not WGSL: naga's parser refused it.
    Parse,
    /// The source parses, but the module breaks a rule of WGSL: naga's validator refused it.
    Validation,
    /// naga panicked while it parsed or validated the source: a bug of naga, refused with
    /// the message of its panic rather than unwound through the caller.
    Panic,
    /// The file declares no proof tier, or declares one otherwise than as written
    /// ([`Tier::of`](crate::Tier::of)): refused by the command line before naga reads it, and
    /// by [`Kernel::new`](crate::Kernel::new), where a source may declare none, after its depth
    /// and breadth are scanned.
    Tier,
}

impl Stage {
    /// The words that say it in a report.
    const fn words(self) -> &'static str {
        match self {
            Self::Size => "too large",
            Self::Depth => "too deep",
            Self::Breadth => "too broad",
            Self::Thread => "no thread",
            Self::Parse => "parse error",
            Self::Validation => "invalid",
            Self::Panic => "naga panicked",
            Self::Tier => "tier",
        }
    }
}

/// Why a source is not accepted: the first problem found, its [`Stage`].
///
/// The harness's own refusals come before naga reads it ([`Stage::Size`], [`Stage::Depth`],
/// [`Stage::Breadth`]), or are of its thread ([`Stage::Thread`], which says nothing of the
/// source); naga's follow ([`Stage::Parse`], [`Stage::Validation`]).
///
/// Shown on one line, `<line>:<column>: <stage>: <message>` (the position left out when
/// none is known), the message being naga's with the causes it chains, or the harness's own,
/// made safe to show (escaped and bounded, by the project's rule of
/// spec/safe-message-vectors.json), so that a source can neither drive the terminal nor
/// forge a second line.
#[derive(Clone, PartialEq, Eq)]
pub struct Invalid {
    /// What refused the source.
    stage: Stage,
    /// Where, when known: naga's position, or the token past the depth or breadth limit.
    location: Option<Location>,
    /// naga's message and its causes, escaped and bounded.
    message: String,
}

impl Invalid {
    /// What refused the source.
    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.stage
    }

    /// Where the problem lies, when known: naga's position, or the token past the depth or
    /// breadth limit.
    #[must_use]
    pub const fn location(&self) -> Option<Location> {
        self.location
    }

    /// naga's message and the causes it chains, joined by `: `, for [`Stage::Parse`] and
    /// [`Stage::Validation`], the harness's own otherwise; escaped and bounded.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The refusal of the file named `file`, on one line: `<file>:<line>:<column>:
    /// <stage>: <message>`, or `<file>: <stage>: <message>` without a position, the name
    /// made safe to show as the message is.
    #[must_use]
    pub fn of_file(&self, file: &str) -> String {
        let gap = if self.location.is_some() { "" } else { " " };
        format!("{}:{gap}{self}", safe_message(file))
    }
}

/// As it is shown: a failed test prints its error's `Debug`.
impl fmt::Debug for Invalid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl fmt::Display for Invalid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(location) = self.location {
            write!(formatter, "{}:{}: ", location.line, location.column)?;
        }
        write!(formatter, "{}: {}", self.stage.words(), self.message)
    }
}

impl Error for Invalid {}

/// A [`Stage::Tier`] refusal at `location`, for `message`, made safe to show.
pub(crate) fn tier_refused(location: Option<Location>, message: &str) -> Invalid {
    Invalid {
        stage: Stage::Tier,
        location,
        message: safe_message(message),
    }
}

/// The most bytes of a source naga addresses: its positions are 32-bit offsets. The one
/// bound of a source's size, which [`validate`] and the command line both refuse past
/// (`cli::MAX_SOURCE_BYTES`).
pub(crate) const MOST_ADDRESSABLE: u64 = 0xffff_ffff;

/// What a source past [`MOST_ADDRESSABLE`] is said to be, in [`validate`]'s refusal and the
/// command line's alike.
pub(crate) const UNADDRESSABLE: &str = "more than naga's 32-bit positions address";

/// Checks that a source of `bytes` bytes can be addressed by naga, whose positions are
/// 32-bit offsets.
///
/// # Errors
///
/// Returns a [`Stage::Size`] refusal when it holds more than [`MOST_ADDRESSABLE`] bytes.
fn addressable(bytes: u64) -> Result<(), Invalid> {
    if bytes > MOST_ADDRESSABLE {
        return Err(Invalid {
            stage: Stage::Size,
            location: None,
            message: format!("{bytes} bytes, {UNADDRESSABLE}"),
        });
    }
    Ok(())
}

/// Checks that `source` is a valid WGSL module, as wgpu's naga parses and validates it.
///
/// Every rule of naga's validator is checked (`ValidationFlags::all`), under naga's default
/// capabilities (multisampled shading and cube array textures), so that a shader asking
/// for an optional feature of a device is refused. They are not all of WebGPU's core:
/// naga leaves out external textures (`texture_external`), which a shader of WebGPU may
/// use and this refuses. A loop with no way out is refused too, a rule of WGSL naga's validator
/// does not check: "Some obviously infinite loops have an empty behavior set, and are
/// therefore invalid" (the WGSL specification, "Statements Behavior Analysis").
///
/// naga reads it on a thread of its own, whose stack is sized from the levels the source reaches,
/// at least 2 MiB ([`Depth::stack`] gives the most a source within the depth is given; each
/// construct measured at most half the stack of the levels it counts), so that no source within the
/// depth exhausts the caller's: each source that once did is validated in a process of its own by
/// the crate's tests (`tests/depth.rs`), beside a control that aborts without the scan. The depth
/// bounds the stack, and [`Breadth::DEFAULT`] the time: naga's parse grows with the square of a
/// source's functions and of a function's expressions (the WGSL tools workspace's README,
/// "Measurements").
///
/// # Errors
///
/// Returns the first problem: a source too large for naga's 32-bit positions
/// ([`Stage::Size`], refused before naga reads it), too deep for naga's stack
/// ([`Stage::Depth`], refused before naga reads it too), a parse error ([`Stage::Parse`]),
/// or a rule of the module broken ([`Stage::Validation`]); and [`Stage::Thread`] when the
/// system refuses the thread.
pub fn validate(source: &str) -> Result<(), Invalid> {
    validate_within(source, Depth::DEFAULT, Breadth::DEFAULT)
}

/// [`validate`], for a source at most `depth` deep and `breadth` broad instead of
/// [`Depth::DEFAULT`] and [`Breadth::DEFAULT`]: deeper sources read on a larger stack,
/// broader ones in a longer time.
///
/// # Errors
///
/// Returns what [`validate`] returns, [`Stage::Depth`] past `depth` and
/// [`Stage::Breadth`] past `breadth`.
pub fn validate_within(source: &str, depth: Depth, breadth: Breadth) -> Result<(), Invalid> {
    validate_spawned(source, depth, breadth, spawned)
}

/// [`validate_within`], its thread started by `spawn`.
///
/// # Errors
///
/// Returns what [`validate_within`] returns, [`Stage::Thread`] when `spawn` refuses.
fn validate_spawned(
    source: &str,
    depth: Depth,
    breadth: Breadth,
    spawn: Spawn,
) -> Result<(), Invalid> {
    checked_spawned(source, depth, breadth, spawn, |_, _| ())
}

/// What `after` computes from the module naga makes of `source` and the scan's counts of it
/// ([`Counted`]) once it is scanned within `depth` and `breadth`, parsed and validated on a thread whose stack the levels it reaches
/// size, started by `spawn`: the one path of [`validate_within`] and
/// [`naga_height_within`](crate::naga_height_within). The module never leaves that thread:
/// it is dropped there, by a recursion as deep as its tree, so that a caller on a small
/// stack is never asked for it (finding C4b-01 of pass 4b of the fourth deep review of the
/// WGSL trains' catch-up).
///
/// # Errors
///
/// Returns what [`validate_within`] returns, [`Stage::Thread`] when `spawn` refuses.
pub(crate) fn checked_spawned<T: Send>(
    source: &str,
    depth: Depth,
    breadth: Breadth,
    spawn: Spawn,
    after: fn(&Module, Counted) -> T,
) -> Result<T, Invalid> {
    let counted = scanned_counted(source, depth, breadth)?;
    let reached = Stack::of(counted.reached);
    // Replaced by the validation's outcome, as the thread's work stores it: an error until
    // then, never a validation it has not made.
    let mut outcome = Err(Invalid {
        stage: Stage::Thread,
        location: None,
        message: UNRUN.to_owned(),
    });
    on_deep_stack(
        reached,
        &mut || {
            outcome = naga_checked(source).map(|(module, _)| after(&module, counted));
        },
        spawn,
    )
    .map_err(|why| Invalid {
        stage: Stage::Thread,
        location: None,
        message: thread_refused(reached.bytes(), &why),
    })?;
    outcome
}

/// Checks, on the caller's thread and before naga reads it, that naga can address `source` and that
/// it is no deeper than `depth` and no broader than `breadth` (the scan has no recursion); returns
/// the stack naga's thread is given for it, the levels it reaches ([`counted`]), at least
/// [`FLOOR`](crate::depth::FLOOR): an ordinary shader reserves a few MiB of stack, not the depth's.
///
/// # Errors
///
/// Returns [`Stage::Size`], [`Stage::Depth`] or [`Stage::Breadth`] for the first limit the
/// source passes.
pub(crate) fn scanned(source: &str, depth: Depth, breadth: Breadth) -> Result<Stack, Invalid> {
    scanned_counted(source, depth, breadth).map(|counted| Stack::of(counted.reached))
}

/// [`scanned`], with every count the scan keeps ([`Counted`]).
///
/// # Errors
///
/// Returns what [`scanned`] returns.
pub(crate) fn scanned_counted(
    source: &str,
    depth: Depth,
    breadth: Breadth,
) -> Result<Counted, Invalid> {
    addressable(u64::try_from(source.len()).unwrap_or(u64::MAX))?;
    counted(source, depth.levels(), breadth).map_err(|deep| too_deep(source, deep))
}

/// What a value a work stores its result in holds until the work runs: an error, never a
/// success, so that a change that skips the work fails instead of passing.
pub(crate) const UNRUN: &str = "the work did not run";

/// What a refusal of naga's thread, of `stack` bytes, for `why`, says: one safe line.
pub(crate) fn thread_refused(stack: usize, why: &str) -> String {
    safe_message(&format!(
        "the system refused a thread of {stack} bytes of stack for naga: {why}"
    ))
}

/// What naga makes of `source`, already scanned ([`scanned`]): the module and what its
/// validator learned of it, a panic of naga refused ([`caught`]), and a loop with no way
/// out refused as WGSL refuses it. On the thread of [`on_deep_stack`] its caller runs it on.
///
/// # Errors
///
/// Returns [`Stage::Parse`], [`Stage::Validation`] or [`Stage::Panic`].
pub(crate) fn naga_checked(source: &str) -> Result<(Module, ModuleInfo), Invalid> {
    // Replaced by what naga made of the source, as the work stores it.
    let mut made = Err(Invalid {
        stage: Stage::Panic,
        location: None,
        message: UNRUN.to_owned(),
    });
    caught(&mut || made = by_naga(source))?;
    let (module, info) = made?;
    endless(&module).map_or_else(
        || Ok((module, info)),
        |span| {
            Err(Invalid {
                stage: Stage::Validation,
                location: Some(Location::from(span.location(source))),
                message: ENDLESS.to_owned(),
            })
        },
    )
}

/// The module naga parses `source` into, and what its validator learns of it: naga's own
/// work, which [`caught`] runs.
///
/// # Errors
///
/// Returns naga's refusal: a parse error or a rule broken.
fn by_naga(source: &str) -> Result<(Module, ModuleInfo), Invalid> {
    let module = naga::front::wgsl::parse_str(source).map_err(|error| Invalid {
        stage: Stage::Parse,
        location: error.location(source).map(Location::from),
        message: one_line(&error),
    })?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::default())
        .validate(&module)
        .map_err(|error| {
            let at = narrowest(error.spans().map(|&(span, _)| span));
            Invalid {
                stage: Stage::Validation,
                location: at.map(|span| Location::from(span.location(source))),
                message: format!("{}{}", one_line(&error), excerpt(source, at)),
            }
        })?;
    Ok((module, info))
}

/// The source at `span`, as a refusal ends with it after `: at`, between backticks: its first line
/// only, made safe to show; nothing when there is no span or it holds no text. naga's messages name
/// what they refuse by their arena handles (`Function [0]`, `Some([3])`), which the source itself
/// says in its own words.
fn excerpt(source: &str, span: Option<Span>) -> String {
    span.and_then(Span::to_range)
        .and_then(|range| source.get(range))
        .and_then(|text| text.lines().next())
        .filter(|line| !line.trim().is_empty())
        .map_or_else(String::new, |line| format!(": at `{}`", safe_message(line)))
}

/// Runs `work`, naga's, and refuses a panic of it as [`Stage::Panic`], its message kept and
/// made safe, so that a bug of naga is one refusal of the source, never a panic of the
/// caller nor a line beyond the tool's one. Only naga's work is caught: a panic of the
/// harness's own code unwinds, as a bug of it should. Not generic, so that its one
/// instantiation is the one its tests cover: `work` stores its own result.
///
/// # Errors
///
/// Returns the panic, as [`Stage::Panic`].
fn caught(work: &mut dyn FnMut()) -> Result<(), Invalid> {
    std::panic::catch_unwind(core::panic::AssertUnwindSafe(work)).map_err(|panic| Invalid {
        stage: Stage::Panic,
        location: None,
        message: safe_message(
            panic
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
                .unwrap_or(NO_MESSAGE),
        ),
    })
}

/// What a panic whose payload is no text says.
const NO_MESSAGE: &str = "a panic with no message";

/// What a loop with no way out is refused for.
const ENDLESS: &str = "a loop with no way out (no break of its own, break if or return), which \
                       WGSL refuses as obviously infinite";

/// Where the first loop with no way out of `module` starts, in the source's order: a loop
/// with no `break if` whose body holds no way out ([`exits`]), in any function, called or not,
/// as WGSL's behavior analysis judges every function.
///
/// It equals that analysis for loops: a loop's behavior is empty exactly when no break of its
/// own and no return reach it; `discard` is no way out (its behavior is to go on), and a call
/// goes on too. naga's validator already refuses a return or this loop's break in the
/// `continuing` block, so the body alone is searched. Walked with a list of blocks, not by
/// recursion, so that it needs no stack whatever the depth.
fn endless(module: &Module) -> Option<Span> {
    let bodies = module
        .functions
        .iter()
        .map(|(_, function)| &function.body)
        .chain(module.entry_points.iter().map(|entry| &entry.function.body));
    let mut first: Option<Span> = None;
    for body in bodies {
        let mut pending: Vec<&Block> = vec![body];
        while let Some(block) = pending.pop() {
            for (statement, &span) in block.span_iter() {
                match statement {
                    Statement::Block(inner) => pending.push(inner),
                    Statement::If { accept, reject, .. } => pending.extend([accept, reject]),
                    Statement::Switch { cases, .. } => {
                        pending.extend(cases.iter().map(|case| &case.body));
                    }
                    Statement::Loop {
                        body: looped,
                        continuing,
                        break_if,
                    } => {
                        pending.extend([looped, continuing]);
                        if break_if.is_none() && !exits(looped) {
                            first = Some(earlier(first, span));
                        }
                    }
                    // No block of statements in them, so no loop.
                    Statement::Emit(_)
                    | Statement::Break
                    | Statement::Continue
                    | Statement::Return { .. }
                    | Statement::Kill
                    | Statement::ControlBarrier(_)
                    | Statement::MemoryBarrier(_)
                    | Statement::Store { .. }
                    | Statement::ImageStore { .. }
                    | Statement::Atomic { .. }
                    | Statement::ImageAtomic { .. }
                    | Statement::WorkGroupUniformLoad { .. }
                    | Statement::Call { .. }
                    | Statement::RayQuery { .. }
                    | Statement::RayPipelineFunction(_)
                    | Statement::SubgroupBallot { .. }
                    | Statement::SubgroupGather { .. }
                    | Statement::SubgroupCollectiveOperation { .. }
                    | Statement::CooperativeStore { .. } => {}
                }
            }
        }
    }
    first
}

/// The earlier in the source of `first`, if any, and `span`.
fn earlier(first: Option<Span>, span: Span) -> Span {
    let start = |of: Span| of.to_range().map_or(usize::MAX, |range| range.start);
    first
        .filter(|known| start(*known) <= start(span))
        .unwrap_or(span)
}

/// Whether the body of a loop holds a way out of it: a return at any depth, or a break of
/// its own, one in no loop or switch nested in it (those exit the nested one).
fn exits(body: &Block) -> bool {
    // Each block with whether a break in it is the loop's own.
    let mut pending: Vec<(&Block, bool)> = vec![(body, true)];
    while let Some((block, own)) = pending.pop() {
        for statement in block {
            match statement {
                Statement::Return { .. } => return true,
                Statement::Break if own => return true,
                Statement::Block(inner) => pending.push((inner, own)),
                Statement::If { accept, reject, .. } => {
                    pending.extend([(accept, own), (reject, own)]);
                }
                Statement::Switch { cases, .. } => {
                    pending.extend(cases.iter().map(|case| (&case.body, false)));
                }
                Statement::Loop {
                    body: looped,
                    continuing,
                    ..
                } => pending.extend([(looped, false), (continuing, false)]),
                // No block of statements in them, so no way out but those above.
                Statement::Emit(_)
                | Statement::Break
                | Statement::Continue
                | Statement::Kill
                | Statement::ControlBarrier(_)
                | Statement::MemoryBarrier(_)
                | Statement::Store { .. }
                | Statement::ImageStore { .. }
                | Statement::Atomic { .. }
                | Statement::ImageAtomic { .. }
                | Statement::WorkGroupUniformLoad { .. }
                | Statement::Call { .. }
                | Statement::RayQuery { .. }
                | Statement::RayPipelineFunction(_)
                | Statement::SubgroupBallot { .. }
                | Statement::SubgroupGather { .. }
                | Statement::SubgroupCollectiveOperation { .. }
                | Statement::CooperativeStore { .. } => {}
            }
        }
    }
    false
}

/// The refusal of `source` for being `deep` (or broad), at the token that passed the limit.
fn too_deep(source: &str, deep: Deep) -> Invalid {
    let (what, unit, past) = match deep.construct {
        Construct::Expression => (
            "an expression deeper than",
            " levels",
            "naga may exhaust its stack",
        ),
        Construct::ElseIf => (
            "a chain of `else if` longer than",
            " links",
            "naga may exhaust its stack",
        ),
        Construct::Declarations => (
            "more declarations and type constructors than",
            "",
            "naga may exhaust its stack",
        ),
        Construct::Braces => (
            "braces nested deeper than",
            " levels",
            "naga refuses the source",
        ),
        Construct::Functions => (
            "more functions than",
            "",
            "naga's parse slows with the square of them",
        ),
        Construct::Tokens => (
            "more tokens in one function's body or in the module outside every function than",
            "",
            "naga's parse slows with the square of them",
        ),
    };
    let stage = match deep.construct {
        Construct::Functions | Construct::Tokens => Stage::Breadth,
        Construct::Expression | Construct::ElseIf | Construct::Declarations | Construct::Braces => {
            Stage::Depth
        }
    };
    Invalid {
        stage,
        location: Some(location_of(source, deep.at)),
        message: format!("{what} {}{unit}, past which {past}", deep.limit),
    }
}

/// The line and column of byte `at` of `source`, as naga counts them: from 1, the column in
/// bytes.
fn location_of(source: &str, at: usize) -> Location {
    let before = source.get(..at).unwrap_or(source);
    let line_start = before
        .rfind('\n')
        .map_or(0, |newline| newline.saturating_add(1));
    let count = |value: usize| u32::try_from(value).unwrap_or(u32::MAX).saturating_add(1);
    Location {
        line: count(before.matches('\n').count()),
        column: count(before.len().saturating_sub(line_start)),
    }
}

/// The narrowest of `spans` that says where it lies, the last of the narrowest on a tie.
///
/// naga gives a validation error the spans of what holds the fault, most often from the
/// widest (the function) to the narrowest (the expression at fault), but not always (a
/// texture store gives its value's span before its statement's): the narrowest, measured,
/// is where to look.
fn narrowest(spans: impl Iterator<Item = Span>) -> Option<Span> {
    spans
        .filter_map(|span| span.to_range().map(|range| (range.len(), span)))
        .reduce(|kept, next| if next.0 <= kept.0 { next } else { kept })
        .map(|(_, span)| span)
}

/// `error` and the causes it chains, joined by `: `, made safe to show ([`safe_message`]).
fn one_line(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(next) = cause {
        text.push_str(": ");
        text.push_str(&next.to_string());
        cause = next.source();
    }
    safe_message(&text)
}
