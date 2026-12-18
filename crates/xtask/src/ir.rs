//! The reader of LLVM's textual IR for the zero tests gate (#24 step 195): the float
//! comparisons with a zero, a subnormal or the smallest normal and the class tests of a zero
//! or a subnormal, whose answer a host's flush mode can change, found in the IR the compiler
//! wrote after optimizing, never in the source, since what the gate guards against is a
//! rewrite the optimizer made (a test of a float's bits turned into a float comparison,
//! `spec/engine-design.md`, decision 11).
//!
//! It reads only the lines it needs: a function's `define` line, which names the function,
//! its closing `}`, every `fcmp` instruction and every call of `llvm.is.fpclass`. Any other
//! line holding `fcmp` it cannot read is refused, never skipped, so that a form of the IR it
//! does not know (a vector comparison, a constant expression, a constrained comparison)
//! cannot hide a comparison; only a declaration and metadata (a line opening with `!`),
//! which hold no instruction, are passed over.
//!
//! It reads the forms the pinned toolchain's LLVM writes, all of them seen in the IR of the
//! shipped modules on 2026-11-30: a value (`%x`), a decimal (`0.000000e+00`), an infinity
//! (`+inf`, `-inf`), and a constant's bits in hexadecimal after `f0x`, eight digits for a
//! `float` and sixteen for a `double`. A form of an older LLVM (`0x` and sixteen digits for
//! either type) is refused with the rest.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// What a comparison found in the IR compares a float with, or that it is a class test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tested {
    /// A comparison with a zero of either sign.
    Zero,
    /// A comparison with a nonzero constant below the smallest normal of its type.
    Subnormal,
    /// A comparison with the smallest normal of its type: the test "subnormal or zero" once
    /// the operand's magnitude is taken.
    SmallestNormal,
    /// A call of `llvm.is.fpclass` whose mask asks about a zero or a subnormal of either
    /// sign ([`ZERO_OR_SUBNORMAL`]).
    Class,
}

impl Tested {
    /// How a finding and a review name it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::Subnormal => "subnormal",
            Self::SmallestNormal => "smallest normal",
            Self::Class => "class",
        }
    }
}

/// One float test the gate reads: the function it is in, as the IR names it, and what it
/// tests, with its predicate for a comparison (`oeq`, `une`…) or its mask for a class test
/// (`is.fpclass 240`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FloatTest {
    /// The function's symbol, as its `define` line names it.
    pub(crate) function: String,
    /// The comparison's predicate, or `is.fpclass` and the class test's mask in decimal.
    pub(crate) predicate: String,
    /// What it compares with.
    pub(crate) tested: Tested,
}

impl FloatTest {
    /// The function's name as a register writes it: its demangled path with every crate hash
    /// left out (`<audio_core::limiter::LimiterSettings>::new`), so that it survives a version
    /// bump, which changes the hashes; a symbol that is not mangled stays as it is.
    pub(crate) fn key(&self) -> String {
        format!("{:#}", rustc_demangle::demangle(&self.function))
    }
}

/// The fast-math flags an `fcmp` may carry before its predicate.
const FAST_MATH_FLAGS: [&str; 8] = [
    "nnan", "ninf", "nsz", "arcp", "contract", "afn", "reassoc", "fast",
];

/// The predicates of `fcmp`.
const PREDICATES: [&str; 16] = [
    "false", "oeq", "ogt", "oge", "olt", "ole", "one", "ord", "ueq", "ugt", "uge", "ult", "ule",
    "une", "uno", "true",
];

/// A float type the gate reads.
#[derive(Debug, Clone, Copy)]
struct FloatType {
    /// Its name in the IR.
    name: &'static str,
    /// How many hexadecimal digits its `f0x` constants have.
    digits: usize,
    /// Its smallest normal, as the bits of the binary64 value equal to it.
    smallest: u64,
}

/// The float types the gate reads.
const TYPES: [FloatType; 2] = [
    FloatType {
        name: "float",
        digits: 8,
        smallest: 0x3810_0000_0000_0000,
    },
    FloatType {
        name: "double",
        digits: 16,
        smallest: 0x0010_0000_0000_0000,
    },
];

