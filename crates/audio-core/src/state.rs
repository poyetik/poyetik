//! A box's state as one field list (`spec/engine-design.md`, decision 14, #12 step 28).
//!
//! [`crate::box_state!`] writes a state's struct and its encoding from the same list, so
//! that no field can be in the struct and missing from its bytes.
//!
//! Why: a box's state ([`crate::Split::State`]) is what `save` writes and `restore` reads;
//! one list for both makes "the encoder forgot a field" impossible, as [`crate::Split`]
//! makes "a box kept a value outside its state" impossible. Each field names its kind, a
//! closed list of this module ([`Exact`], [`Flushed`], [`Raw`]), and every value has exactly
//! one encoding, which the reader alone accepts: `write(read(b)) == b`.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use core::fmt;
use core::num::NonZeroU32;

use crate::{Binary32, Binary64, Precision, SampleRate};

/// Why a state's bytes were refused, or why a state could not be written: one closed set,
/// each with its code ([`StateError::code`]), the codes of `spec/engine-design.md`,
/// decision 14.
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
        /// How many, at most `u32::MAX`.
        extra: u32,
    },
    /// The record is of a format this engine does not read.
    RecordFormat {
        /// The record's format.
        format: u16,
    },
    /// The record is of another box type: another kind (built-in or module), name or hash.
    OtherBoxType,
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
    /// A buffer written to, or a record's payload, is not the state's exact size.
    OtherSize {
        /// Its size, at most `u32::MAX`.
        given: u32,
        /// The state's exact size.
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
    /// A raw field holds a NaN other than the canonical one.
    NonCanonicalNan {
        /// The field.
        field: &'static str,
        /// The NaN's bits.
        bits: u64,
    },
    /// A flushed field holds a subnormal number.
    Subnormal {
        /// The field.
        field: &'static str,
        /// Its bits.
        bits: u64,
    },
    /// A flushed field holds an infinity or a NaN.
    NonFinite {
        /// The field.
        field: &'static str,
        /// Its bits.
        bits: u64,
    },
}

impl StateError {
    /// Its code, which crosses the engine's interfaces: decision 14's table.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Truncated { .. } => 2,
            Self::Trailing { .. } => 3,
            Self::RecordFormat { .. } => 4,
            Self::OtherBoxType => 5,
            Self::OtherAlgorithm { .. } => 6,
            Self::StateVersion { .. } => 7,
            Self::OtherPrecision { .. } => 8,
            Self::OtherRate { .. } => 9,
            Self::OtherSize { .. } => 10,
            Self::OutOfRange { .. } => 11,
            Self::NonCanonicalNan { .. } => 12,
            Self::Subnormal { .. } => 13,
            Self::NonFinite { .. } => 14,
        }
    }
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Truncated { field } => write!(f, "the state ends inside field `{field}`"),
            Self::Trailing { extra } => {
                write!(f, "the state has {extra} bytes past its last field")
            }
            Self::RecordFormat { format } => write!(
                f,
                "the record is of format {format}, which this engine does not read"
            ),
            Self::OtherBoxType => write!(f, "the record is of another box type"),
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
                write!(f, "{given} bytes where exactly {exact} are written or read")
            }
            Self::OutOfRange { field, value } => {
                write!(f, "field `{field}` holds {value}, out of its range")
            }
            Self::NonCanonicalNan { field, bits } => write!(
                f,
                "field `{field}` holds a NaN other than the canonical one (0x{bits:016X})"
            ),
            Self::Subnormal { field, bits } => {
                write!(
                    f,
                    "field `{field}` holds a subnormal number (0x{bits:016X})"
                )
            }
            Self::NonFinite { field, bits } => write!(
                f,
                "field `{field}` holds a value that is not finite (0x{bits:016X})"
            ),
        }
    }
}

/// A state [`crate::box_state!`] wrote: its version, its exact size, and its encoding.
pub trait StateRecord: Sized {
    /// The state version of its box type, at least 1 (`spec/engine-design.md`,
    /// decision 14).
    const VERSION: u32;

