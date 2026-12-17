//! How deep naga would recurse on a source, bounded before naga reads it.
//!
//! naga's parser, validator and back ends recurse on a source's structure, and some
//! structures escape the limits naga sets itself (200 nested expressions or statements,
//! [`BRACES`] braces): a chain of operators, prefixes or postfixes, which naga parses in a
//! loop into a tree as deep as the chain; a chain of `else if`, folded into nested `if`s no
//! brace counts; a chain of declarations each using the next, and types nested by
//! declarations or by inference. Past the stack of the thread, the process aborts. This scan
//! reads the source's tokens once, with no recursion, and refuses a source past a depth, so
//! that naga never meets one (finding C6 of the first deep review of WGSL block 1 (#46)).
//!
//! For a source naga parses, every expression naga lowers is at most the expression count
//! plus one deep, every chain of `else if` at most the chain count long and every walk of
//! declarations at most the declaration count deep, whatever follows: a source within them
//! may be refused for less, never accepted for more. The scan reads WGSL's tokens as naga
//! 30.0.2 reads them (its blanks, its line breaks, its nested block comments, numbers never
//! past naga's), a count goes down only where naga's tree returns, and a law over generated
//! sources holds it to naga (`never_counts_less_than_naga_recurses_whatever_the_source`).

#[cfg(test)]
#[path = "depth_tests.rs"]
mod tests;

/// How deep a source may be, from one level to [`Depth::MOST`].
///
/// Its expressions at most this deep, its chains of `else if` at most a quarter of it, its
/// declarations and type constructors at most this many in all. So that a small depth
/// refuses ordinary shaders too: below 4 levels any `else if`, and below 5 a kernel binding
/// a storage array (`var<storage, read_write> o: array<u32>`) and writing to it, its
/// templates and its index (two levels, a load of an access in naga's tree) counted.
///
/// naga reads a source on a stack of 256 KiB, its base, and 64 KiB a level of it
/// ([`Depth::stack`]): reserved, and used only by a source that deep. A system that commits a thread's stack when it reserves
/// it (strict overcommit, a tight limit of the address space) may refuse it, as
/// [`Stage::Thread`](crate::Stage::Thread), whatever the source; sizing the stack from the
/// levels a source reaches is roadmap #46 step 35. A depth bounds the stack, not the time,
/// which a [`Breadth`] bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Depth(u32);

impl Depth {
    /// The depth of every call that names none: 4,096 levels, on 256 MiB of stack and its
    /// base of 256 KiB.
    pub const DEFAULT: Self = Self(4_096);

    /// The deepest allowed: 16,384 levels, on 1 GiB of stack and its base of 256 KiB.
    pub const MOST: Self = Self(16_384);

    /// A depth of `levels`, if it is one: from 1 to [`Depth::MOST`].
    #[must_use]
    pub const fn at_most(levels: u32) -> Option<Self> {
        if levels >= 1 && levels <= Self::MOST.0 {
            Some(Self(levels))
        } else {
            None
        }
    }

    /// The levels.
    #[must_use]
    pub const fn levels(self) -> u32 {
        self.0
    }

    /// The longest chain of `if` along their `else` branches that naga's tree of a source
    /// within this depth may hold ([`NagaHeight::branches`](crate::NagaHeight::branches)): a
    /// quarter of the depth, rounded down, as links of `else if`, the first `if`, and one
    /// more for each brace naga lets nest (its limit on nested braces), as `else { if … }`,
    /// which naga's tree does not tell from `else if` and the scan bounds by its braces.
    #[must_use]
    pub const fn branches(self) -> u32 {
        let links = match self.0.checked_div(4) {
            Some(links) => links,
            None => 0,
        };
        links.saturating_add(1).saturating_add(BRACES)
    }

    /// The stack naga is given for a source this deep, in bytes: a base of 256 KiB, then
    /// 64 KiB a level, reserved, and used only by a source that deep.
    #[must_use]
    pub fn stack(self) -> usize {
        usize::try_from(self.0).map_or(usize::MAX, |levels| {
            levels
                .saturating_mul(STACK_PER_LEVEL)
                .saturating_add(STACK_BASE)
        })
    }
}

