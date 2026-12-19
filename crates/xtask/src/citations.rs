//! The citation gate: every roadmap step a versioned file cites exists on the board, and the
//! engine design's implementation order places every step of its card.

use alloc::collections::{BTreeMap, BTreeSet};
use core::ops::Range;

use crate::{
    logical_text::{joined, line_at, paragraphs},
    release::{CHANGELOG, released_heading},
    steps::{Failure, step_verdict},
    workspace::{Reading, sources_where},
};

/// The roadmap board, written only by `pnpm -w roadmap` (`apps/roadmap/`).
pub const ROADMAP_BOARD: &str = "apps/roadmap/board.json";

/// The tracked files the citation gate reads (git pathspecs): every kind of
/// [`SOURCE_KINDS`](crate::workspace::SOURCE_KINDS) a sentence can be written in, so every
/// one that can cite a roadmap step, the board included.
#[must_use]
pub fn citation_sources() -> Vec<&'static str> {
    sources_where(|kind| kind.reading != Reading::Nothing)
}

/// Whether each step of each card of `board` ([`ROADMAP_BOARD`]) is done, in order, by card
/// number, read from each step's `done`, `true` or `false`.
///
/// It reads only what it needs, in any layout, extra keys passed over: the roadmap's own
/// reader, which its build and every command run, refuses any other layout.
///
/// # Errors
///
/// Returns why the board cannot be read: not JSON, no list of cards, a card without its
/// number or its list of steps, a step whose `done` is not `true` or `false` (missing, or
/// `"true"`), each with the command that checks the board.
pub(crate) fn board_steps(board: &str) -> Result<BTreeMap<u64, Vec<BoardStep>>, Failure> {
    let json: serde_json::Value = serde_json::from_str(board).map_err(|error| {
        Failure::from(format!(
            "cannot read the roadmap board {ROADMAP_BOARD}: {error}"
        ))
    })?;
    json.get("cards")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            Failure::from(format!(
                "{ROADMAP_BOARD} lists no cards (see: pnpm -w roadmap validate)"
            ))
        })?
        .iter()
        .map(|card| {
            let id = card.get("id").and_then(serde_json::Value::as_u64);
            let steps = card.get("tasks").and_then(serde_json::Value::as_array);
            let (Some(id), Some(steps)) = (id, steps) else {
                return Err(Failure::from(format!(
                    "{ROADMAP_BOARD} holds a card without its number or its steps (see: pnpm -w \
                     roadmap validate)"
                )));
            };
            steps
                .iter()
                .map(|step| board_step(id, step))
                .collect::<Result<Vec<BoardStep>, Failure>>()
                .map(|read| (id, read))
        })
        .collect()
}

/// A step of a card of the board, as the citation gate reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BoardStep {
    /// Whether the step is done.
    pub(crate) done: bool,
    /// The review block the step belongs to, a number from 1; none when it is in none.
    pub(crate) block: Option<u64>,
}

/// The step `step` of the card `id` of the board: its `done`, `true` or `false`, and its
/// `block`, absent or a number from 1.
///
/// # Errors
///
/// Returns why the step cannot be read: a `done` that is not `true` or `false`, a `block`
/// present but not a number from 1 (`0`, a fraction, a string, `null`), with the command that
/// checks the board.
fn board_step(id: u64, step: &serde_json::Value) -> Result<BoardStep, Failure> {
    let done = step
        .get("done")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| {
            Failure::from(format!(
                "{ROADMAP_BOARD} holds a step of \u{23}{id} whose done is not true or false \
                 (see: pnpm -w roadmap validate)"
            ))
        })?;
    let block = step
        .get("block")
        .map(|block| {
            block.as_u64().filter(|block| *block >= 1).ok_or_else(|| {
                Failure::from(format!(
                    "{ROADMAP_BOARD} holds a step of \u{23}{id} whose block is not a number \
                         from 1 (see: pnpm -w roadmap validate)"
                ))
            })
        })
        .transpose()?;
    Ok(BoardStep { done, block })
}