    /// Its exact size in bytes, the sum of its fields' ([`Field::BYTES`]).
    const BYTES: u32;

    /// Writes it into `out`, of exactly [`StateRecord::BYTES`] bytes, each field in
    /// declaration order; on an error, `out` is as it was.
    ///
    /// # Errors
    ///
    /// [`StateError::Subnormal`] or [`StateError::NonFinite`] when a flushed field holds
    /// such a value, then [`StateError::OtherSize`] when `out` is not its exact size.
    fn write(&self, out: &mut [u8]) -> Result<(), StateError>;

    /// Reads the state `bytes` hold: exactly the bytes [`StateRecord::write`] writes.
    ///
    /// # Errors
    ///
    /// The first refusal met, field by field in declaration order:
    /// [`StateError::Truncated`], [`StateError::OutOfRange`],
    /// [`StateError::NonCanonicalNan`], [`StateError::Subnormal`] or
    /// [`StateError::NonFinite`]; then [`StateError::Trailing`].
    fn read(bytes: &[u8]) -> Result<Self, StateError>;
}

/// How a field of kind `Self` holding a `T` is written and read.
pub trait Field<T> {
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

/// The kind of a recursive value (a phase, a filter's memory): a float by its bits, never
/// subnormal nor non-finite, which decision 11's flush points keep out of a state.
#[derive(Debug)]
#[non_exhaustive]
pub enum Flushed {}

/// The kind of a held input (a delay line's samples): a float by its bits, any value, every
/// NaN written as the canonical NaN (`spec/box-contract.md`, section 3), the only NaN read.
#[derive(Debug)]
#[non_exhaustive]
pub enum Raw {}

/// The bytes left to read of a state, in order.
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
    pub const fn take<const N: usize>(
        &mut self,
        field: &'static str,
    ) -> Result<[u8; N], StateError> {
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

/// Writes `fields`, the bytes of a state's fields in order, into `out`.
///
/// It is [`crate::box_state!`]'s body of [`StateRecord::write`], which encodes every field
/// before it calls this, so that a refused field leaves `out` as it was.
///
/// # Errors
///
/// [`StateError::OtherSize`] when `out` is not `exact` bytes, `out` then as it was.
pub fn write_record(out: &mut [u8], exact: u32, fields: &[&[u8]]) -> Result<(), StateError> {
    let given = u32::try_from(out.len()).unwrap_or(u32::MAX);
    if given != exact {
        return Err(StateError::OtherSize { given, exact });
    }
    for (byte, written) in out
        .iter_mut()
        .zip(fields.iter().flat_map(|field| field.iter()))
    {
        *byte = *written;
    }
    Ok(())
}

/// Reads a state from `bytes` through `fields`, which reads each field of it in order
/// ([`crate::box_state!`]'s body of [`StateRecord::read`]), then refuses bytes left over.
///
/// # Errors
///
/// The first refusal of `fields`, then [`StateError::Trailing`].
pub fn read_record<T, F>(bytes: &[u8], fields: F) -> Result<T, StateError>
where
    F: FnOnce(&mut Reader<'_>) -> Result<T, StateError>,
{
    let mut reader = Reader { rest: bytes };
    let state = fields(&mut reader)?;
    if reader.rest.is_empty() {
        Ok(state)
    } else {
        Err(StateError::Trailing {
            extra: u32::try_from(reader.rest.len()).unwrap_or(u32::MAX),
        })
    }
}

/// The total of `sizes`, a state's size from its fields': `u32::MAX` past it, a size no
/// buffer of a state is given, so that such a state is never written.
#[must_use]
pub const fn total(sizes: &[u32]) -> u32 {
    let mut bytes: u32 = 0;
    let mut rest = sizes;
    while let [size, tail @ ..] = rest {
        bytes = bytes.saturating_add(*size);
        rest = tail;
    }
    bytes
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

/// What a box's state record is keyed on, besides its state's version: the instance's box
/// type, its algorithm version, its precision and its rate. A record is read only under the
/// key it was written with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecordKey<'name> {
    /// The box type.
    pub box_type: BoxType<'name>,
    /// The algorithm version of the box type (`spec/engine-design.md`, decision 29).
    pub algorithm: NonZeroU32,
    /// The precision the instance computes in.
    pub precision: Precision,
    /// The rate the instance runs at.
    pub rate: SampleRate,
}

impl<'name> RecordKey<'name> {
    /// The key of an instance of `box_type`, at `algorithm`, in `precision`, at `rate`.
    #[must_use]
    pub const fn of(
        box_type: BoxType<'name>,
        algorithm: NonZeroU32,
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
}

/// The size of the record of a state of type `T` under `key`; `u32::MAX` past it, a size no
/// buffer is given.
///
/// It is its header, 20 bytes then a built-in box type's name as a text (its length in 32
/// bits, then its bytes) or a module's 32 bytes of hash, then `T`'s bytes.
#[must_use]
pub fn box_record_bytes<T: StateRecord>(key: &RecordKey<'_>) -> u32 {
    let box_type = match key.box_type {
        BoxType::BuiltIn(name) => u32::try_from(name.len())
            .unwrap_or(u32::MAX)
            .saturating_add(4),
        BoxType::Module(_) => 32,
    };
    total(&[20, box_type, T::BYTES])
}

/// Writes `state`'s record under `key` into `out`.
///
/// The record is its format ([`RECORD_FORMAT`], 16 bits), its box type (8 bits, 0 built-in then its name as a text, or 1 module then its hash), its
/// algorithm version, its state version (32 bits each), its precision (its samples' width in
/// bits, 8 bits), its rate (hertz, 32 bits), its state's size (32 bits), then its state, all
/// little-endian.
///
/// # Errors
///
/// [`StateError::OtherSize`] when `out` is not the record's exact size
/// ([`box_record_bytes`]), then what writing the state refuses; `out` is then as it was.
pub fn write_box_record<T: StateRecord>(
    state: &T,
    key: &RecordKey<'_>,
    out: &mut [u8],
) -> Result<(), StateError> {
    let exact = box_record_bytes::<T>(key);
    let given = u32::try_from(out.len()).unwrap_or(u32::MAX);
    if given != exact {
        return Err(StateError::OtherSize { given, exact });
    }
    let payload = usize::try_from(T::BYTES).unwrap_or(usize::MAX);
    let (header, state_bytes) = out.split_at_mut(out.len().saturating_sub(payload));
    state.write(state_bytes)?;
    let format = RECORD_FORMAT.to_le_bytes();
    let (kind, name_len, name): (u8, [u8; 4], &[u8]) = match key.box_type {
        BoxType::BuiltIn(name) => (
            0,
            u32::try_from(name.len()).unwrap_or(u32::MAX).to_le_bytes(),
            name.as_bytes(),
        ),
        BoxType::Module(hash) => (1, [0; 4], hash),
    };
    let name_len: &[u8] = if kind == 0 { &name_len } else { &[] };
    let parts: [&[u8]; 9] = [
        &format,
        &[kind],
        name_len,
        name,
        &key.algorithm.get().to_le_bytes(),
        &T::VERSION.to_le_bytes(),
        &[key.precision.bits()],
        &key.rate.hz().to_le_bytes(),
        &T::BYTES.to_le_bytes(),
    ];
    for (slot, byte) in header
        .iter_mut()
        .zip(parts.iter().flat_map(|part| part.iter()))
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
/// [`StateError::OtherPrecision`], [`StateError::OtherRate`], [`StateError::OtherSize`] for
/// a state's size other than `T`'s, then what reading the state refuses.
pub fn read_box_record<T: StateRecord>(bytes: &[u8], key: &RecordKey<'_>) -> Result<T, StateError> {
    let mut reader = Reader { rest: bytes };
    let format = u16::from_le_bytes(reader.take("record format")?);
    if format != RECORD_FORMAT {
        return Err(StateError::RecordFormat { format });
    }
    let [kind] = reader.take::<1>("box type")?;
    let same = match (kind, key.box_type) {
        (0, BoxType::BuiltIn(name)) => {
            let len = u32::from_le_bytes(reader.take("box type name")?);
            usize::try_from(len).ok() == Some(name.len())
                && reader.take_bytes(name.len(), "box type name")? == name.as_bytes()
        }
        (1, BoxType::Module(hash)) => reader.take::<32>("box type hash")? == *hash,
        (0 | 1, _) => false,
        (value, _) => {
            return Err(StateError::OutOfRange {
                field: "box type",
                value: u64::from(value),
            });
        }
    };
    if !same {
        return Err(StateError::OtherBoxType);
    }
    let algorithm = u32::from_le_bytes(reader.take("algorithm version")?);
    if algorithm != key.algorithm.get() {
        return Err(StateError::OtherAlgorithm {
            given: algorithm,
            expected: key.algorithm.get(),
        });
    }
    let version = u32::from_le_bytes(reader.take("state version")?);
    if version != T::VERSION {
        return Err(StateError::StateVersion {
            given: version,
            supported: T::VERSION,
        });
    }
    let [precision] = reader.take::<1>("precision")?;
    if precision != key.precision.bits() {
        return Err(StateError::OtherPrecision {
            given: precision,
            expected: key.precision.bits(),
        });
    }
    let rate = u32::from_le_bytes(reader.take("sample rate")?);
    if rate != key.rate.hz() {
        return Err(StateError::OtherRate {
            given: rate,
            expected: key.rate.hz(),
        });
    }
    let length = u32::from_le_bytes(reader.take("payload length")?);
    if length != T::BYTES {
        return Err(StateError::OtherSize {
            given: length,
            exact: T::BYTES,
        });
    }
    T::read(reader.rest)
}

/// Writes an integer of `Exact` kind, of the size given: its little-endian bytes.
macro_rules! exact_integers {
    ($($integer:ty: $bytes:literal),*) => {$(
        impl Field<$integer> for Exact {
            const BYTES: u32 = $bytes;

            type Bytes = [u8; $bytes];

            fn encode(value: &$integer, _field: &'static str) -> Result<Self::Bytes, StateError> {
                Ok(value.to_le_bytes())
            }

            fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<$integer, StateError> {
                bytes.take(field).map(<$integer>::from_le_bytes)
            }
        }
    )*};
}

exact_integers!(u8: 1, u16: 2, u32: 4, u64: 8, i64: 8);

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

/// The bits of a binary64 exponent.
const EXPONENT_64: u64 = 0x7FF0_0000_0000_0000;

/// The bits of a binary32 exponent.
const EXPONENT_32: u32 = 0x7F80_0000;

/// The canonical binary64 NaN.
const CANONICAL_NAN_64: u64 = 0x7FF8_0000_0000_0000;

/// The canonical binary32 NaN.
const CANONICAL_NAN_32: u32 = 0x7FC0_0000;

/// `bits`, a binary64 value of field `field`, if a flushed field may hold it: zero or
/// normal.
const fn flushed_64(field: &'static str, bits: u64) -> Result<u64, StateError> {
    let exponent = bits & EXPONENT_64;
    if exponent == EXPONENT_64 {
        Err(StateError::NonFinite { field, bits })
    } else if exponent == 0 && bits & !(1 << 63) != 0 {
        Err(StateError::Subnormal { field, bits })
    } else {
        Ok(bits)
    }
}

/// `bits`, a binary32 value of field `field`, if a flushed field may hold it: zero or
/// normal.
fn flushed_32(field: &'static str, bits: u32) -> Result<u32, StateError> {
    let exponent = bits & EXPONENT_32;
    if exponent == EXPONENT_32 {
        Err(StateError::NonFinite {
            field,
            bits: u64::from(bits),
        })
    } else if exponent == 0 && bits & !(1 << 31) != 0 {
        Err(StateError::Subnormal {
            field,
            bits: u64::from(bits),
        })
    } else {
        Ok(bits)
    }
}

/// Whether `bits` are a binary64 NaN.
const fn is_nan_64(bits: u64) -> bool {
    bits & !(1 << 63) > EXPONENT_64
}

/// Whether `bits` are a binary32 NaN.
const fn is_nan_32(bits: u32) -> bool {
    bits & !(1 << 31) > EXPONENT_32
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

impl Field<Binary64> for Raw {
    const BYTES: u32 = 8;

    type Bytes = [u8; 8];

    fn encode(value: &Binary64, _field: &'static str) -> Result<[u8; 8], StateError> {
        let bits = value.to_bits();
        Ok(if is_nan_64(bits) {
            CANONICAL_NAN_64
        } else {
            bits
        }
        .to_le_bytes())
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<Binary64, StateError> {
        let bits = u64::from_le_bytes(bytes.take(field)?);
        if is_nan_64(bits) && bits != CANONICAL_NAN_64 {
            Err(StateError::NonCanonicalNan { field, bits })
        } else {
            Ok(Binary64::from_bits(bits))
        }
    }
}

impl Field<Binary32> for Raw {
    const BYTES: u32 = 4;

    type Bytes = [u8; 4];

    fn encode(value: &Binary32, _field: &'static str) -> Result<[u8; 4], StateError> {
        let bits = value.to_bits();
        Ok(if is_nan_32(bits) {
            CANONICAL_NAN_32
        } else {
            bits
        }
        .to_le_bytes())
    }

    fn read(field: &'static str, bytes: &mut Reader<'_>) -> Result<Binary32, StateError> {
        let bits = u32::from_le_bytes(bytes.take(field)?);
        if is_nan_32(bits) && bits != CANONICAL_NAN_32 {
            Err(StateError::NonCanonicalNan {
                field,
                bits: u64::from(bits),
            })
        } else {
            Ok(Binary32::from_bits(bits))
        }
    }
}

/// Writes a box's state type and its encoding from one field list (`spec/engine-design.md`,
/// decision 14).
///
/// It writes the struct, then [`StateRecord`], whose version is the one given, whose
/// size is the sum of its fields', and whose `write` and `read` take the fields in the
/// order listed, each through its kind ([`Exact`], [`Flushed`], [`Raw`]).
///
/// ```
/// audio_core::box_state! {
///     /// A ramp's state.
///     struct Ramp: version 1 {
///         /// Where it is.
///         at: audio_core::Binary64 as audio_core::state::Flushed,
///         /// How many frames are left.
///         left: u32 as audio_core::state::Exact,
///     }
/// }
/// assert_eq!(<Ramp as audio_core::state::StateRecord>::BYTES, 12);
/// ```
#[macro_export]
macro_rules! box_state {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident: version $version:literal {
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

        impl $crate::state::StateRecord for $name {
            const VERSION: u32 = $version;

            const BYTES: u32 = $crate::state::total(&[
                $(<$kind as $crate::state::Field<$type>>::BYTES),*
            ]);

            fn write(&self, out: &mut [u8]) -> ::core::result::Result<(), $crate::state::StateError> {
                $(
                    let $field = <$kind as $crate::state::Field<$type>>::encode(
                        &self.$field,
                        ::core::stringify!($field),
                    )?;
                )*
                $crate::state::write_record(
                    out,
                    Self::BYTES,
                    &[$(::core::convert::AsRef::<[u8]>::as_ref(&$field)),*],
                )
            }

            fn read(bytes: &[u8]) -> ::core::result::Result<Self, $crate::state::StateError> {
                $crate::state::read_record(bytes, |_reader| {
                    ::core::result::Result::Ok(Self {
                        $(
                            $field: <$kind as $crate::state::Field<$type>>::read(
                                ::core::stringify!($field),
                                _reader,
                            )?,
                        )*
                    })
                })
            }
        }
    };
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