impl Default for Depth {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How broad a source may be, from one token to [`Breadth::MOST`].
///
/// The tokens of one function's body, or of the module outside every function, at most
/// this many, and its functions at most one for every 64 of them, rounded up.
///
/// naga 30.0.2's parse grows with the square of the expressions of one function, or of
/// the module's constants, and of the functions of a source, so that these bound its time,
/// as the depth bounds its stack (the WGSL tools workspace's README, "Measurements"). Every token
/// the scan reads counts, a word, a number, an operator or a bracket: more than the
/// expressions naga makes of them where a token makes none, so that a source may be refused
/// for less, never accepted for more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Breadth(u32);

impl Breadth {
    /// The breadth of every call that names none: 65,536 tokens, 1,024 functions.
    ///
    /// The densest function measured (sums of a parameter, 17 tokens a line) takes less than
    /// the 11.8 s of naga's parse measured at 69,632 tokens in a debug build, `let`
    /// statements 3.2 s, and `let` statements 0.024 s in release; a caller wanting a shorter
    /// time gives a smaller breadth (the WGSL tools workspace's README, "Measurements").
    pub const DEFAULT: Self = Self(65_536);

    /// The broadest allowed: 262,144 tokens, 4,096 functions.
    ///
    /// `let` statements take 0.22 s of naga's parse at this breadth in release, 4,096
    /// functions 0.04 s; the densest function is measured neither in release nor at this
    /// breadth in a debug build (the WGSL tools workspace's README, "Measurements").
    pub const MOST: Self = Self(262_144);

    /// A breadth of `tokens`, if it is one: from 1 to [`Breadth::MOST`].
    #[must_use]
    pub const fn at_most(tokens: u32) -> Option<Self> {
        if tokens >= 1 && tokens <= Self::MOST.0 {
            Some(Self(tokens))
        } else {
            None
        }
    }

    /// The tokens of one function's body, or of the module outside every function.
    #[must_use]
    pub const fn tokens(self) -> u32 {
        self.0
    }

    /// The functions of a source: one for every 64 tokens, rounded up, so at least one.
    #[must_use]
    pub const fn functions(self) -> u32 {
        self.0.div_ceil(64)
    }
}

impl Default for Breadth {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The stack a level of depth may take, at most: 64 KiB, 2.5 times the 25,785 bytes a level
/// of an expression took in a debug build of `Kernel::new` on an Apple M2 Pro, the most
/// measured a level of one construct, and its four levels 6.4 times the 40,590 bytes a link
/// of `else if`, which counts four, took, each ratio rounded down to a tenth (the WGSL tools
/// workspace's README, "Measurements", "Stack a level": the figures, their date and machine,
/// and what was not measured, among them `x86_64`, Windows and the coverage build). A source
/// mixing an expression at the limit with a chain at its own limit needs both at once, 1.82
/// times less than the depth's stack, rounded down to a hundredth; what declarations and
/// braces take is not measured.
pub(crate) const STACK_PER_LEVEL: usize = 64 * 1024;

/// The stack naga's work takes whatever the depth of its source, given beside the levels':
/// 256 KiB, 1.9 times the 133 KiB the most measured, an ordinary source of two `else if`
/// links, took on CI's `x86_64` Linux runner, rounded down to a tenth (the WGSL tools
/// workspace's README, "Measurements", "Stack of a source's base": the figures, their runs,
/// and how a depth of 1 overflowed on Linux where 64 KiB a level and no base held on macOS).
pub(crate) const STACK_BASE: usize = 256 * 1024;

/// Runs `work` on a thread of the stack a source no deeper than `depth` needs, which also
/// drops there whatever `work` builds and does not hand out, so that naga's recursion, in
/// its walks and in the drop of what it builds, never meets the caller's smaller stack. What
/// `work` hands out is dropped where its owner drops it, off this thread: a pipeline holds
/// wgpu's own copy of the module. A driver that compiles a pipeline only when it is first
/// dispatched (lavapipe among them) does so on the thread that runs the kernel, which no
/// depth sizes. Not
/// generic, so that its one instantiation is the one its tests cover: `work` stores its own
/// result. `spawn` starts the thread: [`spawned`], the system's, but in the tests that refuse
/// it.
///
/// # Errors
///
/// Returns why `spawn` refused the thread.
pub(crate) fn on_deep_stack(
    depth: Depth,
    work: &mut (dyn FnMut() + Send),
    spawn: Spawn,
) -> Result<(), String> {
    std::thread::scope(|scope| {
        let builder = std::thread::Builder::new()
            .name(NAGA_THREAD.to_owned())
            .stack_size(depth.stack());
        spawn(scope, builder, work)
            .map_err(|refusal| refusal.to_string())?
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        Ok(())
    })
}

/// The name of the thread of [`on_deep_stack`], which the binary's panic hook keeps silent:
/// a panic of naga there is refused as one line of its own ([`Stage::Panic`]).
///
/// [`Stage::Panic`]: crate::Stage::Panic
pub(crate) const NAGA_THREAD: &str = "wgsl-test naga";

/// How a thread of [`on_deep_stack`] starts: the seam through which the tests refuse it, as
/// a system short of memory or address space for its stack would (strict overcommit, a
/// limit of the address space, a 32-bit host), which no test machine reaches otherwise.
pub(crate) type Spawn =
    for<'scope> fn(
        &'scope std::thread::Scope<'scope, '_>,
        std::thread::Builder,
        &'scope mut (dyn FnMut() + Send),
    ) -> std::io::Result<std::thread::ScopedJoinHandle<'scope, ()>>;

/// Starts the thread as the system does: the [`Spawn`] of every call but the tests' that
/// refuse it.
///
/// # Errors
///
/// Returns the system's refusal of the thread.
pub(crate) fn spawned<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    builder: std::thread::Builder,
    work: &'scope mut (dyn FnMut() + Send),
) -> std::io::Result<std::thread::ScopedJoinHandle<'scope, ()>> {
    builder.spawn_scoped(scope, work)
}

