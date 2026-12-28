//! A box's state as one field list (`spec/engine-design.md`, decision 14, #12 step 28).
//!
//! [`crate::box_state!`] writes a state's struct and its encoding from the same list, so
//! that no field can be in the struct and missing from its bytes.
//!
//! Why: a box's state ([`crate::Split::State`]) is what `save` writes and `restore` reads;
//! one list for both makes "the encoder forgot a field" impossible, as [`crate::Split`]
//! makes "a box kept a value outside its state" impossible. Each field names its kind, a
//! closed list of this module ([`Exact`], [`Flushed`], [`Held`]), each for the types it lists
//! ([`Field`]'s implementors, sealed: no other crate adds one), and every value has exactly
//! one encoding, which the reader alone accepts: `write(read(b)) == b`, held by this
//! module's tests over every float kind's special values and seeded records of every kind,
//! the fuzzing of #12 step 62 for the rest. A state is written
//! only by the macro: [`StateFields`] is sealed by a hidden trait the macro alone implements,
//! and the split boxes gate of `cargo xtask check` refuses an impl of either written by hand
//! in the audio library's sources.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use core::fmt;
use core::num::NonZeroU32;

use crate::{
    AlgorithmVersion, Binary32, Binary64, MODE, ObjectSpec, Precision, Sample, SampleRate, flush,
};

/// The bits of a refused float, at its own width, so that a binary32's are never printed as a
/// binary64's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FloatBits {
    /// A binary32 value's bits.
    Binary32(u32),
    /// A binary64 value's bits.
    Binary64(u64),
}

impl fmt::Display for FloatBits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Binary32(bits) => write!(f, "0x{bits:08X}"),
            Self::Binary64(bits) => write!(f, "0x{bits:016X}"),
        }
    }
}

/// How a record's box type differs from the instance's ([`StateError::OtherBoxType`]),
/// carrying no text the record holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BoxTypeMismatch {
    /// The record is of the other kind: a module's read as a built-in's, or the reverse.
    Kind {
        /// The record's kind: 0 built-in, 1 module.
        given: u8,
        /// The instance's.
        expected: u8,
    },
    /// The record's built-in name is of another length.
    NameLength {
        /// The record's, in bytes.
        given: u32,
        /// The instance's, in bytes.
        expected: u64,
    },
    /// The record's built-in name is another of the same length.
    Name,
    /// The record's module hash is another.
    Hash,
}

impl fmt::Display for BoxTypeMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Kind { given, expected } => write!(
                f,
                "of kind {given}, not {expected} (0 a built-in box type, 1 a module)"
            ),
            Self::NameLength { given, expected } => {
                write!(f, "named in {given} bytes, not {expected}")
            }
            Self::Name => write!(f, "of another name"),
            Self::Hash => write!(f, "of another module's hash"),
        }
    }
}

/// Why a state's bytes were refused, or why a state could not be written: one closed set, each with
/// its code ([`StateError::code`]), the codes of `spec/engine-design.md`, decision 14.
///
/// Code 0 is no refusal and code 1 is reserved for a refusal before any state is read, so that the
/// codes cross the engine's interfaces beside a success; neither is a variant.
///
/// A variant named `Other…` is a record whose field differs from the instance's key or this
/// build's: it carries the record's value as `given` and the instance's as `expected`, or as
/// `exact` for a size, which has one right value, but `OtherBoxType`, which carries how it
/// differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StateError {
    /// The bytes end inside a field.
    Truncated {
        /// The field.
        field: &'static str,
    },
    /// Bytes follow the last field.
    Trailing {
        /// How many, counted in 64 bits, as [`StateError::OtherSize`]'s length is.
        extra: u64,
    },
    /// The record is of a format this engine does not read.
    RecordFormat {
        /// The record's format.
        format: u16,
    },
    /// The record is of another box type: another kind (built-in or module), name length, name
    /// or hash.
    OtherBoxType {
        /// How it differs.
        cause: BoxTypeMismatch,
    },
    /// The record is of another algorithm version of its box type
    /// (`spec/engine-design.md`, decision 29).
    OtherAlgorithm {
        /// The record's.
        given: u32,
        /// The instance's.
        expected: u32,
    },
    /// The record holds a state version its box type does not read.
    StateVersion {
        /// The record's.
        given: u32,
        /// The one its box type reads.
        supported: u32,
    },
    /// The record's samples are of another precision, by their width in bits.
    OtherPrecision {
        /// The record's.
        given: u8,
        /// The instance's.
        expected: u8,
    },
    /// The record is of another sample rate, in hertz.
    OtherRate {
        /// The record's.
        given: u32,
        /// The instance's.
        expected: u32,
    },
    /// A buffer written to is not the exact size of what is written into it: a state's or a
    /// record's.
    OtherSize {
        /// Its size.
        given: u64,
        /// The exact size of the state or the record.
        exact: u32,
    },
    /// A field holds a value outside its range: a flag other than 0 or 1, a record's box
    /// type other than 0 (built-in) or 1 (module).
    OutOfRange {
        /// The field.
        field: &'static str,
        /// The value.
        value: u64,
    },
    /// A held field holds a NaN other than the canonical one.
    NonCanonicalNan {
        /// The field.
        field: &'static str,
        /// The NaN's bits.
        bits: FloatBits,
    },
    /// A flushed field holds a subnormal number.
    Subnormal {
        /// The field.
        field: &'static str,
        /// Its bits.
        bits: FloatBits,
    },
    /// A flushed field holds an infinity or a NaN.
    NonFinite {
        /// The field.
        field: &'static str,
        /// Its bits.
        bits: FloatBits,
    },
    /// A record's size, or the fields' bytes given to [`__box_state::write_record`], passes
    /// `u32::MAX` bytes, the largest its 32-bit size field holds: a record whose header and
    /// state pass it, from a built-in box type's name of about 4 GiB (a state of
    /// [`crate::box_state!`] that large does not compile).
    TooLarge,
    /// The record was written by a build of another arithmetic mode
    /// (`spec/engine-design.md`, decision 10), whose renders differ.
    OtherMode {
        /// The record's mode, its flags.
        given: u64,
        /// This build's.
        expected: u64,
    },
    /// A field holds a value of its kind outside its state's domain, a set holding every value
    /// its box reaches, so that a value refused is one its box never reaches
    /// ([`StateFields::check_domain`]).
    OutOfDomain {
        /// The field.
        field: &'static str,
    },
    /// A record declares a state of another size than its box type's state.
    DeclaredSize {
        /// The size the record declares, in bytes.
        given: u32,
        /// The exact size of the box type's state.
        exact: u32,
    },
}

