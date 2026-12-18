//! Reads patches in the JSON patch format (see `spec/patch-format.md`), and, for tests, a
//! draft of its next version ([`read_patch`] with [`Read::Drafts`]), which every command a
//! user runs refuses ([`parse_patch`]).
//!
//! This is the boundary where untrusted text becomes a typed [`Patch`]: the structure
//! is validated here (size, format version, field names and types, unique boxes, cables
//! and parameter names); box types, parameters
//! and ports are then validated against the registry by [`audio_core::Plan::build`].
//!
//! `no_std` and free of `unsafe`, like the core, so that every target (native, WASM,
//! embedded) reads patches with exactly the same code.

#![no_std]
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
// A public enum that may gain a variant is `#[non_exhaustive]`, so that adding one breaks no
// caller; one that is closed by its decision says why where it is declared.
#![deny(clippy::exhaustive_enums)]
#![deny(clippy::exhaustive_structs)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;

use audio_core::host::needs_escape;
use audio_core::{Connection, CoreError, Inlet, Node, NodeId, Patch};
use serde::de::{self, Deserialize, Deserializer, MapAccess, Visitor};
use serde_derive::Deserialize;

/// The released format version this crate reads.
pub const FORMAT: u32 = 1;

/// The format version being drafted, which a read opened for drafts reads
/// ([`Read::Drafts`]; `spec/patch-format.md`, "Version 2, a draft").
pub const DRAFT_FORMAT: u32 = 2;

/// The draft of [`DRAFT_FORMAT`] this crate reads, the latest: a document of another draft
/// is refused ([`PatchError::OtherDraft`]).
pub const DRAFT: u32 = 2;

/// The documents a read accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a draft is read or refused: a third way would be a new decision of spec/patch-format.md"
)]
pub enum Read {
    /// The released format only: what every command a user runs reads, so that no file of
    /// theirs depends on a format that can still change.
    Released,
    /// The released format and the latest draft of the next: for tests only.
    Drafts,
}

/// Largest patch document read, in bytes (16 MiB).
///
/// Checked before parsing, so that an oversized document is refused without being
/// parsed. Every reader bounds what it holds to this size too, before reading the
/// patch whole: `audio-cli` reads at most one byte past it, and the WebAssembly engine
/// exports it (`engine_max_patch_bytes`) for JavaScript to refuse a longer patch before
/// copying it into the module memory.
pub const MAX_PATCH_BYTES: usize = 16 * 1024 * 1024;

/// Longest message [`safe_message`] returns, in characters after escaping: a message may
/// quote a document of up to [`MAX_PATCH_BYTES`].
pub const MAX_MESSAGE_CHARS: usize = 1_000;

/// `message` made safe to show, on one line and bounded.
///
/// Every character that could break the line or drive a terminal
/// ([`audio_core::host::needs_escape`]) is escaped as `\u{..}`;
/// past [`MAX_MESSAGE_CHARS`] characters (escapes counted whole, never split), the text
/// is cut and marked with `…`.
///
/// The messages of this crate and of [`audio_core::Plan::build`] quote untrusted text
/// from a document (box types, parameter and field names, which the JSON reader echoes
/// too), and `references.json` and file names hold untrusted text as well: what shows
/// them passes it through this one function, whatever produced it: the error line of
/// `audio-cli` and each line it writes on stdout (its usage apart, which quotes
/// nothing), and the explanation of a rejected patch in the WebAssembly engine.
#[must_use]
pub fn safe_message(message: &str) -> String {
    let mut safe = String::new();
    // Where to cut if the message is too long: after the last whole character (or
    // escape) that leaves room for the `…`.
    let mut cut = 0_usize;
    let mut used = 0_usize;
    for character in message.chars() {
        let piece = if needs_escape(character) {
            character.escape_unicode().to_string()
        } else {
            String::from(character)
        };
        used = used.saturating_add(piece.chars().count());
        if used > MAX_MESSAGE_CHARS {
            safe.truncate(cut);
            safe.push('…');
            return safe;
        }
        safe.push_str(&piece);
        if used < MAX_MESSAGE_CHARS {
            cut = safe.len();
        }
    }
    safe
}

/// Why a patch document was rejected.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum PatchError {
    /// The document is longer than [`MAX_PATCH_BYTES`] (its length in bytes).
    TooLarge(usize),
    /// The text is not valid JSON, or does not have the expected structure.
    Invalid(String),
    /// The document declares a format version this crate does not read.
    UnsupportedFormat(u32),
    /// The document is a draft of [`DRAFT_FORMAT`], and the read is not opened for drafts.
    Draft,
    /// The document is a draft of [`DRAFT_FORMAT`] other than [`DRAFT`] (the draft it
    /// declares).
    OtherDraft(u32),
    /// The document is well formed but is not a valid patch (duplicate box or cable,
    /// too many boxes or cables): one of the patch's own refusals, never an output stage's.
    Patch(CoreError),
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(bytes) => write!(
                f,
                "patch too large: {bytes} bytes (at most {MAX_PATCH_BYTES})"
            ),
            Self::Invalid(reason) => write!(f, "invalid patch: {reason}"),
            Self::UnsupportedFormat(version) => {
                write!(f, "unsupported patch format {version} (expected {FORMAT})")
            }
            Self::Draft => write!(
                f,
                "patch format {DRAFT_FORMAT} is a draft, which this reader does not read (expected {FORMAT})"
            ),
            Self::OtherDraft(draft) => write!(
                f,
                "patch format {DRAFT_FORMAT} draft {draft} is not the draft this reader reads (expected draft {DRAFT})"
            ),
            Self::Patch(error) => write!(f, "invalid patch: {error}"),
        }
    }
}