/// What passed its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Construct {
    /// An expression: operators, prefixes, postfixes and brackets nested.
    Expression,
    /// A chain of `else if`.
    ElseIf,
    /// Declarations and type constructors.
    Declarations,
    /// Braces nested.
    Braces,
    /// Functions.
    Functions,
    /// The tokens of one function's body, or of the module outside every function.
    Tokens,
}

/// Where a source passed its limit: the construct, and the byte at which it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Deep {
    /// What passed its limit.
    pub(crate) construct: Construct,
    /// The limit passed.
    pub(crate) limit: u32,
    /// The byte of the token at which it did.
    pub(crate) at: usize,
}

/// Checks that `source` is no deeper than `depth`: expressions at most `depth` deep,
/// chains of `else if` at most a quarter of it, declarations and type constructors at most
/// `depth` in all, braces at most as deep as naga allows.
///
/// # Errors
///
/// Returns where the first limit is passed.
pub(crate) fn scan(source: &str, depth: u32, breadth: Breadth) -> Result<(), Deep> {
    let mut counts = Counts::new(depth);
    let mut spread = Spread::new(breadth);
    let mut rest = source;
    let tokens = core::iter::from_fn(|| {
        let (token, at, after) = next_token(source, rest)?;
        rest = after;
        Some((token, at))
    });
    let mut previous = None;
    // Every token holds a byte at least, so a source has no more tokens than bytes: the
    // bound ends the scan by construction, whatever the reading of a token does.
    for (token, at) in tokens.take(source.len()) {
        counts.read(token, at, previous)?;
        spread.read(token, at)?;
        previous = Some(token);
    }
    Ok(())
}

/// Whether `count` of `construct` is within `limit`, at byte `at`.
///
/// # Errors
///
/// Returns where it is not.
const fn limited(construct: Construct, count: u32, limit: u32, at: usize) -> Result<(), Deep> {
    if count > limit {
        Err(Deep {
            construct,
            limit,
            at,
        })
    } else {
        Ok(())
    }
}

