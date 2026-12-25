//! How deep naga would recurse on a source, bounded before naga reads it.
//!
//! naga's parser, validator and back ends recurse on a source's structure, and some
//! structures escape the limits naga sets itself (200 nested expressions or statements,
//! [`BRACES`] braces): a chain of operators, prefixes or postfixes, which naga parses in a
//! loop into a tree as deep as the chain; a chain of `else if`, folded into nested `if`s no
//! brace counts; a chain of declarations each using the next, and types nested by
//! declarations or by inference. Past the stack of the thread, the process aborts. This scan
//! reads the source's tokens twice, with no recursion, and refuses a source past a depth, so
//! that naga never meets one (finding C6 of the first deep review of WGSL block 1 (#46)).
//!
//! Every level naga 30.0.2's tree of an expression holds above its leaves is a level the scan
//! counts, as [`Depth`] lists them, a name a `let` gives read as a leaf; every chain of `else if`
//! is at most the chain count long and every walk of declarations at most the declaration count
//! deep, whatever follows: a source within them may be refused for less, never accepted for more.
//! The scan reads WGSL's tokens as naga 30.0.2 reads them (its blanks, its line breaks, its nested
//! block comments, its words, `_` or an `XID_Start` character then `XID_Continue` ones, read with
//! the `unicode-ident` naga uses, numbers never past naga's), and a count goes down only where
//! naga's tree returns. Two laws over generated sources hold it: to a model of naga's recursion
//! (`never_counts_less_than_naga_recurses_whatever_the_source`), and to naga's own lowered tree
//! (`never_counts_less_than_naga_lowers_whatever_the_source`).

use alloc::collections::BTreeSet;

#[cfg(test)]
#[path = "depth_tests.rs"]
mod tests;

/// How deep a source may be, from one level to [`Depth::MOST`].
///
/// Its expressions at most this deep, an operator, a prefix, a postfix and a bracket one level
/// each, `+ - / %` and an assignment by an operator two (the operation and the splat naga may
/// insert under it), an index two (a load of an access), a matrix type's word or a name `alias`
/// declares one (the column vectors naga builds of a matrix given its elements); its chains of
/// `else if` at most a quarter of it, its declarations and type constructors at most this many in
/// all. So that a small depth refuses ordinary shaders too: below 4 levels any `else if`, and below
/// 5 a kernel binding a storage array (`var<storage, read_write> o: array<u32>`) and writing to it,
/// its templates and its index (two levels, a load of an access in naga's tree) counted.
///
/// naga reads a source on a stack of 64 KiB a level it reaches, at least 2 MiB: the levels of its
/// deepest expression, of its longest chain of `else if`, of its braces and of its declarations,
/// added, as a source may nest them all, a brace counting two levels. A source at every limit of
/// this depth at once reaches about three times its levels and 254 more for its braces, a third of
/// them for its chain at four a link: about 784 MiB at [`Depth::DEFAULT`] and 3 GiB at
/// [`Depth::MOST`], reserved, not used, until a source that deep comes, and refused as a thread the
/// system will not give (never an abort, on a 64-bit host) where the system will not reserve it. A
/// depth bounds the stack, not the time, which a [`Breadth`] bounds.
///
/// A depth bounds naga, not the backend's compiler, which may take less, in its own words
/// ([`RunError::Device`](crate::RunError::Device)). Measured, each on one machine (the WGSL tools
/// workspace's README, "Depth on each backend"): Metal's compiler, on an Apple M2 Pro, compiled
/// expressions and `else if` chains to about 254 levels, structures to 527 and named constants
/// to 127, refusing a nesting of brackets past 256; FXC, DirectX 12's, on WARP, compiled a chain
/// of `* x` at 9,986 levels and refused 9,987; lavapipe, Vulkan's on Linux, refused nothing at
/// 1,024 and 4,096. So a kernel meant to compile on every compiler measured stays under about 127
/// levels: an inference from these points, not a measurement at 127. Not measured: the drivers of
/// real GPUs, DXC, browsers' compilers and OpenGL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Depth(u32);

impl Depth {
    /// The depth of every call that names none: 4,096 levels, on at most about 784 MiB of
    /// stack.
    pub const DEFAULT: Self = Self(4_096);

