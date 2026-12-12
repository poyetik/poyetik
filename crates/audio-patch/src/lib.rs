//! Reads patches in the JSON patch format (see `spec/patch-format.md`).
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

use audio_core::host::needs_escape;
use audio_core::{Connection, CoreError, Node, NodeId, Patch};
use serde::de::{self, Deserialize, Deserializer, MapAccess, Visitor};
use serde_derive::Deserialize;

/// The only format version this crate reads.
pub const FORMAT: u32 = 1;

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
            Self::Patch(error) => write!(f, "invalid patch: {error}"),
        }
    }
}

impl core::error::Error for PatchError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Patch(error) => Some(error),
            Self::TooLarge(_) | Self::Invalid(_) | Self::UnsupportedFormat(_) => None,
        }
    }
}

/// Parameter values by name, refusing a name given twice (a JSON object may repeat a
/// key; which value wins would be a parser detail, so the document is refused): each read
/// as the binary32 version 1 states, then held as the binary64 a patch holds, which
/// widens it exactly.
#[derive(Debug, Default)]
struct Params(BTreeMap<String, f64>);

impl<'de> Deserialize<'de> for Params {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ParamsVisitor)
    }
}

/// Reads [`Params`], one entry at a time.
struct ParamsVisitor;

impl<'de> Visitor<'de> for ParamsVisitor {
    type Value = Params;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "an object of parameter values")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Params, A::Error> {
        let mut params = BTreeMap::new();
        while let Some((name, value)) = map.next_entry::<String, f32>()? {
            if params.contains_key(&name) {
                return Err(de::Error::custom(alloc::format!(
                    "parameter `{name}` is given twice"
                )));
            }
            let _: Option<f64> = params.insert(name, f64::from(value));
        }
        Ok(Params(params))
    }
}

/// A patch document, as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    /// Format version.
    format: u32,
    /// Boxes.
    nodes: Vec<NodeDocument>,
    /// Cables.
    connections: Vec<ConnectionDocument>,
}

/// A patch document of any version, its format version alone read: what tells a document
/// of another version from one this version cannot read.
#[derive(Debug, Deserialize)]
struct Version {
    /// Format version.
    format: u32,
}

/// A box, as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeDocument {
    /// Identifier.
    id: u32,
    /// Box type.
    #[serde(rename = "box")]
    kind: String,
    /// Parameter values by name.
    #[serde(default)]
    params: Params,
}

/// A port's index in a cable.
type PortIndex = u16;

/// A cable, as written: `[node id, port index]` at each end.
///
/// Port indices are [`PortIndex`] (0 to 65535, as the format states), not `usize`: a pointer-wide
/// type would accept on a 64-bit target what a 32-bit one (WebAssembly) refuses, so the
/// same document would fail differently on each.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionDocument {
    /// Source box and outlet.
    from: (u32, PortIndex),
    /// Destination box and inlet.
    to: (u32, PortIndex),
}

/// Reads a patch document.
///
/// # Errors
///
/// Returns [`PatchError::TooLarge`] beyond [`MAX_PATCH_BYTES`], [`PatchError::Invalid`]
/// when the text is not JSON or has unknown, missing, mistyped or repeated fields,
/// [`PatchError::UnsupportedFormat`] for another format version, and
/// [`PatchError::Patch`] for a duplicate box or cable or too many of them.
pub fn parse_patch(json: &str) -> Result<Patch, PatchError> {
    if json.len() > MAX_PATCH_BYTES {
        return Err(PatchError::TooLarge(json.len()));
    }
    let document: Document = serde_json::from_str(json).map_err(|error| {
        // A document this version does not read is refused for its version, never for a
        // field it names otherwise: read again for its version alone, only when it failed,
        // so that a document read whole is read once.
        match serde_json::from_str::<Version>(json) {
            Ok(Version { format }) if format != FORMAT => PatchError::UnsupportedFormat(format),
            _ => PatchError::Invalid(error.to_string()),
        }
    })?;
    if document.format != FORMAT {
        return Err(PatchError::UnsupportedFormat(document.format));
    }
    let nodes = document
        .nodes
        .into_iter()
        .map(|node| Node {
            id: NodeId(node.id),
            kind: node.kind,
            params: node.params.0,
        })
        .collect();
    let connections = document
        .connections
        .into_iter()
        .map(|connection| Connection {
            from: NodeId(connection.from.0),
            outlet: usize::from(connection.from.1),
            to: NodeId(connection.to.0),
            inlet: usize::from(connection.to.1),
        })
        .collect();
    Patch::new(nodes, connections).map_err(PatchError::Patch)
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
