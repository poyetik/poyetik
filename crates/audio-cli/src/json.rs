//! The reading of the JSON documents `audio-cli` takes (cases, the live vector): each JSON
//! object read as a JSON object only, each optional field never `null`, as every other
//! reader of the formats reads them.

use serde::Deserialize;

/// What a type read as a JSON object must be, as its refusals say it.
pub(crate) trait Shaped {
    /// The shape: what it is, and the fields of its JSON object.
    const SHAPE: &'static str;
}

/// A JSON object read as `T`, its fields by name, refused when written in any other form: a
/// derived struct also takes a JSON array of its fields in order (`[48000, 1]` for a case),
/// which the oracle and `@poyetik/audio-wasm` refuse, so every reader of a format accepts the
/// same documents. Its refusals say `T`'s [`Shaped::SHAPE`], never a Rust type's name.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Object<T>(pub(crate) T);

impl<'de, T: Deserialize<'de> + Shaped> Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// The visitor of a JSON object, handing its entries to `T`'s own reader.
        struct Entries<T>(core::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de> + Shaped> serde::de::Visitor<'de> for Entries<T> {
            type Value = T;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str(T::SHAPE)
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
            }
        }
        deserializer
            .deserialize_map(Entries(core::marker::PhantomData))
            .map(Self)
    }
}

/// An optional field that, when present, holds a value: `null` refused, as the oracle and
/// `@poyetik/audio-wasm` refuse it, so that each reader of a format accepts one spelling (a
/// field is `None` only when absent).
pub(crate) fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}