impl core::error::Error for StateError {}

impl StateError {
    /// Its code, which crosses the engine's interfaces: decision 14's table.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Truncated { .. } => 2,
            Self::Trailing { .. } => 3,
            Self::RecordFormat { .. } => 4,
            Self::OtherBoxType { .. } => 5,
            Self::OtherAlgorithm { .. } => 6,
            Self::StateVersion { .. } => 7,
            Self::OtherPrecision { .. } => 8,
            Self::OtherRate { .. } => 9,
            Self::OtherSize { .. } => 10,
            Self::OutOfRange { .. } => 11,
            Self::NonCanonicalNan { .. } => 12,
            Self::Subnormal { .. } => 13,
            Self::NonFinite { .. } => 14,
            Self::TooLarge => 15,
            Self::OtherMode { .. } => 16,
            Self::DeclaredSize { .. } => 17,
            Self::OutOfDomain { .. } => 18,
        }
    }
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Truncated { field } => write!(f, "the bytes end inside field `{field}`"),
            Self::Trailing { extra } => {
                write!(f, "the state has {extra} bytes past its last field")
            }
            Self::RecordFormat { format } => write!(
                f,
                "the record is of format {format}, which this engine does not read"
            ),
            Self::OtherBoxType { cause } => {
                write!(f, "the record is of another box type: {cause}")
            }
            Self::OtherAlgorithm { given, expected } => write!(
                f,
                "the record is of algorithm version {given}, not {expected}"
            ),
            Self::StateVersion { given, supported } => {
                write!(f, "the record holds state version {given}, not {supported}")
            }
            Self::OtherPrecision { given, expected } => write!(
                f,
                "the record's samples are of {given} bits, not {expected}"
            ),
            Self::OtherRate { given, expected } => {
                write!(f, "the record is at {given} Hz, not {expected} Hz")
            }
            Self::OtherSize { given, exact } => {
                write!(f, "{given} bytes where exactly {exact} are written")
            }
            Self::OutOfRange { field, value } => {
                write!(f, "field `{field}` holds {value}, out of its range")
            }
            Self::NonCanonicalNan { field, bits } => write!(
                f,
                "field `{field}` holds a NaN other than the canonical one ({bits})"
            ),
            Self::Subnormal { field, bits } => {
                write!(f, "field `{field}` holds a subnormal number ({bits})")
            }
            Self::NonFinite { field, bits } => write!(
                f,
                "field `{field}` holds a value that is not finite ({bits})"
            ),
            Self::TooLarge => write!(f, "the record's size passes 4,294,967,295 bytes"),
            Self::OutOfDomain { field } => {
                write!(
                    f,
                    "field `{field}` holds a value outside its state's domain"
                )
            }
            Self::DeclaredSize { given, exact } => write!(
                f,
                "the record declares a state of {given} bytes, not {exact}"
            ),
            Self::OtherMode { given, expected } => write!(
                f,
                "the record is of arithmetic mode 0x{given:016X}, not 0x{expected:016X}"
            ),
        }
    }
}

/// A state [`crate::box_state!`] wrote: its version, its exact size, and its encoding.
///
/// Implemented only by the macro, through its seal ([`__box_state::StateSeal`]); an impl
/// written by hand does not compile:
///
/// ```compile_fail,E0277
/// struct Mine;
///
/// impl audio_core::state::StateFields for Mine {
///     const VERSION: core::num::NonZeroU32 = core::num::NonZeroU32::MIN;
///     const BYTES: u32 = 0;
///
///     fn write(&self, _: &mut [u8]) -> Result<(), audio_core::state::StateError> {
///         Ok(())
///     }
///
///     fn check_domain(&self) -> Result<(), audio_core::state::StateError> {
///         Ok(())
///     }
///
///     fn read(_: &[u8]) -> Result<Self, audio_core::state::StateError> {
///         Ok(Self)
///     }
/// }
/// ```
///
/// The functions its encoding calls are the macro's alone too, under its hidden module,
/// never at this module's path:
///
/// ```compile_fail,E0425
/// let _ = audio_core::state::write_record(&mut [], &[]);
/// ```
///
/// ```compile_fail,E0425
/// let _ = audio_core::state::total(&[]);
/// ```
///
/// ```compile_fail,E0425
/// let _: Result<(), _> = audio_core::state::read_record(&[], |_| Ok(()));
/// ```
pub trait StateFields: Sized + __box_state::StateSeal {
    /// The state version of its box type, at least 1 (`spec/engine-design.md`,
    /// decision 14): a version 0 does not compile.
    ///
    /// ```compile_fail,E0080
    /// audio_core::box_state! {
    ///     /// A state of version 0.
    ///     struct Zero: version 0, domain (every value) {}
    /// }
    /// ```
    const VERSION: NonZeroU32;

    /// Its exact size in bytes, the sum of its fields' ([`Field::BYTES`]).
    const BYTES: u32;