/// The classes of `llvm.is.fpclass`'s mask whose answer a flush mode can change: the
/// negative subnormals and zero, and the positive zero and subnormals (bits 4 to 7).
const ZERO_OR_SUBNORMAL: u32 = 0b1111_0000;

/// The predicates that compare no value: a test of not-a-number (`ord`, `uno`) or a constant
/// answer (`true`, `false`), which a flush mode cannot change.
const VALUELESS: [&str; 4] = ["false", "ord", "uno", "true"];

/// Every float test of `ir` that compares with a zero, a subnormal constant or the smallest
/// normal of its type, and every class test, in the order the IR holds them.
///
/// # Errors
///
/// Returns, with its line number, a line holding `fcmp` that is not one instruction of the
/// one form it reads (a scalar `float` or `double` comparison of two operands, each a value
/// or a constant in one of the forms of the module's doc), a comparison or a class test
/// outside a function, and a function that does not close.
pub(crate) fn float_tests(ir: &str) -> Result<Vec<FloatTest>, String> {
    let mut found = Vec::new();
    let mut function: Option<String> = None;
    for (number, line) in (1_usize..).zip(ir.lines()) {
        let at = |why: &str| format!("line {number}: {why}: {}", line.trim());
        if line.starts_with("define ") {
            if function.is_some() {
                return Err(at("a function defined inside another"));
            }
            function = Some(defined(line).ok_or_else(|| at("a definition with no name"))?);
            continue;
        }
        if line == "}" {
            function = None;
            continue;
        }
        let trimmed = line.trim_start();
        let instruction = trimmed.split_once(" = ").map_or(trimmed, |(_, rest)| rest);
        let class = line.contains("@llvm.is.fpclass.") && !line.starts_with("declare ");
        // Every line holding the instruction `fcmp`, a word of its own, or a constrained
        // comparison (`llvm.experimental.constrained.fcmp`, `fcmps`), refused below as a form
        // the gate does not read; never a declaration or metadata, which hold no instruction,
        // nor a name that holds the letters (`@fcmp_helper`).
        let comparison = !line.starts_with("declare ")
            && !line.starts_with('!')
            && line
                .split_whitespace()
                .any(|token| token == "fcmp" || token.contains("constrained.fcmp"));
        if !class && !comparison {
            continue;
        }
        let Some(name) = function.clone() else {
            return Err(at("a float test outside a function"));
        };
        if class {
            if !instruction.contains("call ") {
                return Err(at("a class test that is not a call"));
            }
            let mask = class_mask(instruction)
                .ok_or_else(|| at("a class test with no mask the gate reads"))?;
            if mask & ZERO_OR_SUBNORMAL != 0 {
                found.push(FloatTest {
                    function: name,
                    predicate: format!("is.fpclass {mask}"),
                    tested: Tested::Class,
                });
            }
            continue;
        }
        let Some(rest) = instruction.strip_prefix("fcmp ") else {
            return Err(at("an fcmp that is not an instruction the gate reads"));
        };
        let (predicate, tested) = compared(rest).map_err(|why| at(&why))?;
        if let Some(tested) = tested {
            found.push(FloatTest {
                function: name,
                predicate,
                tested,
            });
        }
    }
    function.map_or(Ok(found), |name| {
        Err(format!("the function {name} does not close"))
    })
}