/// The number `text` opens with, and the text after it.
pub(crate) fn leading_number(text: &str) -> Option<(u64, &str)> {
    let rest = text.trim_start_matches(|digit: char| digit.is_ascii_digit());
    // `rest` is a suffix of `text` by construction: what precedes it is the digits.
    let digits = text.strip_suffix(rest).unwrap_or_default();
    digits.parse().ok().map(|number| (number, rest))
}

/// The ways one step number follows another in a list of steps: the last is a range from
/// the number before it.
pub(crate) const STEP_SEPARATORS: [&str; 5] = [", and ", ", ", " and ", " or ", " to "];

/// The ways one step number follows another in the implementation order ([`order_problems`]):
/// [`STEP_SEPARATORS`] but `" or "`, since the order places every step it names.
pub(crate) const ORDER_SEPARATORS: [&str; 4] = [", and ", ", ", " and ", " to "];

/// The steps the list `text` opens with cites (`M`, then any of `separators`, such as
/// [`STEP_SEPARATORS`], and a number), and the text after it.
///
/// # Errors
///
/// Returns why the list cannot be read: a range that does not rise, or written with a dash.
pub(crate) fn step_list<'text>(
    text: &'text str,
    separators: &[&str],
) -> Result<(Vec<u64>, &'text str), String> {
    let (first, mut rest) =
        leading_number(text).ok_or_else(|| "a step without its number".to_owned())?;
    let mut steps = vec![first];
    let mut previous = first;
    while let Some((separator, (number, after))) = separators.iter().find_map(|separator| {
        rest.strip_prefix(separator)
            .and_then(leading_number)
            .map(|found| (*separator, found))
    }) {
        if separator == " to " {
            if number <= previous {
                return Err(format!(
                    "the range of steps {previous} to {number} does not rise"
                ));
            }
            steps.extend(previous.saturating_add(1)..=number);
        } else {
            steps.push(number);
        }
        previous = number;
        rest = after;
    }
    if rest
        .strip_prefix(['-', '–'])
        .is_some_and(|after| after.starts_with(|digit: char| digit.is_ascii_digit()))
    {
        return Err(format!(
            "a range of steps from {previous} written with a dash: write `{previous} to N`"
        ));
    }
    Ok((steps, rest))
}

/// A step a text cites: the offset of its card's `#` in the text, the card, the step.
pub(crate) type Cited = (usize, u64, u64);

