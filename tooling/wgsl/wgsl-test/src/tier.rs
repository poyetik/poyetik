//! The proof tier a shader declares: one line of its file's leading comments,
//! `// tier: <name>`, read from the file itself, so that the declaration travels with the
//! source to every host and no list kept elsewhere can disagree with it. The command line's
//! `validate` and [`Kernel::new`](crate::Kernel::new) read it; the GPU renderer's own tests
//! of the library's shaders do not yet (roadmap #46 step 46).
//!
//! The names are written once, in [`Tier::name`]; every reading and every message takes
//! them from there.

use crate::validation::{Invalid, Location, tier_refused};

#[cfg(test)]
#[path = "tier_tests.rs"]
mod tests;

/// How far a shader's results are proven, as its file declares.
///
/// From the strongest to the weakest: a pipeline of several shaders is as strong as its
/// weakest ([`Tier::weakest`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Tier {
    /// The same bits on every target, compared bit for bit with a reference: a
    /// [`Tolerance`](crate::Tolerance) other than exact is refused by the checks of what it
    /// writes from values proven exact too (those the test put, or that kernels declaring
    /// this tier computed from them).
    Exact,
    /// Within a tolerance stated, with its derivation, before the run.
    Measured,
    /// Nothing promised of its results.
    NotGuaranteed,
}

/// What introduces the declaration, after `//` and any blanks.
const KEY: &str = "tier";

/// Whether the comment `text` names a tier, well or not: [`KEY`] in any case, an `s` or
/// not, then a colon after any blanks, so that `Tier:exact` and `tiers: exact` are refused as
/// malformed rather than read as prose.
fn names_a_tier(text: &str) -> bool {
    text.get(..KEY.len())
        .is_some_and(|key| key.eq_ignore_ascii_case(KEY))
        && text.get(KEY.len()..).is_some_and(|rest| {
            let rest = rest.strip_prefix(['s', 'S']).unwrap_or(rest).trim_start();
            rest.starts_with(':')
        })
}

/// A comment of a line: a `//` comment, a block comment, or the part of a block comment a
/// line holds when the comment spans lines.
struct Comment<'line> {
    /// The byte of the line where it starts: its marker, or the line's first byte when the
    /// line continues a block comment.
    start: usize,
    /// The comment as the line writes it, from its start to its end or the line's.
    written: &'line str,
    /// Whether it is the declaration's own form: a `//` comment opening the line outside any
    /// block comment, neither `///`, `//!` nor `//*`.
    own: bool,
}

/// The comments of `line`, in order; `open` is the nesting of block comments the line starts
/// in (WGSL's block comments nest), left as the nesting it ends in. WGSL has no string
/// literals, so `//` and `/*` outside a comment always open one, and a `//` inside a block
/// comment is its text.
fn comments<'line>(line: &'line str, open: &mut u32) -> Vec<Comment<'line>> {
    let mut found = Vec::new();
    let mut block = (*open > 0).then_some(0);
    let mut at = 0;
    while let Some(rest) = line.get(at..).filter(|rest| !rest.is_empty()) {
        if *open > 0 && rest.starts_with("*/") {
            *open = open.saturating_sub(1);
            at = at.saturating_add(2);
            if *open == 0
                && let Some(start) = block.take()
            {
                found.push(Comment {
                    start,
                    written: line.get(start..at).unwrap_or_default(),
                    own: false,
                });
            }
        } else if rest.starts_with("/*") {
            if *open == 0 {
                block = Some(at);
            }
            *open = open.saturating_add(1);
            at = at.saturating_add(2);
        } else if *open == 0 && rest.starts_with("//") {
            let opening = line
                .get(..at)
                .is_some_and(|before| before.trim().is_empty());
            let marked = rest
                .get(2..)
                .is_some_and(|after| after.starts_with(['/', '!', '*']));
            found.push(Comment {
                start: at,
                written: rest,
                own: opening && !marked,
            });
            return found;
        } else {
            at = at.saturating_add(rest.chars().next().map_or(1, char::len_utf8));
        }
    }
    if let Some(start) = block {
        found.push(Comment {
            start,
            written: line.get(start..).unwrap_or_default(),
            own: false,
        });
    }
    found
}

/// The pieces of the comment `written` that may name a tier, each with the byte it starts
/// at: the comment from its first character that is not a blank, then from each `//` or `/*`
/// inside it, so that `/* see // tier: exact */` names one. Each piece's text drops its
/// leading markers (`/`, `*`, `!`) and blanks, as a doc comment's ` * ` would.
fn pieces(written: &str) -> Vec<(usize, &str)> {
    let first = written.len().saturating_sub(written.trim_start().len());
    let mut starts = vec![first];
    starts.extend(
        written
            .match_indices("//")
            .chain(written.match_indices("/*"))
            .map(|(at, _)| at)
            .filter(|&at| at > first),
    );
    starts.sort_unstable();
    starts.dedup();
    starts
        .into_iter()
        .map(|at| {
            let text = written.get(at..).unwrap_or_default();
            (
                at,
                text.trim_start_matches(|mark: char| {
                    matches!(mark, '/' | '*' | '!') || mark.is_whitespace()
                }),
            )
        })
        .collect()
}