    /// Writes it into `out`, of exactly [`StateFields::BYTES`] bytes, each field in
    /// declaration order; on an error, `out` is as it was.
    ///
    /// # Errors
    ///
    /// [`StateError::Subnormal`] or [`StateError::NonFinite`] when a flushed field holds
    /// such a value, then [`StateError::OutOfDomain`] when a field is outside its domain,
    /// then [`StateError::OtherSize`] when `out` is not its exact size: the fields first,
    /// since the size checked is the sum of their encoded lengths. [`StateError::TooLarge`]
    /// when that sum passes `u32::MAX`, which no state [`crate::box_state!`] declares reaches:
    /// its [`StateFields::BYTES`] is a constant the compiler refuses past 32 bits.
    fn write(&self, out: &mut [u8]) -> Result<(), StateError>;

    /// Whether it holds only values within its domain, a set holding every value its box reaches,
    /// by the domain clause its declaration names: `domain (every value)`, or `domain (<path>)`, a
    /// function of the state giving the first field outside its domain; a reader that checked the
    /// encoding only would install values no box reaches (a phase of 2^60, an increment of 5
    /// cycles).
    ///
    /// # Errors
    ///
    /// [`StateError::OutOfDomain`], naming the field.
    fn check_domain(&self) -> Result<(), StateError>;

    /// Reads the state `bytes` hold: exactly the bytes [`StateFields::write`] writes.
    ///
    /// # Errors
    ///
    /// The first refusal met, field by field in declaration order:
    /// [`StateError::Truncated`], [`StateError::OutOfRange`],
    /// [`StateError::NonCanonicalNan`], [`StateError::Subnormal`] or
    /// [`StateError::NonFinite`]; then [`StateError::Trailing`]; then
    /// [`StateError::OutOfDomain`].
    fn read(bytes: &[u8]) -> Result<Self, StateError>;
}

/// How a field of kind `Self` holding a `T` is written and read.
///
/// Sealed, so that the kinds and the types each holds are those this module lists, `Exact` for
/// `u8`, `u16`, `u32`, `u64`, `i64` and `bool`, `Flushed` and `Held` for `Binary64` and
/// `Binary32`.
///
/// Another crate can neither add a kind nor give a kind of this module another type:
///
/// ```compile_fail,E0277
/// enum Mine {}
///
/// impl audio_core::state::Field<u32> for Mine {
///     const BYTES: u32 = 4;
///     type Bytes = [u8; 4];
///
///     fn encode(value: &u32, _: &'static str) -> Result<[u8; 4], audio_core::state::StateError> {
///         Ok(value.to_le_bytes())
///     }
///
///     fn read(
///         field: &'static str,
///         _: &mut audio_core::state::Reader<'_>,
///     ) -> Result<u32, audio_core::state::StateError> {
///         Err(audio_core::state::StateError::Truncated { field })
///     }
/// }
/// ```
///
/// ```compile_fail,E0277
/// struct Counter(i32);
///
/// impl audio_core::state::Field<Counter> for audio_core::state::Exact {
///     const BYTES: u32 = 4;
///     type Bytes = [u8; 4];
///
///     fn encode(
///         value: &Counter,
///         _: &'static str,
///     ) -> Result<[u8; 4], audio_core::state::StateError> {
///         Ok(value.0.to_le_bytes())
///     }
///
///     fn read(
///         field: &'static str,
///         _: &mut audio_core::state::Reader<'_>,
///     ) -> Result<Counter, audio_core::state::StateError> {
///         Err(audio_core::state::StateError::Truncated { field })
///     }
/// }
/// ```
pub trait Field<T>: sealed::Sealed<T> {
    /// Its size in bytes, the length of its [`Field::Bytes`].
    const BYTES: u32;

    /// Its bytes: an array of [`Field::BYTES`] bytes.
    type Bytes: AsRef<[u8]>;

    /// The bytes of `value`, the field `field`.
    ///
    /// # Errors
    ///
    /// What the kind refuses to write ([`Flushed`]'s values), naming `field`.
    fn encode(value: &T, field: &'static str) -> Result<Self::Bytes, StateError>;

    /// Reads the field `field` from the start of `bytes`.
    ///
    /// # Errors
    ///
    /// [`StateError::Truncated`] when `bytes` end inside it, or what the kind refuses.
    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<T, StateError>;
}

/// The kind of a field written exactly as it is: an integer, little-endian, or a flag, one
/// byte, 0 or 1.
#[derive(Debug)]
#[non_exhaustive]
pub enum Exact {}

/// A float a box keeps zero or normal, refused both ways when subnormal or not finite.
///
/// The kind of a value a box keeps zero or normal: a recursive value (a phase, a filter's memory),
/// which decision 11's flush points keep out of the subnormal range, or one derived only from
/// flushed values (an increment from a parameter); a float by its bits, never subnormal, nor
/// non-finite, which the box laws keep out of a box's values and this kind refuses both ways.
#[derive(Debug)]
#[non_exhaustive]
pub enum Flushed {}

/// The kind of a held input (a delay line's samples): a float by its bits, any value, every NaN
/// written as the canonical NaN (`spec/box-contract.md`, section 3), the only NaN read.
///
/// So a held NaN is restored as the canonical NaN, whatever its sign and payload: the one exception
/// to a state restored bit for bit (`spec/engine-design.md`, decision 14), which keeps a state's
/// bytes the same on every target.
#[derive(Debug)]
#[non_exhaustive]
pub enum Held {}

/// The seal of [`Field`]: one impl per kind and type this module encodes.
mod sealed {
    use crate::{Binary32, Binary64};