/// The roadmap steps `line` cites, each (offset of its card's `#` in `line`, card, step),
/// and what in it the gate cannot read, each with the offset in `line` where it starts.
///
/// A step is cited as `#N step M` or `#N steps <list>` ([`step_list`]), with a comma,
/// spaces and an opening parenthesis allowed between them (`#N, step M`, `#N (step M`). On a line
/// of a spec opening with `**Step.**`, which must cite one, a list after `step` or `steps`
/// alone cites the card named last before it on the line. A card followed the same way by
/// `item`, `items`, `task` or `tasks` and a number is refused: a step is cited as a step.
/// Unless `released`, a card named as roadmap work ([`WORK_WORDS`] before it) and followed
/// by no step is refused too: a "not yet" names the step that ends it.
pub(crate) fn line_citations(line: &str, released: bool) -> (Vec<Cited>, Vec<(usize, String)>) {
    let step_line = line.trim_start().starts_with("**Step.**");
    let mut cited = Vec::new();
    let mut problems = Vec::new();
    let mut card = None;
    let mut rest = line;
    let mut before = ' ';
    while let Some(first) = rest.chars().next() {
        let at = line.len().saturating_sub(rest.len());
        let after_first = rest.get(first.len_utf8()..).unwrap_or_default();
        let ticket = (first == '#' && !before.is_alphanumeric() && before != '&')
            .then(|| leading_number(after_first))
            .flatten();
        let (named, list) = if let Some((number, after)) = ticket {
            card = Some((at, number));
            let follower = after.strip_prefix(',').unwrap_or(after);
            let follower = follower.trim_start_matches(' ');
            let follower = follower.strip_prefix('(').unwrap_or(follower);
            let Some(list) = ["steps ", "step "]
                .iter()
                .find_map(|word| follower.strip_prefix(word))
            else {
                if let Some((word, (step, _))) = ["items ", "item ", "tasks ", "task "]
                    .iter()
                    .find_map(|word| Some((word, leading_number(follower.strip_prefix(word)?)?)))
                {
                    problems.push((
                        at,
                        format!(
                            "#{number} {word}{step} cites no step: write `#{number} step {step}`"
                        ),
                    ));
                } else if !released && named_as_work(line, rest) {
                    problems.push((
                        at,
                        format!(
                            "cites #{number} without the step that ends it: write `#{number} \
                             step M`"
                        ),
                    ));
                }
                before = '0';
                rest = after;
                continue;
            };
            (Some((at, number)), list)
        } else if (before == ' ' || before == '(')
            && let Some(list) = ["steps ", "step "]
                .iter()
                .find_map(|word| rest.strip_prefix(word))
                .filter(|list| list.starts_with(|digit: char| digit.is_ascii_digit()))
        {
            if !step_line {
                before = first;
                rest = after_first;
                continue;
            }
            if card.is_none() {
                problems.push((
                    at,
                    format!(
                        "a step cited without its card: write `#N step {}`",
                        leading_number(list).map_or(0, |(number, _)| number)
                    ),
                ));
            }
            (card, list)
        } else {
            before = first;
            rest = after_first;
            continue;
        };
        match step_list(list, &STEP_SEPARATORS) {
            Ok((steps, after)) => {
                if let Some((card_at, number)) = named {
                    cited.extend(steps.into_iter().map(|step| (card_at, number, step)));
                }
                before = '0';
                rest = after;
            }
            Err(problem) => {
                problems.push((at, problem));
                before = '0';
                rest = list;
            }
        }
    }
    if step_line && cited.is_empty() && problems.is_empty() {
        problems.push((
            0,
            "a **Step.** line citing no roadmap step: write `#N step M`".to_owned(),
        ));
    }
    (cited, problems)
}

/// The specification written in decisions, which a sectioned one cites by decision.
pub(crate) const DECIDED_SPEC: &str = "engine-design.md";

/// The card whose steps the implementation order of [`DECIDED_SPEC`] places.
pub(crate) const ORDERED_CARD: u64 = 12;

/// The heading of the section of [`DECIDED_SPEC`] that places the steps of [`ORDERED_CARD`].
pub(crate) const ORDER_HEADING: &str = "## Implementation order";