    /// The deepest allowed: 16,384 levels, on at most about 3 GiB of stack.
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

    /// The most stack naga's thread is given for a source within this depth, in bytes: the
    /// levels of a source at every limit of it at once (`Stack::ceiling`, crate-private),
    /// about three times its levels and 254 more for its braces, 64 KiB each. A source is
    /// given the stack of the levels it reaches, at least 2 MiB, so most reserve far less.
    #[must_use]
    pub fn stack(self) -> usize {
        Stack::ceiling(self.0).bytes()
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

/// The stack a level of depth may take, at most: 64 KiB, of which each construct took at
/// most half a level in a debug build of `Kernel::new` on an Apple M2 Pro (2026-11-30),
/// counted in as many levels as keep it so (its weight): 25,693 bytes a level of an
/// expression, 40,495 bytes a link of `else if` ([`LEVELS_A_LINK`] levels, about 10.1 KB
/// each), 2,662 bytes or less a declaration, and 40,501 bytes a brace, more than half a
/// level, which counts [`WEIGHT_BRACE`] (the WGSL tools workspace's README, "Measurements",
/// "Stack a level": the figures, their date and machine, and what was not measured, among
/// them `x86_64`, Windows and the coverage build). A source is given the stack of the levels
/// its constructs reach, added ([`counted`]): sources mixing them read on less than half of it
/// (margins of 3.8 and 3.5 with a brace counting one level, 5.1 and 4.7 under
/// [`WEIGHT_BRACE`]), where the stack of their largest construct alone would leave 1.2 and
/// 1.1 with a brace counting one level, 2.5 and 2.3 under [`WEIGHT_BRACE`], each rounded
/// down to tenths. A level of an expression is at most one of naga's tree's, each level naga's
/// lowering adds that no token pays for (an index's load, a splat, a matrix's columns)
/// counted by the scan, so that no construct takes more of the stack than it was measured at.
pub(crate) const STACK_PER_LEVEL: usize = 64 * 1024;

/// The levels of [`STACK_PER_LEVEL`] one level of an expression counts for: one, its
/// 25,693 bytes within half of a level.
pub(crate) const WEIGHT_EXPRESSION: u32 = 1;

/// The levels of a link of `else if`: four, the ratio of a depth to the longest chain it
/// allows ([`links_within`]), so that a chain at its limit counts the depth's levels.
pub(crate) const LEVELS_A_LINK: u32 = 4;

/// The longest chain of `else if` a source within `depth` may hold: a [`LEVELS_A_LINK`]th
/// of it, rounded down.
pub(crate) const fn links_within(depth: u32) -> u32 {
    depth / LEVELS_A_LINK
}

/// The levels of stack constructs reach, the one weighing of [`counted`] and of
/// [`Stack::ceiling`]: an `expression` of so many levels, a chain of so many `links` of
/// `else if` at [`LEVELS_A_LINK`] levels each, so many `braces` open and so many
/// declarations (`declared`), each times its weight, added, as one source may nest them all
/// (an expression inside a chain inside braces). Each is within the depth, so that the sum is
/// within about three times it, far from `u32::MAX`.
pub(crate) const fn weighed(expression: u32, links: u32, braces: u32, declared: u32) -> u32 {
    expression
        .saturating_mul(WEIGHT_EXPRESSION)
        .saturating_add(
            links
                .saturating_mul(LEVELS_A_LINK)
                .saturating_mul(WEIGHT_LINK_LEVEL),
        )
        .saturating_add(braces.saturating_mul(WEIGHT_BRACE))
        .saturating_add(declared.saturating_mul(WEIGHT_DECLARATION))
}

/// The levels one of the [`LEVELS_A_LINK`] levels of a link of `else if` counts for: one,
/// a link's 40,495 bytes about 10.1 KB a level.
pub(crate) const WEIGHT_LINK_LEVEL: u32 = 1;

/// The levels a brace open counts for: two, its 40,501 bytes more than half a level (a
/// construct counts as many levels as keep it within half of each).
pub(crate) const WEIGHT_BRACE: u32 = 2;

/// The levels a declaration or type constructor counts for: one, 2,662 bytes at most
/// measured (constants; functions 710, structures 534, inferred types 33).
pub(crate) const WEIGHT_DECLARATION: u32 = 1;

/// The fewest levels of stack naga's thread is given, whatever little a source reaches:
/// 2 MiB, the stack Rust gives a thread by default, on which the harness ran naga before it
/// gave it a thread of its own, every shader of the project's tests included. Each ratio is
/// over the call its record measured: 17.7 times, rounded down to tenths, the most
/// `Kernel::new` took at depth 0 on an Apple M2 Pro (118,039 bytes, before a chain of
/// `else if`), so that it bounds that fixed cost; and 15.3 times, rounded down to tenths, the
/// most an ordinary source's parse and validation by naga took on CI's `x86_64` Linux
/// runner, 133 KiB for two `else if` links, where the Mac's took 113 (the WGSL tools
/// workspace's README, "Measurements", "Stack of a source's base"). `Kernel::new`'s own
/// fixed cost on Linux, wgpu's writer and lavapipe's compile on this thread included, is not
/// measured (#46 step 48).
pub(crate) const FLOOR: Stack = Stack(32);

/// The stack naga's thread is given, in levels of [`STACK_PER_LEVEL`]: those a source
/// reaches, its constructs added ([`counted`]), with no bound but `u32`'s, which a source within
/// [`Depth::MOST`] never nears (about 3 × 16,384 levels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stack(pub(crate) u32);

impl Stack {
    /// The stack of the `levels` a source reaches, at least [`FLOOR`].
    pub(crate) fn of(levels: u32) -> Self {
        Self(levels.max(FLOOR.0))
    }

    /// The most levels a source within `depth` reaches, each construct at its limit at once,
    /// weighed as [`counted`] weighs what it read ([`weighed`]): its deepest expression and its
    /// declarations, each at most `depth`, a chain of `else if` of at most
    /// [`links_within`] `depth`, and [`BRACES`] braces; at least [`FLOOR`].
    pub(crate) fn ceiling(depth: u32) -> Self {
        Self::of(weighed(depth, links_within(depth), BRACES, depth))
    }

    /// In bytes: 64 KiB a level, as many as `usize` holds.
    pub(crate) fn bytes(self) -> usize {
        usize::try_from(self.0).map_or(usize::MAX, |levels| levels.saturating_mul(STACK_PER_LEVEL))
    }
}

/// Runs `work` on a thread of `stack`, what a source needs ([`counted`]), which also
/// drops there whatever `work` builds and does not hand out, so that naga's recursion, in
/// its walks and in the drop of what it builds, never meets the caller's smaller stack. What
/// `work` hands out is dropped where its owner drops it, off this thread: a pipeline holds
/// wgpu's own copy of the module. Not
/// generic, so that its one instantiation is the one its tests cover: `work` stores its own
/// result. `spawn` starts the thread: [`spawned`], the system's, but in the tests that refuse
/// it.
///
/// # Errors
///
/// Returns why `spawn` refused the thread.
pub(crate) fn on_deep_stack(
    stack: Stack,
    work: &mut (dyn FnMut() + Send),
    spawn: Spawn,
) -> Result<(), String> {
    std::thread::scope(|scope| {
        let builder = std::thread::Builder::new()
            .name(NAGA_THREAD.to_owned())
            .stack_size(stack.bytes());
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

/// What the scan counted of a source within its limits ([`counted`]): the levels of stack it
/// reaches, and the counts naga's tree of it is held to ([`held`](crate::height::held)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Counted {
    /// The levels of stack its constructs reach ([`Counts::reached`]: its constructs added),
    /// from which naga's thread is sized: a source is given the stack of its own levels, above
    /// the floor, and reads at the margin of [`STACK_PER_LEVEL`] a source at the limit reads at.
    pub(crate) reached: u32,
    /// Its deepest expression, as the scan counts it.
    pub(crate) expression: u32,
    /// Its declarations and type constructors.
    pub(crate) declared: u32,
}

/// Checks `source` within `depth` and `breadth`, in two passes with no recursion, and returns
/// what it counted of it ([`Counted`]): the first holds the source to its breadth and gathers the
/// names `alias` declares within it ([`gathered`]), so that no work or memory outgrows the
/// breadth, the second counts the tokens the first read.
///
/// # Errors
///
/// Returns where the first limit is passed.
pub(crate) fn counted(source: &str, depth: u32, breadth: Breadth) -> Result<Counted, Deep> {
    let gathered = gathered(source, breadth);
    let mut counts = Counts::new(depth, gathered.aliases);
    let mut previous = None;
    // The tokens the first pass read, the one the breadth refused last: counted first, as a
    // source passing two limits at one token is refused for its depth.
    for (token, at) in tokens(source).take(gathered.read) {
        counts.read(token, at, previous)?;
        previous = Some(token);
    }
    if let Some(refused) = gathered.refused {
        return Err(refused);
    }
    Ok(Counted {
        reached: counts.reached(),
        expression: counts.most.expression,
        declared: counts.declared,
    })
}

/// The tokens of `source`, each with the byte it starts at, as naga 30.0.2's lexer reads them.
///
/// Every token holds a byte at least, so a source has no more tokens than bytes: the bound
/// ends a scan by construction, whatever the reading of a token does.
fn tokens(source: &str) -> impl Iterator<Item = (Token<'_>, usize)> {
    let mut rest = source;
    core::iter::from_fn(move || {
        let (token, at, after) = next_token(source, rest)?;
        rest = after;
        Some((token, at))
    })
    .take(source.len())
}

/// What the first pass of [`counted`] gathered of a source.
#[derive(Debug, PartialEq, Eq)]
struct Gathered<'source> {
    /// The names `alias` declares among the tokens read.
    aliases: BTreeSet<&'source str>,
    /// The tokens read.
    read: usize,
    /// Where the breadth refused the source, if it did.
    refused: Option<Deep>,
}

/// The names `alias` declares in `source` within `breadth`, and the tokens read until the breadth
/// refused it, if it did (the first light review of the fixes of the fifth deep review of the WGSL
/// proof suite: a source of aliases far past its breadth filled a set before the breadth refused
/// it): a name may be used before its declaration, and an alias may name another, which only a pass
/// over the source sees. A name declared past the breadth's refusal is not gathered, the source
/// refused whatever it names. Each is read as a matrix type's word ([`is_matrix`]), whatever type
/// it names, so that the scan never counts less than naga builds under a matrix an alias names
/// (finding M1 of the fifth deep review of the WGSL proof suite): a name of another type counts a
/// level more than naga builds, the side a count may err on.
fn gathered(source: &str, breadth: Breadth) -> Gathered<'_> {
    let mut spread = Spread::new(breadth);
    let mut aliases = BTreeSet::new();
    let mut previous = None;
    let mut read = 0_usize;
    for (token, at) in tokens(source) {
        read = read.saturating_add(1);
        if let (Some(Token::Word("alias")), Token::Word(name)) = (previous, token) {
            let _ = aliases.insert(name);
        }
        if let Err(refused) = spread.read(token, at) {
            return Gathered {
                aliases,
                read,
                refused: Some(refused),
            };
        }
        previous = Some(token);
    }
    Gathered {
        aliases,
        read,
        refused: None,
    }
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
            | Token::Twice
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

/// The `if`s of a chain along `else` branches no link of `else if` pays for: the first, in a
/// function's body (one brace); one in each `else` block naga nests between the body's brace
/// and the innermost block's ([`BRACES`] less those two); and one in the innermost block,
/// a short-circuit `&&` or `||`, which naga lowers to an `if`. One for each brace, so
/// [`BRACES`], reached by `reaches_the_longest_chain_a_depth_allows`.
pub(crate) const UNLINKED_IFS: u32 = BRACES;

/// A token, as far as depth goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'source> {
    /// An identifier or a keyword.
    Word(&'source str),
    /// An operator, a prefix or a postfix: one level of an expression.
    Level,
    /// `+`, `-`, `/` or `%`, or an assignment by an operator (`+=`, `<<=`): two levels, the
    /// operation and the splat naga 30.0.2 inserts under it where it mixes a vector and a
    /// scalar (`binary_op_splat`, its `front/wgsl/lower/mod.rs`), a level no token of the
    /// source pays for. A prefix `-` counts two as well, the scan not telling it apart.
    Twice,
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
    /// A number or an arrow: nothing to count.
    Other,
}

/// Whether `word` names a matrix type: `mat`, a column count and a row count each from 2
/// to 4 parted by `x`, and an optional `f` or `h`, as WGSL's matrix types and their
/// predeclared aliases are spelled.
fn is_matrix(word: &str) -> bool {
    let sizes =
        |columns: u8, rows: u8| (b'2'..=b'4').contains(&columns) && (b'2'..=b'4').contains(&rows);
    match word.as_bytes() {
        [b'm', b'a', b't', columns, b'x', rows]
        | [b'm', b'a', b't', columns, b'x', rows, b'f' | b'h'] => sizes(*columns, *rows),
        _ => false,
    }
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
struct Counts<'source> {
    /// The names `alias` declares in the source ([`gathered`]), each counted as a matrix
    /// type's word.
    aliases: BTreeSet<&'source str>,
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
    /// The most each construct reached so far: the deepest expression, the longest chain
    /// of `else if` and the most braces open.
    most: Most,
}

/// The most a source's constructs reached, as [`Counts`] read them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Most {
    /// The deepest expression.
    expression: u32,
    /// The longest chain of `else if`, along the braces open.
    links: u32,
    /// The most braces open.
    braces: u32,
}

impl<'source> Counts<'source> {
    /// Nothing counted yet, under `depth`, the names `aliases` read as matrix types' words.
    fn new(depth: u32, aliases: BTreeSet<&'source str>) -> Self {
        Self {
            aliases,
            depth,
            else_ifs: links_within(depth),
            top: Bracket::default(),
            brackets: Vec::new(),
            below: 0,
            chain: 0,
            braces: Vec::new(),
            links: 0,
            declared: 0,
            most: Most::default(),
        }
    }

    /// The levels of stack the source read so far reaches ([`weighed`]): its deepest
    /// expression, its longest chain of `else if`, its most braces open and its declarations.
    const fn reached(&self) -> u32 {
        weighed(
            self.most.expression,
            self.most.links,
            self.most.braces,
            self.declared,
        )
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
            Token::Twice => {
                self.level(at)?;
                self.level(at)
            }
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
            // An index is two levels of naga's tree, a load of an access (finding M05 of the fourth
            // deep review of the WGSL proof suite): counted so, its bracket on top.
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
                self.most.braces = self.most.braces.max(nested);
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
                self.most.links = self.most.links.max(self.links);
                limited(Construct::ElseIf, self.links, self.else_ifs, at)
            }
            // A matrix type's word: naga 30.0.2 lowers a matrix built from its elements to a
            // matrix of column vectors (its `front/wgsl/lower/construction.rs`), a level no
            // token pays for, counted here whatever follows, so that a matrix built from its
            // columns, or the type named alone, counts one more than naga builds. A name an
            // alias declares counts as one ([`gathered`]).
            Token::Word(word) if is_matrix(word) || self.aliases.contains(word) => self.level(at),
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
    fn level(&mut self, at: usize) -> Result<(), Deep> {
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
    fn check(&mut self, at: usize) -> Result<(), Deep> {
        let top = self.top;
        let current = self
            .below
            .saturating_add(top.own)
            .saturating_add(top.current());
        self.most.expression = self.most.expression.max(current);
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
                    Some("=") => Some((Token::Twice, 3)),
                    _ => Some((Token::Level, 2)),
                }
            }
            ('=' | '!' | '<' | '>', Some('=')) => Some((Token::Level, 2)),
            ('-', Some('>')) => Some((Token::Other, 2)),
            ('+' | '-' | '*' | '/' | '%' | '&' | '|' | '^', Some('=')) => Some((Token::Twice, 2)),
            ('.', Some(digit)) if digit.is_ascii_digit() => Some(number(rest)),
            ('<', _) => Some((Token::Less, 1)),
            ('>', _) => Some((Token::Greater, 1)),
            ('+' | '-' | '/' | '%', _) => Some((Token::Twice, 1)),
            ('*' | '&' | '|' | '^' | '!' | '~' | '.', _) => Some((Token::Level, 1)),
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
