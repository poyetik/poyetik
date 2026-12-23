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

use crate::{Binary32, Binary64};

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
    /// A buffer written to is not the state's exact size.
    OtherSize {
        /// Its size, at most `u32::MAX`.
        given: u32,
        /// The state's exact size.
        exact: u32,
    },
    /// A field holds a value outside its range: a flag other than 0 or 1.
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
            Self::OtherSize { given, exact } => {
                write!(f, "the state is {exact} bytes, not {given}")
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

impl Reader<'_> {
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