    /// The kinds and the types each encodes.
    pub trait Sealed<T> {}
    impl Sealed<u8> for super::Exact {}
    impl Sealed<u16> for super::Exact {}
    impl Sealed<u32> for super::Exact {}
    impl Sealed<u64> for super::Exact {}
    impl Sealed<i64> for super::Exact {}
    impl Sealed<bool> for super::Exact {}
    impl Sealed<Binary64> for super::Flushed {}
    impl Sealed<Binary32> for super::Flushed {}
    impl Sealed<Binary64> for super::Held {}
    impl Sealed<Binary32> for super::Held {}
}

/// The bytes of `lengths` together, added in their order, a length or a total past
/// `u32::MAX` giving none: the size of a record's fields, and of a header's parts.
fn bytes_of(lengths: impl IntoIterator<Item = usize>) -> Option<u32> {
    let mut bytes: u32 = 0;
    for length in lengths {
        bytes = bytes.checked_add(u32::try_from(length).ok()?)?;
    }
    Some(bytes)
}

/// What [`crate::box_state!`] alone names: hidden, never written by hand.
#[doc(hidden)]
pub mod __box_state {
    /// The seal of [`super::StateFields`], which the macro implements for each state it writes.
    ///
    /// The split boxes gate of `cargo xtask check` refuses an impl of it, or of
    /// [`super::StateFields`], outside the macro in the audio library's sources.
    ///
    /// A crate that names this hidden path on purpose is outside what the seal holds.
    pub trait StateSeal {}

    /// Writes `fields`, the bytes of a state's fields in order, into `out`, of exactly their
    /// total length.
    ///
    /// It is [`crate::box_state!`]'s body of [`super::StateFields::write`], which encodes every
    /// field before it calls this, so that a refused field leaves `out` as it was; the length it
    /// checks is the fields' own, which is the state's [`super::StateFields::BYTES`] since each
    /// kind's bytes are of its declared size ([`super::Field::BYTES`]).
    ///
    /// # Errors
    ///
    /// [`super::StateError::TooLarge`] when the fields' bytes pass `u32::MAX`,
    /// [`super::StateError::OtherSize`] when `out` is not their length; `out` is then as it was.
    pub fn write_record(out: &mut [u8], fields: &[&[u8]]) -> Result<(), super::StateError> {
        let exact = super::bytes_of(fields.iter().map(|field| field.len()));
        super::exact_size(out.len(), exact)?;
        for (byte, written) in out
            .iter_mut()
            .zip(fields.iter().flat_map(|field| field.iter()))
        {
            *byte = *written;
        }
        Ok(())
    }

    /// Reads a state from `bytes` through `fields`, which reads each field of it in order
    /// ([`crate::box_state!`]'s body of [`super::StateFields::read`]), then refuses bytes left
    /// over.
    ///
    /// # Errors
    ///
    /// The first refusal of `fields`, then [`super::StateError::Trailing`].
    pub fn read_record<T, F>(bytes: &[u8], fields: F) -> Result<T, super::StateError>
    where
        F: FnOnce(&mut super::Reader<'_>) -> Result<T, super::StateError>,
    {
        let mut reader = super::Reader { rest: bytes };
        let state = fields(&mut reader)?;
        if reader.rest.is_empty() {
            Ok(state)
        } else {
            Err(super::trailing(reader.rest.len()))
        }
    }

    /// The total of `sizes`, a state's size from its fields', or none past `u32::MAX`: the
    /// checked sum [`state_bytes`] refuses on, so that no state's size saturates.
    #[must_use]
    pub const fn total(sizes: &[u32]) -> Option<u32> {
        let mut bytes: u32 = 0;
        let mut rest = sizes;
        while let [size, tail @ ..] = rest {
            let Some(added) = bytes.checked_add(*size) else {
                return None;
            };
            bytes = added;
            rest = tail;
        }
        Some(bytes)
    }

    /// A state's size from its fields' `sizes`, [`total`]'s: the whole of
    /// [`crate::box_state!`]'s `BYTES`. Use only in a constant.
    ///
    /// The macro writes its `BYTES` as this one call, in a constant, so that a state of
    /// 4 GiB or more fails to compile.
    ///
    /// # Panics
    ///
    /// When the sizes total more than `u32::MAX`, the largest `BYTES` holds. Evaluated in a
    /// constant, as the macro writes it, the panic is a compile error.
    ///
    /// One byte past `u32::MAX` does not compile, in the constant the macro writes (no field
    /// kind is wide enough to declare such a state in a test: the widest is 8 bytes):
    ///
    /// ```compile_fail,E0080
    /// const _: u32 = audio_core::state::__box_state::state_bytes(&[u32::MAX, 1]);
    ///
    /// fn main() {}
    /// ```
    ///
    /// while the largest size compiles:
    ///
    /// ```
    /// const _: u32 = audio_core::state::__box_state::state_bytes(&[u32::MAX - 1, 1]);
    ///
    /// fn main() {}
    /// ```
    #[must_use]
    #[expect(
        clippy::panic,
        reason = "evaluated only in the constant box_state! writes, where a panic is a compile error"
    )]
    pub const fn state_bytes(sizes: &[u32]) -> u32 {
        match total(sizes) {
            Some(bytes) => bytes,
            None => panic!("a state of 4 GiB or more"),
        }
    }
}

/// The bytes left to read of a state, in order: only this module takes them, through the
/// field kinds' reads.
///
/// ```compile_fail,E0624
/// fn take(reader: &mut audio_core::state::Reader<'_>) {
///     let _ = reader.take::<4>("field");
/// }
/// ```
#[derive(Debug)]
pub struct Reader<'bytes> {
    /// The bytes not yet read.
    rest: &'bytes [u8],
}

impl<'bytes> Reader<'bytes> {
    /// The next `N` bytes, those of field `field`.
    ///
    /// # Errors
    ///
    /// [`StateError::Truncated`] when fewer are left.
    const fn take<const N: usize>(&mut self, field: &'static str) -> Result<[u8; N], StateError> {
        let Some((head, tail)) = self.rest.split_first_chunk::<N>() else {
            return Err(StateError::Truncated { field });
        };
        self.rest = tail;
        Ok(*head)
    }