/// The breadth read so far: the functions, and the tokens of the arena they fall in, the
/// body of the function open or the module outside every function.
struct Spread {
    /// The breadth allowed.
    breadth: Breadth,
    /// The braces open.
    braces: u32,
    /// Whether a function was named at the top and its body has not opened yet.
    named: bool,
    /// Whether the outermost brace open is a function's body.
    in_function: bool,
    /// The functions so far.
    functions: u32,
    /// The tokens of the module outside every function so far.
    module: u32,
    /// The tokens of the body of the function open so far.
    body: u32,
}

impl Spread {
    /// Nothing read yet, under `breadth`.
    const fn new(breadth: Breadth) -> Self {
        Self {
            breadth,
            braces: 0,
            named: false,
            in_function: false,
            functions: 0,
            module: 0,
            body: 0,
        }
    }

    /// Reads `token`, at byte `at`.
    ///
    /// # Errors
    ///
    /// Returns where a limit is passed: the functions, or the tokens of an arena.
    fn read(&mut self, token: Token<'_>, at: usize) -> Result<(), Deep> {
        match token {
            Token::Word("fn") => {
                self.functions = self.functions.saturating_add(1);
                self.named = self.braces == 0;
                limited(
                    Construct::Functions,
                    self.functions,
                    self.breadth.functions(),
                    at,
                )?;
            }
            Token::Brace => {
                if self.braces == 0 {
                    self.in_function = self.named;
                    self.named = false;
                    self.body = 0;
                }
                self.braces = self.braces.saturating_add(1);
            }
            Token::Unbrace => self.braces = self.braces.saturating_sub(1),
            Token::Word(_)
            | Token::Level
            | Token::Less
            | Token::Greater
            | Token::Open
            | Token::Index
            | Token::Close
            | Token::Comma
            | Token::End
            | Token::Other => {}
        }
        let tokens = if self.in_function && self.braces > 0 {
            &mut self.body
        } else {
            &mut self.module
        };
        *tokens = tokens.saturating_add(1);
        limited(Construct::Tokens, *tokens, self.breadth.tokens(), at)
    }
}

/// The deepest braces naga reads (`ExceededLimitForNestedBraces` past it, naga 30.0.2's
/// `parse/mod.rs`): a source deeper is refused by naga too, so refusing it here costs no
/// source naga accepts, and bounds the scan's memory.
pub(crate) const BRACES: u32 = 127;

/// A token, as far as depth goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'source> {
    /// An identifier or a keyword.
    Word(&'source str),
    /// An operator, a prefix or a postfix: one level of an expression.
    Level,
    /// A single `<`: one level, and, after a word, the start of a template list naga may
    /// discover.
    Less,
    /// A single `>`: one level, and the end of a template list started in the same bracket.
    Greater,
    /// `(`: a bracket of one level of its own (a call, or parentheses).
    Open,
    /// `[`: an index, two levels of naga's tree (a load of an access), and a bracket.
    Index,
    /// `)` or `]`.
    Close,
    /// `,`: the end of an argument.
    Comma,
    /// `;`: the end of a statement.
    End,
    /// `{`.
    Brace,
    /// `}`.
    Unbrace,
    /// A number, an arrow, an assignment by an operator: nothing to count.
    Other,
}

/// The words that declare something or build a type, each a level of naga's walks over
/// declarations and types.
const DECLARING: [&str; 9] = [
    "fn",
    "const",
    "override",
    "var",
    "alias",
    "struct",
    "array",
    "binding_array",
    "ptr",
];

/// One bracket open (the outermost being the source): the item read at it, and what its
/// items before held.
#[derive(Debug, Clone, Copy, Default)]
struct Bracket {
    /// Its own level: one for `(`, naga's call (or the parentheses it holds), none for an
    /// index, whose two levels are its item's, and for the source.
    own: u32,
    /// The levels of the current item, outside its brackets.
    levels: u32,
    /// The deepest bracket closed in the current item.
    inner: u32,
    /// The deepest item before the current one, folded at a comma.
    deepest: u32,
    /// The template lists that may be open in the current item: a `<` after a word not yet
    /// closed by a `>` of the same bracket. naga discovers a template list at such a `<`
    /// only (naga 30.0.2's `lexer.rs`, `looking_for_template_start`), and ends it at the
    /// first `>` of its bracket or at the bracket's end: this count clears on fewer events,
    /// so a list naga may still hold open is always counted here.
    templates: u32,
}

