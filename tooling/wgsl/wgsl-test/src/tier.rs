//! The proof tier a shader declares: one line of its file's leading comments,
//! `// tier: <name>`, read by every tool from the file itself, so that the declaration
//! travels with the source to every host and no list kept elsewhere can disagree with it.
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

/// The first comment of `line`, if it holds one: the byte where its marker (`//` or `/*`)
/// starts, its text after the marker (and, for another form than the declaration's, any
/// further `/`, `!` or `*`, and a block comment's `*/`), trimmed, and whether it is the declaration's own form, a `//` comment
/// opening the line that is neither `///`, `//!` nor `//*`. WGSL has no string literals, so these
/// markers always open a comment.
fn comment(line: &str) -> Option<(usize, &str, bool)> {
    let at = [line.find("//"), line.find("/*")]
        .into_iter()
        .flatten()
        .min()?;
    let (before, from) = line.split_at(at);
    let line_comment = from.starts_with("//");
    let rest = from.get(2..).unwrap_or_default();
    let own = line_comment && before.trim().is_empty() && !rest.starts_with(['/', '!', '*']);
    let text = if own {
        rest.trim()
    } else if line_comment {
        rest.trim_start_matches(['/', '!', '*']).trim()
    } else {
        let text = rest.trim_start_matches('*').trim();
        text.strip_suffix("*/").map_or(text, str::trim_end)
    };
    Some((at, text, own))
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
        for (index, line) in source.split('\n').enumerate() {
            let number = u32::try_from(index.saturating_add(1)).unwrap_or(u32::MAX);
            // A byte order mark opens no line of code: naga refuses it on its own terms.
            let line = if index == 0 {
                line.strip_prefix('\u{feff}').unwrap_or(line)
            } else {
                line
            };
            let found = comment(line);
            // Any `//` comment opening the line keeps the header open, as before the tier.
            if !line.trim_start().starts_with("//") && !line.trim().is_empty() {
                in_header = false;
            }
            let Some((start, text, own)) = found else {
                continue;
            };
            if !names_a_tier(text) {
                continue;
            }
            // Where the comment starts: the line's own column, in bytes as naga counts.
            let column = u32::try_from(start.saturating_add(1)).unwrap_or(u32::MAX);
            let at = Some(Location::at(number, column));
            if !own {
                let written = line.get(start..).unwrap_or_default().trim_end();
                return Err(tier_refused(
                    at,
                    &format!("\"{written}\" declares no tier: {}", expected()),
                ));
            }
            if !in_header {
                return Err(tier_refused(
                    at,
                    "a tier declared after the file's first line that is neither blank nor a `//` \
                     comment: declare it in the `//` comments that open the file",
                ));
            }
            let tier = text
                .strip_prefix(KEY)
                .and_then(|rest| rest.strip_prefix(": "))
                .and_then(Self::named)
                .ok_or_else(|| tier_refused(at, &malformed(text)))?;
            if declared.is_some() {
                return Err(tier_refused(at, "a second tier declared: declare one"));
            }
            declared = Some(tier);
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