/// What the implementation order of `spec` ([`DECIDED_SPEC`]'s text, at `path`) gets wrong
/// about the `steps` of [`ORDERED_CARD`]: it places each step but the first (the decisions
/// it follows) exactly once, each written in bold as `Step N` or `Steps <list>`
/// ([`step_list`] over [`ORDER_SEPARATORS`]), capitalized or not, outside any parenthesis of
/// its line, so that a step a note names in passing ("(needs **step 46**)") places nothing;
/// any other bold text opening with that word, a bold step inside a parenthesis, a bold
/// text left open, a step the card lacks and a section missing are refused. Every step not
/// done is in a review block (a done step is exempt, its block, or none, kept as it was),
/// and the blocks of the steps it places never fall along it: a step comes after every step
/// of an earlier block. Only the section under [`ORDER_HEADING`] is read, to the next `## `
/// heading.
pub(crate) fn order_problems(path: &str, spec: &str, steps: &[BoardStep]) -> Vec<String> {
    let mut lines = spec.split('\n').skip_while(|line| *line != ORDER_HEADING);
    if lines.next().is_none() {
        return vec![format!("{path}: holds no section `{ORDER_HEADING}`")];
    }
    let section = lines
        .take_while(|line| !line.starts_with("## "))
        .collect::<Vec<_>>()
        .join("\n");
    let parts: Vec<&str> = section.split("**").collect();
    if parts.len().is_multiple_of(2) {
        return vec![format!(
            "{path}: its implementation order opens a bold text it does not close"
        )];
    }
    let mut problems = Vec::new();
    let mut placed = BTreeMap::<u64, usize>::new();
    let mut along = Vec::new();
    for (index, bold) in parts.iter().enumerate().skip(1).step_by(2) {
        let Some(list) = ["Steps ", "steps ", "Step ", "step "]
            .iter()
            .find_map(|word| bold.strip_prefix(word))
        else {
            continue;
        };
        if inside_a_parenthesis(&parts.get(..index).unwrap_or_default().join("**")) {
            problems.push(format!(
                "{path}: its implementation order writes `**{bold}**` inside a parenthesis: a \
                 step is placed only in the order's own text, outside one"
            ));
            continue;
        }
        match step_list(list, &ORDER_SEPARATORS) {
            Ok((numbers, "")) => {
                for number in numbers {
                    let times = placed.entry(number).or_default();
                    *times = times.saturating_add(1);
                    along.push(number);
                }
            }
            _ => problems.push(format!(
                "{path}: its implementation order writes `**{bold}**`, not a list of steps"
            )),
        }
    }
    let card = ORDERED_CARD;
    let count = steps.len();
    let last = u64::try_from(count).unwrap_or(u64::MAX);
    for (&number, &times) in &placed {
        if number == 1 {
            problems.push(format!(
                "{path}: its implementation order names step 1 of #{card}, the decisions it \
                 follows"
            ));
        } else if number == 0 || number > last {
            problems.push(format!(
                "{path}: its implementation order names step {number}, but #{card} has {count} \
                 steps"
            ));
        } else if times > 1 {
            problems.push(format!(
                "{path}: its implementation order names step {number} of #{card} twice"
            ));
        }
    }
    problems.extend((2..=last).filter(|number| !placed.contains_key(number)).map(|number| {
        format!("{path}: its implementation order names no step {number} of #{card}: place it there")
    }));
    problems.extend(
        (1..=last)
            .zip(steps)
            .filter(|(_, step)| !step.done && step.block.is_none())
            .map(|(number, _)| {
                format!(
                    "{path}: #{card} step {number} is not done and in no review block: put it in \
                     the block its place in the order gives (see: pnpm -w roadmap help); a done \
                     step is exempt"
                )
            }),
    );
    problems.extend(falling_blocks(path, &along, steps));
    problems
}

/// Whether the text `before` a bold text of the implementation order leaves a parenthesis
/// of its last line open.
fn inside_a_parenthesis(before: &str) -> bool {
    let line = before.rsplit('\n').next().unwrap_or_default();
    line.matches('(').count() > line.matches(')').count()
}

/// Where the blocks of the steps the implementation order places, `along` it, fall: a step
/// of `steps` in a block placed after a step of a later block, each named with the last step
/// placed of the highest block so far; a step in no block is passed over.
fn falling_blocks(path: &str, along: &[u64], steps: &[BoardStep]) -> Vec<String> {
    let block_of = |number: u64| {
        usize::try_from(number)
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|position| steps.get(position))
            .and_then(|step| step.block)
    };
    let card = ORDERED_CARD;
    let mut highest: Option<(u64, u64)> = None;
    let mut problems = Vec::new();
    for &number in along {
        let Some(block) = block_of(number) else {
            continue;
        };
        match highest {
            Some((later, before)) if block < later => problems.push(format!(
                "{path}: its implementation order places step {number} of #{card}, in block \
                 {block}, after step {before}, in block {later}: a step comes after every step \
                 of an earlier block"
            )),
            _ => highest = Some((block, number)),
        }
    }
    problems
}