impl Bracket {
    /// The depth of the current item.
    const fn current(self) -> u32 {
        self.levels.saturating_add(self.inner)
    }

    /// The depth of the bracket: its own level and its deepest item, the current one
    /// included.
    fn value(self) -> u32 {
        self.own.saturating_add(self.current().max(self.deepest))
    }

    /// The levels it adds along the brackets open inside it: its own and its current item's.
    const fn along(self) -> u32 {
        self.own.saturating_add(self.levels)
    }
}

/// The depths counted so far. A count goes down at four return points only, each where
/// naga's tree returns: a bracket closed, an argument ended by a comma outside any template
/// list, a statement ended, a chain of `else if` ended.
struct Counts {
    /// The deepest expression allowed.
    depth: u32,
    /// The longest chain of `else if` allowed.
    else_ifs: u32,
    /// The innermost bracket open (the source itself when none is).
    top: Bracket,
    /// Every other bracket open, the outermost first.
    brackets: Vec<Bracket>,
    /// The levels along every bracket but the innermost ([`Bracket::along`]).
    below: u32,
    /// The links of the chain of `else if` at the innermost brace open (the source itself
    /// when none is).
    chain: u32,
    /// The links of the chains at every other brace open, the outermost first.
    braces: Vec<u32>,
    /// The links of `else if` along the braces open.
    links: u32,
    /// The declarations and type constructors so far.
    declared: u32,
}

impl Counts {
    /// Nothing counted yet, under `depth`.
    fn new(depth: u32) -> Self {
        Self {
            depth,
            else_ifs: depth / 4,
            top: Bracket::default(),
            brackets: Vec::new(),
            below: 0,
            chain: 0,
            braces: Vec::new(),
            links: 0,
            declared: 0,
        }
    }

    /// Counts `token`, at byte `at`, which follows `previous`, the token before it.
    ///
    /// # Errors
    ///
    /// Returns where a limit is passed.
    fn read(
        &mut self,
        token: Token<'_>,
        at: usize,
        previous: Option<Token<'_>>,
    ) -> Result<(), Deep> {
        match token {
            Token::Level => self.level(at),
            Token::Less => {
                if matches!(previous, Some(Token::Word(_))) {
                    let top = &mut self.top;
                    top.templates = top.templates.saturating_add(1);
                }
                self.level(at)
            }
            Token::Greater => {
                let top = &mut self.top;
                top.templates = top.templates.saturating_sub(1);
                self.level(at)
            }
            Token::Open => self.open(1, at),
            // An index is two levels of naga's tree, a load of an access (finding M05 of the
            // fourth catch-up deep review of the WGSL trains): counted so, its bracket on top.
            Token::Index => {
                self.level(at)?;
                self.level(at)?;
                self.open(0, at)
            }
            Token::Close => {
                if let Some(parent) = self.brackets.pop() {
                    let closed = self.top.value();
                    self.top = parent;
                    self.top.inner = self.top.inner.max(closed);
                    self.below = self.below.saturating_sub(self.top.along());
                }
                self.check(at)
            }
            Token::Comma => {
                let top = &mut self.top;
                if top.templates == 0 {
                    top.deepest = top.deepest.max(top.current());
                    top.levels = 0;
                    top.inner = 0;
                }
                Ok(())
            }
            Token::End => {
                self.end();
                Ok(())
            }
            Token::Brace => {
                self.end();
                self.braces.push(core::mem::take(&mut self.chain));
                let nested = u32::try_from(self.braces.len()).unwrap_or(u32::MAX);
                limited(Construct::Braces, nested, BRACES, at)
            }
            Token::Unbrace => {
                self.end();
                if let Some(outer) = self.braces.pop() {
                    self.links = self.links.saturating_sub(self.chain);
                    self.chain = outer;
                }
                Ok(())
            }
            Token::Word("if") => {
                if previous == Some(Token::Word("else")) {
                    self.chain = self.chain.saturating_add(1);
                    self.links = self.links.saturating_add(1);
                } else {
                    self.links = self.links.saturating_sub(self.chain);
                    self.chain = 0;
                }
                limited(Construct::ElseIf, self.links, self.else_ifs, at)
            }
            Token::Word(word) if DECLARING.contains(&word) => {
                self.declared = self.declared.saturating_add(1);
                limited(Construct::Declarations, self.declared, self.depth, at)
            }
            Token::Word(_) | Token::Other => Ok(()),
        }
    }