impl core::error::Error for PatchError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Patch(error) => Some(error),
            Self::TooLarge(_)
            | Self::Invalid(_)
            | Self::UnsupportedFormat(_)
            | Self::Draft
            | Self::OtherDraft(_) => None,
        }
    }
}

/// Parameter values by name, refusing a name given twice (a JSON object may repeat a
/// key; which value wins would be a parser detail, so the document is refused): each read
/// as the binary32 version 1 states, then held as the binary64 a patch holds, which
/// widens it exactly.
///
/// `V` is the type a value is read as: `f32` in version 1, `f64` in a draft of version 2.
#[derive(Debug)]
struct Params<V>(BTreeMap<String, f64>, PhantomData<V>);

impl<V> Default for Params<V> {
    fn default() -> Self {
        Self(BTreeMap::new(), PhantomData)
    }
}

impl<'de, V: Deserialize<'de> + Into<f64>> Deserialize<'de> for Params<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ParamsVisitor(PhantomData))
    }
}

/// Reads [`Params`], one entry at a time, each value as a `V`.
struct ParamsVisitor<V>(PhantomData<V>);

impl<'de, V: Deserialize<'de> + Into<f64>> Visitor<'de> for ParamsVisitor<V> {
    type Value = Params<V>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "an object of parameter values")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Params<V>, A::Error> {
        let mut params = BTreeMap::new();
        while let Some((name, value)) = map.next_entry::<String, V>()? {
            if params.contains_key(&name) {
                return Err(de::Error::custom(alloc::format!(
                    "parameter `{name}` is given twice"
                )));
            }
            let _: Option<f64> = params.insert(name, value.into());
        }
        Ok(Params(params, PhantomData))
    }
}

/// A version-1 patch document, as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    /// Format version.
    format: u32,
    /// Boxes, their values read as binary32.
    nodes: Vec<NodeDocument<f32>>,
    /// Cables.
    connections: Vec<ConnectionDocument<PortIndex>>,
}

/// A patch document of [`DRAFT_FORMAT`], as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftDocument {
    /// Format version, [`DRAFT_FORMAT`] (read before this document is).
    #[expect(
        dead_code,
        reason = "read to be refused unknown, never used: Version holds it"
    )]
    format: u32,
    /// The draft the document is written in.
    draft: u32,
    /// Boxes, their values read as binary64.
    nodes: Vec<NodeDocument<f64>>,
    /// Cables, in their order (`spec/patch-format.md`; until message ports, no plan reads it),
    /// each ending on an inlet or a parameter.
    connections: Vec<ConnectionDocument<DraftInlet>>,
}

/// A patch document of any version, its format version alone read: what tells a document
/// of another version from one this version cannot read.
#[derive(Debug, Deserialize)]
struct Version {
    /// Format version.
    format: u32,
}

/// A document of [`DRAFT_FORMAT`], its draft alone read: what tells a document of another
/// draft from one this draft cannot read.
#[derive(Debug, Deserialize)]
struct DraftNumber {
    /// The draft, if the document says it as a number.
    #[serde(default)]
    draft: Option<u32>,
}

/// A box, as written, its values read as `V`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "V: Deserialize<'de> + Into<f64>"))]
struct NodeDocument<V> {
    /// Identifier.
    id: u32,
    /// Box type.
    #[serde(rename = "box")]
    kind: String,
    /// Parameter values by name.
    #[serde(default)]
    params: Params<V>,
}

/// A port's index in a cable.
type PortIndex = u16;

/// A cable, as written: `[node id, port index]` at each end, its end `I`: a port index in
/// version 1, a port index or a parameter's name in the draft ([`DraftInlet`]).
///
/// Port indices are [`PortIndex`] (0 to 65535, as the format states), not `usize`: a pointer-wide
/// type would accept on a 64-bit target what a 32-bit one (WebAssembly) refuses, so the
/// same document would fail differently on each.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionDocument<I> {
    /// Source box and outlet.
    from: (u32, PortIndex),
    /// Destination box and where the cable ends on it.
    to: (u32, I),
}

/// Where a cable of the draft ends, as written: an inlet's index (0 to 65535), or a
/// parameter's name, a string (`"to": [2, "frequency"]`).
#[derive(Debug)]
enum DraftInlet {
    /// An inlet, by its index.
    Port(PortIndex),
    /// A parameter, by its name.
    Param(String),
}

impl<'de> Deserialize<'de> for DraftInlet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(DraftInletVisitor)
    }
}

/// Reads a [`DraftInlet`]: an integer from 0 to 65535, or a string.
struct DraftInletVisitor;