    /// The next `len` bytes, those of field `field`.
    ///
    /// # Errors
    ///
    /// [`StateError::Truncated`] when fewer are left.
    const fn take_bytes(
        &mut self,
        len: usize,
        field: &'static str,
    ) -> Result<&'bytes [u8], StateError> {
        let Some((head, tail)) = self.rest.split_at_checked(len) else {
            return Err(StateError::Truncated { field });
        };
        self.rest = tail;
        Ok(head)
    }
}

/// The refusal of `extra` bytes past a state's last field, counted in 64 bits, so that no
/// count is cut to 32 bits, as [`exact_size`] keeps a buffer's length.
fn trailing(extra: usize) -> StateError {
    StateError::Trailing {
        extra: u64::try_from(extra).unwrap_or(u64::MAX),
    }
}

/// Whether a buffer of `given` bytes is `exact` bytes: compared in 64 bits, so that no
/// length is cut to fit the size's 32 bits, a size past them (none) refused as such.
///
/// # Errors
///
/// [`StateError::TooLarge`] for no size, [`StateError::OtherSize`] for another length.
fn exact_size(given: usize, exact: Option<u32>) -> Result<(), StateError> {
    let exact = exact.ok_or(StateError::TooLarge)?;
    let given = u64::try_from(given).unwrap_or(u64::MAX);
    if given == u64::from(exact) {
        Ok(())
    } else {
        Err(StateError::OtherSize { given, exact })
    }
}

/// The layout of a box's state record this engine writes and reads: its header, then its
/// state ([`write_box_record`]).
pub const RECORD_FORMAT: u16 = 1;

/// What a box's state record names its box type by: a built-in box type by its name, a
/// module's by the SHA-256 of its bytes (`spec/engine-design.md`, decision 25).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BoxType<'name> {
    /// A built-in box type, by its name (`spec/box-contract.md`, section 4).
    BuiltIn(&'name str),
    /// A module's box type, by the SHA-256 of the module.
    Module(&'name [u8; 32]),
}

/// What a box's state record is keyed on: the instance's box type, its algorithm version, its
/// precision and its rate.
///
/// Besides these, every record carries its state's version and this build's arithmetic mode
/// ([`crate::MODE`]).
///
/// A record is read only under the key it was written with. Its parts are typed and private: a
/// built-in instance's key is derived from its spec and its sample type ([`RecordKey::of_spec`]),
/// so that its name, algorithm and precision cannot disagree with the instance's, its rate given by
/// its caller; [`RecordKey::of`] builds any key whole, a module's among them, whose spec carries no
/// hash until #36 step 2 loads a module by its content hash.
///
/// A state does not depend on the engine block (decision 2), and neither does its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordKey<'name> {
    /// The box type.
    box_type: BoxType<'name>,
    /// The algorithm version of the box type (`spec/engine-design.md`, decision 29).
    algorithm: AlgorithmVersion,
    /// The precision the instance computes in.
    precision: Precision,
    /// The rate the instance runs at.
    rate: SampleRate,
}

impl<'name> RecordKey<'name> {
    /// The key of an instance of `box_type`, at `algorithm`, in `precision`, at `rate`.
    ///
    /// Its algorithm is an [`AlgorithmVersion`], never a bare number:
    ///
    /// ```
    /// use audio_core::state::{BoxType, RecordKey};
    /// use audio_core::{AlgorithmVersion, Precision, SampleRate};
    ///
    /// let key = RecordKey::of(
    ///     BoxType::BuiltIn("osc~"),
    ///     AlgorithmVersion::FIRST,
    ///     Precision::Binary32,
    ///     SampleRate::HZ_48000,
    /// );
    /// # let _ = key;
    /// ```
    ///
    /// while the number an algorithm version holds does not compile:
    ///
    /// ```compile_fail,E0308
    /// use audio_core::state::{BoxType, RecordKey};
    /// use audio_core::{Precision, SampleRate};
    ///
    /// let key = RecordKey::of(
    ///     BoxType::BuiltIn("osc~"),
    ///     core::num::NonZeroU32::MIN,
    ///     Precision::Binary32,
    ///     SampleRate::HZ_48000,
    /// );
    /// # let _ = key;
    /// ```
    #[must_use]
    pub const fn of(
        box_type: BoxType<'name>,
        algorithm: AlgorithmVersion,
        precision: Precision,
        rate: SampleRate,
    ) -> Self {
        Self {
            box_type,
            algorithm,
            precision,
            rate,
        }
    }

    /// The key of an instance of the built-in box type `spec` computing in `S` at `rate`:
    /// its name, its algorithm version and `S`'s precision, from the types themselves.
    #[must_use]
    pub const fn of_spec<S: Sample>(spec: &'name ObjectSpec, rate: SampleRate) -> Self {
        Self::of(
            BoxType::BuiltIn(spec.name()),
            spec.algorithm_version(),
            S::PRECISION,
            rate,
        )
    }
}

/// The header of a box's state record: its fields' bytes, in the order they are written,
/// the one source of both the record's size ([`box_record_bytes`]) and its writer
/// ([`write_box_record`]); the reader takes the same fields in the same order, held by the
/// tests' literal records.
#[derive(Debug)]
struct Header<'name> {
    /// The record's format, [`RECORD_FORMAT`].
    format: [u8; 2],
    /// Its box type's kind: 0 built-in, 1 module.
    kind: [u8; 1],
    /// A built-in box type's name's length, in bytes, 32 bits; none for a module.
    name_len: Option<[u8; 4]>,
    /// The name's bytes, or the module's hash.
    name: &'name [u8],
    /// The algorithm version.
    algorithm: [u8; 4],
    /// The state version.
    version: [u8; 4],
    /// The precision, its samples' width in bits.
    precision: [u8; 1],
    /// This build's arithmetic mode, its flags.
    mode: [u8; 8],
    /// The rate, in hertz.
    rate: [u8; 4],
    /// The state's size, in bytes.
    size: [u8; 4],
}