/// The specifications written in sections among `sources` (path and text), each cited as
/// `section N`, never by decision, the word of [`DECIDED_SPEC`]: every `spec/*.md` file but
/// [`DECIDED_SPEC`] that holds a heading `## N.` (`## ` then a number and a dot). Read from
/// the files, so that a specification is held from its first numbered section, without a
/// list to keep.
pub(crate) fn sectioned_specs(sources: &[(String, String)]) -> BTreeSet<&str> {
    sources
        .iter()
        .filter(|(path, text)| {
            path.strip_prefix("spec/").is_some_and(|name| {
                std::path::Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension == "md")
                    && name != DECIDED_SPEC
            }) && text.lines().any(numbered_heading)
        })
        .map(|(path, _)| path.as_str())
        .collect()
}

/// Whether `line` is a heading of a numbered section: `## `, a number, then a dot.
fn numbered_heading(line: &str) -> bool {
    line.strip_prefix("## ").is_some_and(|rest| {
        let after = rest.trim_start_matches(|digit: char| digit.is_ascii_digit());
        after.len() < rest.len() && after.starts_with('.')
    })
}

/// What may stand between a document's name and the part of it cited: code and link marks,
/// a comma, spaces.
pub(crate) const CITATION_MARKS: [char; 5] = ['`', ')', ']', ',', ' '];

/// The specification of `sectioned` ([`sectioned_specs`]) that `line`, of the file at
/// `path`, cites by decision, with the offset in `line` of the word: `decision N` or
/// `decisions N`, in any case (`Decision N`), right after that specification's name, from
/// any file; or, in a sectioned specification itself, not right after the name of another
/// one nor of [`DECIDED_SPEC`], that specification. A word that no number follows ("design
/// decisions") cites nothing.
pub(crate) fn decision_of_a_section<'spec>(
    path: &str,
    line: &str,
    sectioned: &BTreeSet<&'spec str>,
) -> Option<(usize, &'spec str)> {
    let lower = line.to_ascii_lowercase();
    lower.match_indices("decision").find_map(|(at, word)| {
        let after = lower
            .get(at.saturating_add(word.len())..)
            .unwrap_or_default();
        let numbered = after
            .strip_prefix('s')
            .unwrap_or(after)
            .strip_prefix(' ')
            .is_some_and(|rest| rest.starts_with(|digit: char| digit.is_ascii_digit()));
        let cited = line
            .get(..at)
            .unwrap_or_default()
            .trim_end_matches(CITATION_MARKS);
        let named =
            |spec: &str| cited.ends_with(spec.rsplit_once('/').map_or(spec, |(_, name)| name));
        let spec = sectioned
            .iter()
            .copied()
            .find(|spec| named(spec))
            .or_else(|| {
                sectioned
                    .get(path)
                    .copied()
                    .filter(|_| !cited.ends_with(DECIDED_SPEC))
            });
        spec.filter(|_| numbered).map(|spec| (at, spec))
    })
}

/// The words that name a card as roadmap work, each followed by a space: such a card is
/// cited with the step that ends the work ([`line_citations`]).
pub(crate) const WORK_WORDS: [&str; 2] = ["roadmap ", "ticket "];

/// The words that say a sentence's work is still to come, each matched as whole words in
/// any case: a step the board has done is never cited in such a sentence
/// ([`citation_gate`]).
pub(crate) const FUTURE_WORDS: [&str; 5] = ["not yet", "to come", "until", "later", "will"];