impl Visitor<'_> for DraftInletVisitor {
    type Value = DraftInlet;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an inlet's index from 0 to 65535 or a parameter's name")
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<DraftInlet, E> {
        PortIndex::try_from(value)
            .map(DraftInlet::Port)
            .map_err(|_| E::invalid_value(de::Unexpected::Unsigned(value), &self))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<DraftInlet, E> {
        Ok(DraftInlet::Param(String::from(value)))
    }
}

/// Where a cable ends, read from what a document writes.
trait End {
    /// The end, as a patch holds it.
    fn inlet(self) -> Inlet;
}

impl End for PortIndex {
    fn inlet(self) -> Inlet {
        Inlet::Port(self)
    }
}

impl End for DraftInlet {
    fn inlet(self) -> Inlet {
        match self {
            Self::Port(index) => index.inlet(),
            Self::Param(name) => Inlet::Param(name.into_boxed_str()),
        }
    }
}

/// Reads a patch document of the released format ([`FORMAT`]), refusing a draft: what every
/// command a user runs reads.
///
/// # Errors
///
/// As [`read_patch`] with [`Read::Released`].
pub fn parse_patch(json: &str) -> Result<Patch, PatchError> {
    read_patch(json, Read::Released)
}

/// Reads a patch document of the released format, or, opened for drafts, of the latest
/// draft of the next ([`DRAFT_FORMAT`], [`DRAFT`]).
///
/// # Errors
///
/// Returns [`PatchError::TooLarge`] beyond [`MAX_PATCH_BYTES`], [`PatchError::Invalid`]
/// when the text is not JSON or has unknown, missing, mistyped or repeated fields,
/// [`PatchError::UnsupportedFormat`] for another format version, [`PatchError::Draft`] for
/// a draft when `read` is [`Read::Released`], [`PatchError::OtherDraft`] for a draft other
/// than [`DRAFT`], and [`PatchError::Patch`] for a duplicate box or cable or too many of
/// them.
// Inlined, so that `parse_patch`'s constant `Read::Released` may leave the draft's reader out
// of every program that reads only released patches: it did on 2026-12-12, the WebAssembly
// engine's module smaller by the draft's reader, for no cost (spec/benchmarks.md, "The
// draft's reader left out of the engine"). An inlining hint is no guarantee, and nothing
// asserts the reader's absence: only the module size's tolerance would see it return, until
// #3 step 15 leaves it out by structure.
#[inline]
pub fn read_patch(json: &str, read: Read) -> Result<Patch, PatchError> {
    if json.len() > MAX_PATCH_BYTES {
        return Err(PatchError::TooLarge(json.len()));
    }
    let format = match serde_json::from_str::<Document>(json) {
        Ok(document) if document.format == FORMAT => {
            return built(document.nodes, document.connections);
        }
        Ok(document) => document.format,
        // A document this version does not read is refused for its version, never for a
        // field it names otherwise: read again for its version alone, only when it failed,
        // so that a document of the released format read whole is read once.
        Err(error) => match serde_json::from_str::<Version>(json) {
            Ok(Version { format }) if format != FORMAT => format,
            _ => return Err(PatchError::Invalid(error.to_string())),
        },
    };
    match (format, read) {
        (DRAFT_FORMAT, Read::Drafts) => draft(json),
        (DRAFT_FORMAT, Read::Released) => Err(PatchError::Draft),
        _ => Err(PatchError::UnsupportedFormat(format)),
    }
}

/// Reads a document of [`DRAFT_FORMAT`]: [`DRAFT`], or refused for the draft it declares,
/// whatever else it holds.
///
/// # Errors
///
/// As [`read_patch`], for a document of [`DRAFT_FORMAT`] read opened for drafts.
fn draft(json: &str) -> Result<Patch, PatchError> {
    match serde_json::from_str::<DraftDocument>(json) {
        Ok(document) if document.draft == DRAFT => built(document.nodes, document.connections),
        Ok(document) => Err(PatchError::OtherDraft(document.draft)),
        Err(error) => match serde_json::from_str::<DraftNumber>(json) {
            Ok(DraftNumber { draft: Some(draft) }) if draft != DRAFT => {
                Err(PatchError::OtherDraft(draft))
            }
            _ => Err(PatchError::Invalid(error.to_string())),
        },
    }
}

/// The patch of a document's boxes and cables, read as written.
///
/// # Errors
///
/// [`PatchError::Patch`] for a duplicate box or cable or too many of them.
fn built<V, I: End>(
    nodes: Vec<NodeDocument<V>>,
    connections: Vec<ConnectionDocument<I>>,
) -> Result<Patch, PatchError> {
    let nodes = nodes
        .into_iter()
        .map(|node| Node {
            id: NodeId(node.id),
            kind: node.kind,
            params: node.params.0,
        })
        .collect();
    let connections = connections
        .into_iter()
        .map(|connection| Connection {
            from: NodeId(connection.from.0),
            outlet: usize::from(connection.from.1),
            to: NodeId(connection.to.0),
            inlet: connection.to.1.inlet(),
        })
        .collect();
    Patch::new(nodes, connections).map_err(PatchError::Patch)
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