    /// Opens a bracket of `own` levels, at byte `at`.
    ///
    /// # Errors
    ///
    /// Returns where the expression passes its limit.
    fn open(&mut self, own: u32, at: usize) -> Result<(), Deep> {
        self.below = self.below.saturating_add(self.top.along());
        let opened = Bracket {
            own,
            ..Bracket::default()
        };
        self.brackets
            .push(core::mem::replace(&mut self.top, opened));
        self.check(at)
    }

    /// One level more for the current item, at byte `at`.
    ///
    /// # Errors
    ///
    /// Returns where the expression passes its limit.
    const fn level(&mut self, at: usize) -> Result<(), Deep> {
        let top = &mut self.top;
        top.levels = top.levels.saturating_add(1);
        self.check(at)
    }

    /// Whether the expression read so far, along every bracket open, at byte `at`, is within
    /// its limit: so that brackets nested past it are refused as they open, and the brackets
    /// held never pass the depth.
    ///
    /// # Errors
    ///
    /// Returns where it is not.
    const fn check(&self, at: usize) -> Result<(), Deep> {
        let top = self.top;
        let current = self
            .below
            .saturating_add(top.own)
            .saturating_add(top.current());
        limited(Construct::Expression, current, self.depth, at)
    }

    /// Ends the current statement: no expression of WGSL spans one. Every bracket open is
    /// kept, a `for` header's parts being lowered apart.
    fn end(&mut self) {
        self.top = Bracket {
            own: self.top.own,
            ..Bracket::default()
        };
    }
}

/// WGSL's blanks (`Pattern_White_Space`), as naga 30.0.2's `is_blankspace` reads them.
const BLANKS: [char; 11] = [
    '\t', '\n', '\u{b}', '\u{c}', '\r', ' ', '\u{85}', '\u{200e}', '\u{200f}', '\u{2028}',
    '\u{2029}',
];

/// WGSL's line breaks, which end a line comment, as naga 30.0.2's `is_comment_end` reads them.
const LINE_BREAKS: [char; 7] = [
    '\n', '\u{b}', '\u{c}', '\r', '\u{85}', '\u{2028}', '\u{2029}',
];

/// The next token of `rest`, a tail of `source`, with its byte in `source` and what follows
/// it; none at the end. Blanks and comments, nested block comments included, are skipped,
/// and so is any character the counts need not see: one no token of WGSL starts with, which
/// naga refuses, and `=`, `:` and `@`, which never stand between the tokens the counts
/// read in a source naga parses (a word and a `<`, an `else` and an `if`).
fn next_token<'source>(
    source: &'source str,
    rest: &'source str,
) -> Option<(Token<'source>, usize, &'source str)> {
    let mut rest = rest;
    loop {
        rest = skip_trivia(rest);
        let mut chars = rest.chars();
        let first = chars.next()?;
        let second = chars.next();
        let at = source.len().saturating_sub(rest.len());
        let found = match (first, second) {
            ('&', Some('&')) | ('|', Some('|')) | ('<', Some('<')) | ('>', Some('>')) => {
                match rest.get(2..3) {
                    Some("=") => Some((Token::Other, 3)),
                    _ => Some((Token::Level, 2)),
                }
            }
            ('=' | '!' | '<' | '>', Some('=')) => Some((Token::Level, 2)),
            ('-', Some('>')) | ('+' | '-' | '*' | '/' | '%' | '&' | '|' | '^', Some('=')) => {
                Some((Token::Other, 2))
            }
            ('.', Some(digit)) if digit.is_ascii_digit() => Some(number(rest)),
            ('<', _) => Some((Token::Less, 1)),
            ('>', _) => Some((Token::Greater, 1)),
            ('+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '!' | '~' | '.', _) => {
                Some((Token::Level, 1))
            }
            ('(', _) => Some((Token::Open, 1)),
            ('[', _) => Some((Token::Index, 1)),
            (')' | ']', _) => Some((Token::Close, 1)),
            (',', _) => Some((Token::Comma, 1)),
            (';', _) => Some((Token::End, 1)),
            ('{', _) => Some((Token::Brace, 1)),
            ('}', _) => Some((Token::Unbrace, 1)),
            (digit, _) if digit.is_ascii_digit() => Some(number(rest)),
            // A word as naga's lexer reads one, with the very crate and version it uses:
            // `_` or an XID_Start character, then XID_Continue characters.
            (letter, _) if letter == '_' || unicode_ident::is_xid_start(letter) => {
                let length = rest
                    .find(|next: char| !unicode_ident::is_xid_continue(next))
                    .unwrap_or(rest.len());
                Some((Token::Word(rest.get(..length).unwrap_or(rest)), length))
            }
            _ => None,
        };
        match found {
            Some((token, length)) => return Some((token, at, rest.get(length..).unwrap_or(""))),
            None => rest = rest.get(first.len_utf8()..).unwrap_or(""),
        }
    }
}