/// The first of [`FUTURE_WORDS`] `sentence` holds as whole words, in any case.
pub(crate) fn future_word(sentence: &str) -> Option<&'static str> {
    let lower = sentence.to_ascii_lowercase();
    FUTURE_WORDS.into_iter().find(|word| {
        lower.match_indices(word).any(|(at, _)| {
            let before = lower.get(..at).and_then(|text| text.chars().next_back());
            let after = lower
                .get(at.saturating_add(word.len())..)
                .and_then(|text| text.chars().next());
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
    })
}

/// The sentences of `text`, as byte ranges of it: its text split after each `.` or `;` that
/// a space follows.
pub(crate) fn sentence_spans(text: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut start = 0_usize;
    for (at, _) in text.match_indices([';', '.']) {
        let end = at.saturating_add(1);
        if text.get(end..).is_some_and(|rest| rest.starts_with(' ')) {
            spans.push(start..end);
            start = end;
        }
    }
    spans.push(start..text.len());
    spans
}

/// Whether the card at `rest`, a suffix of `line`, follows one of [`WORK_WORDS`] as a
/// whole word, in any case.
pub(crate) fn named_as_work(line: &str, rest: &str) -> bool {
    let lead = line
        .get(..line.len().saturating_sub(rest.len()))
        .unwrap_or_default();
    WORK_WORDS.iter().any(|word| {
        lead.len()
            .checked_sub(word.len())
            .and_then(|start| lead.split_at_checked(start))
            .is_some_and(|(before, tail)| {
                tail.eq_ignore_ascii_case(word)
                    && !before.ends_with(|letter: char| letter.is_alphanumeric())
            })
    })
}

/// The units the citation gate reads in `text`, the file at `path`, in order: each paragraph
/// of prose ([`paragraphs`]), which a citation may be wrapped over, and each other line that
/// is not blank (code, or code and a comment), alone; each as its lines with their index.
pub(crate) fn citation_units<'a>(path: &str, text: &'a str) -> Vec<Vec<(usize, &'a str)>> {
    let mut units = paragraphs(path, text);
    let read: BTreeSet<usize> = units.iter().flatten().map(|(index, _)| *index).collect();
    units.extend(
        text.lines()
            .enumerate()
            .filter(|(index, line)| !read.contains(index) && !line.trim().is_empty())
            .map(|line| Vec::from([line])),
    );
    units.sort_by_key(|unit| unit.first().map(|(index, _)| *index));
    units
}

/// The citations of `paragraph`, of the file at `path` ([`paragraphs`]), of a step `steps`
/// has done in a sentence saying its work is to come ([`future_word`]), each named at the
/// line holding it.
pub(crate) fn done_as_to_come(
    path: &str,
    paragraph: &[(usize, &str)],
    steps: &BTreeMap<u64, Vec<BoardStep>>,
) -> Vec<String> {
    let (joined, spans) = joined(paragraph);
    let mut problems = Vec::new();
    for sentence in sentence_spans(&joined) {
        let text = joined.get(sentence.clone()).unwrap_or_default();
        let Some(word) = future_word(text) else {
            continue;
        };
        for (offset, card, step) in line_citations(text, false).0 {
            let finished = usize::try_from(step)
                .ok()
                .and_then(|step| step.checked_sub(1))
                .and_then(|position| steps.get(&card)?.get(position))
                .is_some_and(|step| step.done);
            if finished {
                problems.push(format!(
                    "{path}:{}: cites #{card} step {step}, done on the board, as work to \
                     come (`{word}`): cite the step that remains, or say it is done",
                    line_at(&spans, sentence.start.saturating_add(offset))
                ));
            }
        }
    }
    problems
}