/// The mask of the class test `instruction`, its last argument as LLVM writes it: `i32` and
/// a decimal, after a comment naming the classes or not (`/* (zero sub) */ i32 240)`).
fn class_mask(instruction: &str) -> Option<u32> {
    let (_, after) = instruction.rsplit_once(", ")?;
    let after = after
        .split_once("*/ ")
        .filter(|(comment, _)| comment.starts_with("/* "))
        .map_or(after, |(_, rest)| rest);
    let digits = after.strip_prefix("i32 ")?.strip_suffix(')')?;
    (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
        .filter(|mask| *mask < 1_u32 << 10_u32)
}

/// The symbol a `define` line names: after its `@`, up to the parameters' `(`, a quoted
/// name unquoted.
fn defined(line: &str) -> Option<String> {
    let (_, after) = line.split_once(" @")?;
    if let Some(quoted) = after.strip_prefix('"') {
        return quoted.split_once('"').map(|(name, _)| name.to_owned());
    }
    let (name, _) = after.split_once('(')?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// The predicate of the comparison `rest` (an `fcmp` without its opcode), and what it
/// compares with if that is a zero, a subnormal or the smallest normal and the predicate
/// compares values (not one of [`VALUELESS`]).
fn compared(rest: &str) -> Result<(String, Option<Tested>), String> {
    let mut words = rest
        .split(' ')
        .skip_while(|word| FAST_MATH_FLAGS.contains(word));
    let predicate = words
        .next()
        .filter(|word| PREDICATES.contains(word))
        .ok_or("an fcmp with no predicate the gate knows")?;
    let kind = words.next().ok_or("an fcmp with no type")?;
    let &kind_read = TYPES
        .iter()
        .find(|known| known.name == kind)
        .ok_or("an fcmp of a type the gate does not read")?;
    let joined = rest
        .split_once(&format!(" {kind} "))
        .map(|(_, operands)| operands)
        .ok_or("an fcmp with no operands")?;
    let mut parts = joined.split(", ");
    let first = parts.next().ok_or("an fcmp with no operands")?;
    let second = parts.next().ok_or("an fcmp with one operand")?;
    // What may follow is metadata only (`!dbg !12`).
    if parts.any(|part| !part.starts_with('!')) {
        return Err("an fcmp with more than two operands".to_owned());
    }
    let mut tested = None;
    for operand in [first, second] {
        if let Some(found) = constant(operand, kind_read)? {
            tested = tested.max(Some(found));
        }
    }
    let compares = !VALUELESS.contains(&predicate);
    Ok((predicate.to_owned(), tested.filter(|_| compares)))
}

/// What the operand `operand` of a comparison of type `kind` is compared as: nothing for a
/// value (`%x`), an infinity, or a constant that is neither zero, subnormal nor the smallest
/// normal of `kind`.
fn constant(operand: &str, kind: FloatType) -> Result<Option<Tested>, String> {
    if operand.starts_with('%') || operand == "+inf" || operand == "-inf" {
        return Ok(None);
    }
    let value = if let Some(hex) = operand.strip_prefix("f0x") {
        // Hexadecimal digits only, as many as the type's: the standard parser alone would
        // also read a leading `+`.
        let bits = Some(hex)
            .filter(|digits| {
                digits.len() == kind.digits && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
            .and_then(|digits| u64::from_str_radix(digits, 16).ok())
            .ok_or_else(|| format!("a hexadecimal constant the gate does not read: {operand}"))?;
        // A float's constant is its own bits (the low four bytes), widened exactly.
        if kind.digits == 8 {
            let [b0, b1, b2, b3, _, _, _, _] = bits.to_le_bytes();
            f64::from(f32::from_bits(u32::from_le_bytes([b0, b1, b2, b3])))
        } else {
            f64::from_bits(bits)
        }
    } else {
        decimal(operand).ok_or_else(|| format!("an operand the gate does not read: {operand}"))?
    };
    let magnitude = value.to_bits() & !(1_u64 << 63_u32);
    Ok(if magnitude == 0 {
        Some(Tested::Zero)
    } else if magnitude < kind.smallest {
        Some(Tested::Subnormal)
    } else if magnitude == kind.smallest {
        Some(Tested::SmallestNormal)
    } else {
        None
    })
}

/// The value of `operand` if it is a decimal as LLVM writes one: an optional `-`, one digit,
/// a point, six digits, `e`, a sign and two or three digits (`-1.500000e+00`). Any other
/// spelling (`nan`, `inf`, `1.5`) is `None`, though Rust's parser would read some of them.
fn decimal(operand: &str) -> Option<f64> {
    let unsigned = operand.strip_prefix('-').unwrap_or(operand);
    let (mantissa, exponent) = unsigned.split_once('e')?;
    let (whole, fraction) = mantissa.split_once('.')?;
    let digits = exponent.strip_prefix(['+', '-'])?;
    let all_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let shaped = whole.len() == 1
        && fraction.len() == 6
        && (2..=3).contains(&digits.len())
        && all_digits(whole)
        && all_digits(fraction)
        && all_digits(digits);
    shaped.then(|| operand.parse::<f64>().ok()).flatten()
}

/// The names of the functions a WebAssembly module links, from its `name` custom section's
/// function names (subsection 1), as the linker writes them: the symbols of the IR's
/// `define` lines. A function the IR defines that the module does not name was not linked,
/// or was inlined into its callers, whose IR holds its body.
///
/// # Errors
///
/// Returns why when `module` is not a WebAssembly module of version 1, when a section or a
/// name runs past its end, when a name is not UTF-8, and when it holds no function names
/// (a module stripped of them could not tell what it links, so it is refused rather than
/// read as linking nothing), or two lists of them.
pub(crate) fn linked_functions(module: &[u8]) -> Result<Vec<String>, String> {
    let mut reader = Reader {
        bytes: module
            .strip_prefix(b"\0asm\x01\0\0\0")
            .ok_or("not a WebAssembly module of version 1")?,
    };
    let mut names = None;
    // Each section and subsection takes at least one byte, so a module holds no more of
    // them than its bytes: a bound that never ends a correct read early, and ends one that
    // reads nothing, as a reader taking no byte would.
    for _ in 0..module.len() {
        if reader.bytes.is_empty() {
            break;
        }
        let id = reader.byte()?;
        let mut section = Reader {
            bytes: reader.take()?,
        };
        if id == 0 && section.take()? == b"name" {
            for _ in 0..module.len() {
                if section.bytes.is_empty() {
                    break;
                }
                let sub = section.byte()?;
                let mut content = Reader {
                    bytes: section.take()?,
                };
                if sub == 1 {
                    if names.is_some() {
                        return Err("two lists of function names".to_owned());
                    }
                    let mut found = Vec::new();
                    for _ in 0..content.number()? {
                        let _index = content.number()?;
                        let name = core::str::from_utf8(content.take()?)
                            .map_err(|_| "a function name that is not UTF-8")?;
                        found.push(name.to_owned());
                    }
                    names = Some(found);
                }
            }
        }
    }
    names.ok_or_else(|| "no function names: the module was stripped of its name section".to_owned())
}

/// A cursor over the bytes of a WebAssembly module, every read checked against its end.
struct Reader<'bytes> {
    /// What is left to read.
    bytes: &'bytes [u8],
}

impl<'bytes> Reader<'bytes> {
    /// The next byte.
    fn byte(&mut self) -> Result<u8, String> {
        let (&first, rest) = self
            .bytes
            .split_first()
            .ok_or("a section that runs past its end")?;
        self.bytes = rest;
        Ok(first)
    }

    /// The next unsigned LEB128 number of at most 32 bits, as the format writes sizes,
    /// counts and indices.
    fn number(&mut self) -> Result<u32, String> {
        let mut value = 0_u32;
        for shift in [0_u32, 7, 14, 21, 28] {
            let byte = self.byte()?;
            let bits = u32::from(byte & 0x7f);
            if shift == 28 && bits > 0x0f_u32 {
                return Err("a number of more than 32 bits".to_owned());
            }
            value |= bits << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err("a number of more than 32 bits".to_owned())
    }

    /// The next run of bytes, its length a number before it.
    fn take(&mut self) -> Result<&'bytes [u8], String> {
        // A length the address space cannot hold runs past the end of any module.
        let length = usize::try_from(self.number()?).unwrap_or(usize::MAX);
        let (run, rest) = self
            .bytes
            .split_at_checked(length)
            .ok_or("a section that runs past its end")?;
        self.bytes = rest;
        Ok(run)
    }
}

#[cfg(test)]
#[path = "ir_tests.rs"]
mod tests;