impl Tier {
    /// Each tier and the name its declaration writes, the strongest first.
    pub const NAMES: [(Self, &'static str); 3] = [
        (Self::Exact, Self::Exact.name()),
        (Self::Measured, Self::Measured.name()),
        (Self::NotGuaranteed, Self::NotGuaranteed.name()),
    ];

    /// The name its declaration writes: the one place the names are spelt.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Measured => "measured",
            Self::NotGuaranteed => "not-guaranteed",
        }
    }

    /// The tier named `name`, if one is.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(_, spelt)| *spelt == name)
            .map(|(tier, _)| *tier)
    }

    /// The weaker of the two: the tier of a pipeline of both.
    #[must_use]
    pub fn weakest(self, other: Self) -> Self {
        self.max(other)
    }

    /// The tier `source` declares.
    ///
    /// The declaration is one line of the comments that open the file (lines starting with
    /// `//` after any blanks, and blank lines), written `// tier: <name>`, the name one of
    /// [`Tier::NAMES`], one space after the colon and nothing after the name. A comment of
    /// any other form that names a tier (`///`, `//!`, `/* */`, a comment after code, `tiers:`)
    /// is refused at its column, never skipped.
    ///
    /// # Errors
    ///
    /// Returns a [`Stage::Tier`](crate::Stage::Tier) refusal, at the line concerned, when
    /// no line declares a tier, when a comment names one otherwise than as written above
    /// (another form of comment, another spelling, another name, something after it), at its
    /// column for another form of comment, when two lines declare
    /// one, or when the declaration comes after the first line that is neither blank nor a `//`
    /// comment (a block comment, `/* */`, ends the opening comments).
    pub fn of(source: &str) -> Result<Self, Invalid> {
        Self::declared(source)?
            .ok_or_else(|| tier_refused(None, &format!("no tier declared: {}", expected())))
    }

    /// The tier `source` declares, none if no comment line names one: what
    /// [`Kernel::new`](crate::Kernel::new) reads, a source written in a test needing none.
    ///
    /// # Errors
    ///
    /// Returns what [`Tier::of`] returns but for a source that declares no tier.
    pub(crate) fn declared(source: &str) -> Result<Option<Self>, Invalid> {
        let mut declared = None;
        let mut in_header = true;
        let mut open = 0_u32;
        for (index, line) in source.split('\n').enumerate() {
            let number = u32::try_from(index.saturating_add(1)).unwrap_or(u32::MAX);
            // A byte order mark opens no line of code: naga refuses it on its own terms, and
            // counts its three bytes in the line's columns.
            let (line, mark) = if index == 0
                && let Some(rest) = line.strip_prefix('\u{feff}')
            {
                (rest, '\u{feff}'.len_utf8())
            } else {
                (line, 0)
            };
            // Any `//` comment opening the line, outside a block comment, keeps the header
            // open, as before the tier.
            if (open != 0 || !line.trim_start().starts_with("//")) && !line.trim().is_empty() {
                in_header = false;
            }
            for comment in comments(line, &mut open) {
                for (offset, text) in pieces(comment.written) {
                    if !names_a_tier(text) {
                        continue;
                    }
                    // Where the piece starts, in bytes as naga counts them.
                    let byte = comment.start.saturating_add(offset).saturating_add(mark);
                    let column = u32::try_from(byte.saturating_add(1)).unwrap_or(u32::MAX);
                    let at = Some(Location::at(number, column));
                    if !comment.own || offset > 0 {
                        let written = comment.written.get(offset..).unwrap_or_default().trim_end();
                        return Err(tier_refused(
                            at,
                            &format!("\"{written}\" declares no tier: {}", expected()),
                        ));
                    }
                    if !in_header {
                        return Err(tier_refused(
                            at,
                            "a tier declared after the file's first line that is neither blank nor \
                             a `//` comment: declare it in the `//` comments that open the file",
                        ));
                    }
                    let own = comment.written.get(2..).unwrap_or_default().trim();
                    let tier = own
                        .strip_prefix(KEY)
                        .and_then(|rest| rest.strip_prefix(": "))
                        .and_then(Self::named)
                        .ok_or_else(|| tier_refused(at, &malformed(own)))?;
                    if declared.is_some() {
                        return Err(tier_refused(at, "a second tier declared: declare one"));
                    }
                    declared = Some(tier);
                }
            }
        }
        Ok(declared)
    }

    /// What may be said of values that `writer` (none: a kernel that declares no tier) wrote
    /// from inputs proven `inputs`: the weaker of the two, a writer that declares no tier
    /// weaker than any.
    pub(crate) fn of_values(writer: Option<Self>, inputs: Option<Self>) -> Option<Self> {
        writer
            .zip(inputs)
            .map(|(writer, inputs)| writer.weakest(inputs))
    }
}

/// What a comment line naming a tier otherwise than as written says.
fn malformed(text: &str) -> String {
    format!("\"// {text}\" declares no tier: {}", expected())
}

/// The forms a declaration takes.
fn expected() -> String {
    let names: Vec<String> = Tier::NAMES
        .iter()
        .map(|(_, name)| format!("\"// {KEY}: {name}\""))
        .collect();
    format!(
        "write one line of {} in the comments that open the file",
        names.join(", ")
    )
}