/// Checks that every roadmap step a tracked file cites exists on the board.
///
/// `sources` are the tracked files of [`citation_sources`] (path and text), the board
/// ([`ROADMAP_BOARD`]) among them. A text cites a step as `#N step M` or `#N steps` and a
/// list (`M, M and M`, `M or M`, `M to M`), a comma, spaces or an opening parenthesis
/// allowed after the card; on a spec's `**Step.**` line, which must cite one, `step M`
/// alone cites the card named last before it; `#N item M` (or `items`, `task`, `tasks`)
/// is refused, never skipped; so is a card named as roadmap work (`roadmap #N`, `ticket
/// #N`, the word and the card read whole across the lines of their paragraph) with no step, but in the released sections of
/// [`CHANGELOG`] (from its first heading `## [X.Y.Z] - YYYY-MM-DD` on, as
/// [`vocabulary_gate`](crate::vocabulary::vocabulary_gate) reads it), kept as released; and, outside those sections, a
/// step the board has done cited in a sentence (split after `.` or `;` and a space) saying
/// its work is to come ("not yet", "to come", "until", "later", "will"), the sentence read
/// whole over the lines its paragraph or comment wraps it on (a blank line, a list item,
/// a heading or a change of comment kind ending a paragraph), not one line
/// at a time. A specification written in sections (`sectioned_specs`) is never
/// cited by decision, the word of the audio design's parts, in any case or number. A step is cited by its number, so a
/// step or a card the board does not have means the citation is stale or wrong. A card
/// written `#N` alone names no work and is not read: it is how tests and the board name
/// cards. Where the sources hold `spec/engine-design.md`, its implementation order places
/// every step of the engine's card but the first (`order_problems`).
///
/// # Errors
///
/// Returns every citation of a step or a card the board does not have, of a done step as
/// work to come, of a sectioned specification by decision, every citation the gate cannot
/// read, every misplacement of the implementation order, or why the board cannot be read.
pub fn citation_gate(sources: &[(String, String)]) -> Result<(), Failure> {
    let board = sources
        .iter()
        .find(|(path, _)| path == ROADMAP_BOARD)
        .map(|(_, text)| text.as_str())
        .ok_or_else(|| Failure::from(format!("cannot read the roadmap board {ROADMAP_BOARD}")))?;
    let steps = board_steps(board)?;
    let sectioned = sectioned_specs(sources);
    let mut problems = Vec::new();
    let decided = format!("spec/{DECIDED_SPEC}");
    if let Some((_, spec)) = sources.iter().find(|(path, _)| *path == decided) {
        let placed = steps.get(&ORDERED_CARD).map_or(&[][..], Vec::as_slice);
        problems.extend(order_problems(&decided, spec, placed));
    }
    for (path, text) in sources {
        // A citation is read whole, over the lines its paragraph or comment wraps it on,
        // and named at the line where it starts.
        // A heading stands alone in its unit, so a released one is a unit's whole text.
        let mut released = false;
        for unit in citation_units(path, text) {
            let (words, spans) = joined(&unit);
            released |= path == CHANGELOG && released_heading(&words).is_some();
            let at = |offset| format!("{path}:{}", line_at(&spans, offset));
            let (cited, unread) = line_citations(&words, released);
            problems.extend(
                unread
                    .into_iter()
                    .map(|(offset, problem)| format!("{}: {problem}", at(offset))),
            );
            if let Some((offset, spec)) = decision_of_a_section(path, &words, &sectioned) {
                problems.push(format!(
                    "{}: cites {spec} by decision: its parts are sections, write `section N`",
                    at(offset)
                ));
            }
            for (offset, card, step) in cited {
                let at = at(offset);
                match steps.get(&card) {
                    None => problems.push(format!(
                        "{at}: cites #{card} step {step}, but the board has no card #{card}"
                    )),
                    Some(done)
                        if usize::try_from(step)
                            .map_or(true, |step| step == 0 || step > done.len()) =>
                    {
                        problems.push(format!(
                            "{at}: cites #{card} step {step}, but #{card} has {} steps: \
                             cite one of them, or add it (see: pnpm -w roadmap help)",
                            done.len()
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
        // A step the board has done, cited in a sentence saying its work is to come, is
        // stale; a released section of the changelog says what was to come then. A sentence
        // is read whole, over the lines its paragraph or comment wraps it on. Of the
        // changelog, only the lines before its first release are read.
        let unreleased = (path == CHANGELOG).then(|| {
            text.lines()
                .take_while(|line| released_heading(line).is_none())
                .collect::<Vec<_>>()
                .join("\n")
        });
        for paragraph in paragraphs(path, unreleased.as_deref().unwrap_or(text)) {
            problems.extend(done_as_to_come(path, &paragraph, &steps));
        }
    }
    step_verdict(problems)
}

#[cfg(test)]
#[path = "citations_tests.rs"]
mod tests;