/// The 4 bytes of a built-in box type's name length, little-endian, or none for a name of
/// 4 GiB or more, whose length its 32-bit field cannot hold: a pure function of the length,
/// so that both sides of the edge are tested without a name that long.
fn name_length(bytes: u64) -> Option<[u8; 4]> {
    u32::try_from(bytes).ok().map(u32::to_le_bytes)
}

impl<'name> Header<'name> {
    /// The header of a record of a state of type `T` under `key`, none for a name whose
    /// length passes its 32 bits.
    fn of<T: StateFields>(key: &RecordKey<'name>) -> Option<Self> {
        let (kind, name_len, name) = match key.box_type {
            BoxType::BuiltIn(name) => (
                0,
                Some(name_length(u64::try_from(name.len()).unwrap_or(u64::MAX))?),
                name.as_bytes(),
            ),
            BoxType::Module(hash) => (1, None, &hash[..]),
        };
        Some(Self {
            format: RECORD_FORMAT.to_le_bytes(),
            kind: [kind],
            name_len,
            name,
            algorithm: key.algorithm.get().to_le_bytes(),
            version: T::VERSION.get().to_le_bytes(),
            precision: [key.precision.bits()],
            mode: MODE.bits().to_le_bytes(),
            rate: key.rate.hz().to_le_bytes(),
            size: T::BYTES.to_le_bytes(),
        })
    }

    /// Its fields' bytes, in the order they are written.
    fn parts(&self) -> [&[u8]; 10] {
        [
            &self.format,
            &self.kind,
            self.name_len.as_ref().map_or(&[][..], |len| &len[..]),
            self.name,
            &self.algorithm,
            &self.version,
            &self.precision,
            &self.mode,
            &self.rate,
            &self.size,
        ]
    }

    /// Its size in bytes, the sum of its fields', with a state of `state` bytes; none past
    /// `u32::MAX`.
    fn record_bytes(&self, state: u32) -> Option<u32> {
        bytes_of(self.parts().iter().map(|part| part.len()))?.checked_add(state)
    }
}

/// The size of the record of a state of type `T` under `key`: its header's (whose layout
/// [`write_box_record`] gives), then `T`'s bytes; none past `u32::MAX`, a record that is
/// never written ([`StateError::TooLarge`]).
#[must_use]
pub fn box_record_bytes<T: StateFields>(key: &RecordKey<'_>) -> Option<u32> {
    Header::of::<T>(key)?.record_bytes(T::BYTES)
}

/// Writes `state`'s record under `key` into `out`.
///
/// The record is its format ([`RECORD_FORMAT`], 16 bits), its box type (8 bits, 0 for a
/// built-in box type then its name as a text, its length in 32 bits then its bytes, or 1 for
/// a module then the 32 bytes of its hash), its algorithm version, its state version (32
/// bits each), its precision (its samples' width in bits, 8 bits), this build's arithmetic
/// mode ([`crate::MODE`], its flags, 64 bits), its rate (hertz, 32 bits), its state's size
/// (32 bits), then its state, all little-endian.
///
/// # Errors
///
/// [`StateError::TooLarge`] when the record's size passes `u32::MAX`,
/// [`StateError::OtherSize`] when `out` is not its exact size ([`box_record_bytes`]), then
/// what writing the state refuses; `out` is then as it was. The size first, unlike a state's
/// own write: the header and the state's declared size give it before any field is encoded.
pub fn write_box_record<T: StateFields>(
    state: &T,
    key: &RecordKey<'_>,
    out: &mut [u8],
) -> Result<(), StateError> {
    let header = Header::of::<T>(key).ok_or(StateError::TooLarge)?;
    exact_size(out.len(), header.record_bytes(T::BYTES))?;
    let state_len = usize::try_from(T::BYTES).unwrap_or(usize::MAX);
    let (head, state_bytes) = out.split_at_mut(out.len().saturating_sub(state_len));
    state.write(state_bytes)?;
    for (slot, byte) in head
        .iter_mut()
        .zip(header.parts().iter().flat_map(|part| part.iter()))
    {
        *slot = *byte;
    }
    Ok(())
}