/// A number at the start of `rest` and its length, never past what naga reads as one: ASCII
/// letters, digits and `_`, a point only before a digit, and a sign only right after the
/// exponent's letter (`e` of a decimal number, `p` of a hexadecimal one) and before a digit.
/// So `1u.x` is the number `1u`, then a member: where it ends earlier than naga's number
/// (`1.f`), it only gives more tokens, and more levels.
fn number(rest: &str) -> (Token<'static>, usize) {
    let hexadecimal = rest.starts_with("0x") || rest.starts_with("0X");
    let bytes = rest.as_bytes();
    let digit_at = |index: usize| bytes.get(index).is_some_and(u8::is_ascii_digit);
    let mut length = 0_usize;
    while let Some(&byte) = bytes.get(length) {
        let exponent = length
            .checked_sub(1)
            .and_then(|before| bytes.get(before))
            .is_some_and(|previous| {
                if hexadecimal {
                    matches!(previous, b'p' | b'P')
                } else {
                    matches!(previous, b'e' | b'E')
                }
            });
        let part = byte == b'_'
            || byte.is_ascii_alphanumeric()
            || (byte == b'.' && digit_at(length.saturating_add(1)))
            || (exponent && matches!(byte, b'+' | b'-') && digit_at(length.saturating_add(1)));
        if !part {
            break;
        }
        length = length.saturating_add(1);
    }
    (Token::Other, length)
}

/// `rest` from its first character that is neither a blank nor in a comment, in one pass: a
/// line comment ends at any of WGSL's line breaks, and a block comment is skipped as naga
/// 30.0.2's lexer skips it, nested ones counted, a `/*` or `*/` read never shared with the
/// next; a block comment never closed ends the source, as naga refuses it.
fn skip_trivia(rest: &str) -> &str {
    let mut rest = rest;
    loop {
        rest = rest.trim_start_matches(BLANKS);
        if let Some(line) = rest.strip_prefix("//") {
            rest = line
                .find(LINE_BREAKS)
                .map_or("", |end| line.get(end..).unwrap_or(""));
        } else if let Some(block) = rest.strip_prefix("/*") {
            rest = after_block_comment(block);
        } else {
            return rest;
        }
    }
}

/// What follows a block comment whose opening is just before `rest`, comments nested in it
/// included, read once from its start; nothing when it never closes.
fn after_block_comment(rest: &str) -> &str {
    let mut open = 1_u32;
    let mut previous = None;
    for (index, next) in rest.char_indices() {
        match (previous, next) {
            (Some('/'), '*') => {
                open = open.saturating_add(1);
                previous = None;
            }
            (Some('*'), '/') => {
                open = open.saturating_sub(1);
                previous = None;
                if open == 0 {
                    return rest.get(index.saturating_add(1)..).unwrap_or("");
                }
            }
            _ => previous = Some(next),
        }
    }
    ""
}