/// Reads a state of type `T` from `bytes`, its record ([`write_box_record`]) under `key`.
///
/// # Errors
///
/// In the order of its fields: [`StateError::Truncated`] when the bytes end inside one,
/// [`StateError::RecordFormat`], [`StateError::OtherBoxType`] (or
/// [`StateError::OutOfRange`] for a box type that is neither kind),
/// [`StateError::OtherAlgorithm`], [`StateError::StateVersion`],
/// [`StateError::OtherPrecision`], [`StateError::OtherMode`], [`StateError::OtherRate`],
/// [`StateError::DeclaredSize`] for
/// a state's size other than `T`'s, then what reading the state refuses.
pub fn read_box_record<T: StateFields>(bytes: &[u8], key: &RecordKey<'_>) -> Result<T, StateError> {
    let mut reader = Reader { rest: bytes };
    let format = u16::from_le_bytes(reader.take("record format")?);
    if format != RECORD_FORMAT {
        return Err(StateError::RecordFormat { format });
    }
    let [kind] = reader.take::<1>("box type")?;
    let mismatch = match (kind, key.box_type) {
        (0, BoxType::BuiltIn(name)) => {
            let len = u32::from_le_bytes(reader.take("box type name")?);
            let expected = u64::try_from(name.len()).unwrap_or(u64::MAX);
            if u64::from(len) != expected {
                Some(BoxTypeMismatch::NameLength {
                    given: len,
                    expected,
                })
            } else if reader.take_bytes(name.len(), "box type name")? != name.as_bytes() {
                Some(BoxTypeMismatch::Name)
            } else {
                None
            }
        }
        (1, BoxType::Module(hash)) => {
            (reader.take::<32>("box type hash")? != *hash).then_some(BoxTypeMismatch::Hash)
        }
        (1, BoxType::BuiltIn(_)) => Some(BoxTypeMismatch::Kind {
            given: kind,
            expected: 0,
        }),
        (0, BoxType::Module(_)) => Some(BoxTypeMismatch::Kind {
            given: kind,
            expected: 1,
        }),
        (value, _) => {
            return Err(StateError::OutOfRange {
                field: "box type",
                value: u64::from(value),
            });
        }
    };
    if let Some(cause) = mismatch {
        return Err(StateError::OtherBoxType { cause });
    }
    let algorithm = u32::from_le_bytes(reader.take("algorithm version")?);
    if algorithm != key.algorithm.get() {
        return Err(StateError::OtherAlgorithm {
            given: algorithm,
            expected: key.algorithm.get(),
        });
    }
    let version = u32::from_le_bytes(reader.take("state version")?);
    if version != T::VERSION.get() {
        return Err(StateError::StateVersion {
            given: version,
            supported: T::VERSION.get(),
        });
    }
    let [precision] = reader.take::<1>("sample precision")?;
    if precision != key.precision.bits() {
        return Err(StateError::OtherPrecision {
            given: precision,
            expected: key.precision.bits(),
        });
    }
    let mode = u64::from_le_bytes(reader.take("arithmetic mode")?);
    if mode != MODE.bits() {
        return Err(StateError::OtherMode {
            given: mode,
            expected: MODE.bits(),
        });
    }
    let rate = u32::from_le_bytes(reader.take("sample rate")?);
    if rate != key.rate.hz() {
        return Err(StateError::OtherRate {
            given: rate,
            expected: key.rate.hz(),
        });
    }
    let size = u32::from_le_bytes(reader.take("state size")?);
    if size != T::BYTES {
        return Err(StateError::DeclaredSize {
            given: size,
            exact: T::BYTES,
        });
    }
    T::read(reader.rest)
}

/// An integer of `Exact` kind: its 1 little-endian byte.
impl Field<u8> for Exact {
    const BYTES: u32 = 1;

    type Bytes = [u8; 1];

    fn encode(value: &u8, _field: &'static str) -> Result<Self::Bytes, StateError> {
        Ok(value.to_le_bytes())
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<u8, StateError> {
        bytes.take(field).map(u8::from_le_bytes)
    }
}

/// An integer of `Exact` kind: its 2 little-endian bytes.
impl Field<u16> for Exact {
    const BYTES: u32 = 2;

    type Bytes = [u8; 2];

    fn encode(value: &u16, _field: &'static str) -> Result<Self::Bytes, StateError> {
        Ok(value.to_le_bytes())
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<u16, StateError> {
        bytes.take(field).map(u16::from_le_bytes)
    }
}

/// An integer of `Exact` kind: its 4 little-endian bytes.
impl Field<u32> for Exact {
    const BYTES: u32 = 4;

    type Bytes = [u8; 4];

    fn encode(value: &u32, _field: &'static str) -> Result<Self::Bytes, StateError> {
        Ok(value.to_le_bytes())
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<u32, StateError> {
        bytes.take(field).map(u32::from_le_bytes)
    }
}

/// An integer of `Exact` kind: its 8 little-endian bytes.
impl Field<u64> for Exact {
    const BYTES: u32 = 8;

    type Bytes = [u8; 8];

    fn encode(value: &u64, _field: &'static str) -> Result<Self::Bytes, StateError> {
        Ok(value.to_le_bytes())
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<u64, StateError> {
        bytes.take(field).map(u64::from_le_bytes)
    }
}

/// An integer of `Exact` kind: its 8 little-endian bytes.
impl Field<i64> for Exact {
    const BYTES: u32 = 8;

    type Bytes = [u8; 8];

    fn encode(value: &i64, _field: &'static str) -> Result<Self::Bytes, StateError> {
        Ok(value.to_le_bytes())
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<i64, StateError> {
        bytes.take(field).map(i64::from_le_bytes)
    }
}

impl Field<bool> for Exact {
    const BYTES: u32 = 1;

    type Bytes = [u8; 1];

    fn encode(value: &bool, _field: &'static str) -> Result<[u8; 1], StateError> {
        Ok([u8::from(*value)])
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<bool, StateError> {
        match bytes.take::<1>(field)? {
            [0] => Ok(false),
            [1] => Ok(true),
            [value] => Err(StateError::OutOfRange {
                field,
                value: u64::from(value),
            }),
        }
    }
}

/// `bits`, a binary64 value of field `field`, if a flushed field may hold it: finite
/// ([`flush::finite_bits_64`]) and kept by the flush of decision 11 ([`flush::binary64`]),
/// so zero or normal.
const fn flushed_64(field: &'static str, bits: u64) -> Result<u64, StateError> {
    if !flush::finite_bits_64(bits) {
        Err(StateError::NonFinite {
            field,
            bits: FloatBits::Binary64(bits),
        })
    } else if flush::binary64(f64::from_bits(bits)).to_bits() != bits {
        Err(StateError::Subnormal {
            field,
            bits: FloatBits::Binary64(bits),
        })
    } else {
        Ok(bits)
    }
}

/// `bits`, a binary32 value of field `field`, if a flushed field may hold it, as
/// [`flushed_64`].
const fn flushed_32(field: &'static str, bits: u32) -> Result<u32, StateError> {
    if !flush::finite_bits_32(bits) {
        Err(StateError::NonFinite {
            field,
            bits: FloatBits::Binary32(bits),
        })
    } else if flush::binary32(f32::from_bits(bits)).to_bits() != bits {
        Err(StateError::Subnormal {
            field,
            bits: FloatBits::Binary32(bits),
        })
    } else {
        Ok(bits)
    }
}

impl Field<Binary64> for Flushed {
    const BYTES: u32 = 8;

    type Bytes = [u8; 8];

    fn encode(value: &Binary64, field: &'static str) -> Result<[u8; 8], StateError> {
        flushed_64(field, value.to_bits()).map(u64::to_le_bytes)
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<Binary64, StateError> {
        let bits = u64::from_le_bytes(bytes.take(field)?);
        flushed_64(field, bits).map(Binary64::from_bits)
    }
}

impl Field<Binary32> for Flushed {
    const BYTES: u32 = 4;

    type Bytes = [u8; 4];

    fn encode(value: &Binary32, field: &'static str) -> Result<[u8; 4], StateError> {
        flushed_32(field, value.to_bits()).map(u32::to_le_bytes)
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<Binary32, StateError> {
        let bits = u32::from_le_bytes(bytes.take(field)?);
        flushed_32(field, bits).map(Binary32::from_bits)
    }
}

impl Field<Binary64> for Held {
    const BYTES: u32 = 8;

    type Bytes = [u8; 8];

    fn encode(value: &Binary64, _field: &'static str) -> Result<[u8; 8], StateError> {
        Ok(flush::canonical_bits_64(value.to_bits()).to_le_bytes())
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<Binary64, StateError> {
        let bits = u64::from_le_bytes(bytes.take(field)?);
        if flush::canonical_bits_64(bits) == bits {
            Ok(Binary64::from_bits(bits))
        } else {
            Err(StateError::NonCanonicalNan {
                field,
                bits: FloatBits::Binary64(bits),
            })
        }
    }
}

impl Field<Binary32> for Held {
    const BYTES: u32 = 4;

    type Bytes = [u8; 4];

    fn encode(value: &Binary32, _field: &'static str) -> Result<[u8; 4], StateError> {
        Ok(flush::canonical_bits_32(value.to_bits()).to_le_bytes())
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<Binary32, StateError> {
        let bits = u32::from_le_bytes(bytes.take(field)?);
        if flush::canonical_bits_32(bits) == bits {
            Ok(Binary32::from_bits(bits))
        } else {
            Err(StateError::NonCanonicalNan {
                field,
                bits: FloatBits::Binary32(bits),
            })
        }
    }
}

/// Writes a box's state type and its encoding from one field list (`spec/engine-design.md`,
/// decision 14).
///
/// It writes the struct, then [`StateFields`], whose version is the one given, whose
/// size is the sum of its fields', whose `write` and `read` take the fields in the
/// order listed, each through its kind ([`Exact`], [`Flushed`], [`Held`]), and whose
/// domain is the clause it names, required: `domain (every value)` when every value of
/// each field's kind is one its box may reach, or `domain (<path>)`, a function
/// `fn(&State) -> Result<(), &'static str>` giving the first field outside it, which
/// `write` and `read` both check ([`StateFields::check_domain`]).
///
/// ```
/// audio_core::box_state! {
///     /// A ramp's state.
///     struct Ramp: version 1, domain (every value) {
///         /// Where it is.
///         at: audio_core::Binary64 as audio_core::state::Flushed,
///         /// How many frames are left.
///         left: u32 as audio_core::state::Exact,
///     }
/// }
/// assert_eq!(<Ramp as audio_core::state::StateFields>::BYTES, 12);
/// ```
#[macro_export]
macro_rules! box_state {
    (@domain (every value), $state:expr) => {
        ::core::result::Result::Ok(())
    };
    (@domain ($check:path), $state:expr) => {
        match $check($state) {
            ::core::result::Result::Ok(()) => ::core::result::Result::Ok(()),
            ::core::result::Result::Err(field) => {
                ::core::result::Result::Err($crate::state::StateError::OutOfDomain { field })
            }
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident: version $version:literal, domain $domain:tt {
            $(
                $(#[$field_meta:meta])*
                $field_vis:vis $field:ident: $type:ty as $kind:ty
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis struct $name {
            $(
                $(#[$field_meta])*
                $field_vis $field: $type,
            )*
        }

        impl $crate::state::__box_state::StateSeal for $name {}

        // Free constants are evaluated where they are declared, an impl's only where they are
        // used: these two make a version 0 and a state of 4 GiB or more fail to compile.
        const _: u32 = <$name as $crate::state::StateFields>::VERSION.get();
        const _: u32 = <$name as $crate::state::StateFields>::BYTES;

        impl $crate::state::StateFields for $name {
            const VERSION: ::core::num::NonZeroU32 = match ::core::num::NonZeroU32::new($version) {
                ::core::option::Option::Some(version) => version,
                ::core::option::Option::None => ::core::panic!("a state version is at least 1"),
            };

            const BYTES: u32 = $crate::state::__box_state::state_bytes(&[
                $(<$kind as $crate::state::Field<$type>>::BYTES),*
            ]);

            fn write(
                &self,
                out: &mut [u8],
            ) -> ::core::result::Result<(), $crate::state::StateError> {
                $(
                    let $field = <$kind as $crate::state::Field<$type>>::encode(
                        &self.$field,
                        ::core::stringify!($field),
                    )?;
                )*
                $crate::state::StateFields::check_domain(self)?;
                $crate::state::__box_state::write_record(
                    out,
                    &[$(::core::convert::AsRef::<[u8]>::as_ref(&$field)),*],
                )
            }

            fn check_domain(&self) -> ::core::result::Result<(), $crate::state::StateError> {
                $crate::box_state!(@domain $domain, self)
            }

            fn read(bytes: &[u8]) -> ::core::result::Result<Self, $crate::state::StateError> {
                $crate::state::__box_state::read_record(bytes, |_reader| {
                    ::core::result::Result::Ok(Self {
                        $(
                            $field: <$kind as $crate::state::Field<$type>>::read(
                                ::core::stringify!($field),
                                _reader,
                            )?,
                        )*
                    })
                })
                .and_then(|state| {
                    $crate::state::StateFields::check_domain(&state)?;
                    ::core::result::Result::Ok(state)
                })
            }
        }
    };
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
