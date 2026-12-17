# Patch format, version 1

A patch is a UTF-8 JSON document. Version 1 is deliberately minimal: boxes, their parameters, and the cables between them. Later versions add what the engine needs, with migrations from older versions; [`engine-design.md`](engine-design.md) records what they will hold (subpatches, message cables, buses, polyphony, box state) and why.

## Example

A 440 Hz sine wave on both output channels:

```json
{
  "format": 1,
  "nodes": [
    { "id": 1, "box": "osc~", "params": { "frequency": 440 } },
    { "id": 2, "box": "dac~" }
  ],
  "connections": [
    { "from": [1, 0], "to": [2, 0] },
    { "from": [1, 0], "to": [2, 1] }
  ]
}
```

## Fields

| Field | Type | Meaning |
|---|---|---|
| `format` | integer | Format version. Must be `1`. |
| `nodes` | array | The boxes of the patch, in any order. |
| `nodes[].id` | integer, 0 to 4294967295 | Identifier, unique in the patch. Also orders execution among boxes that are ready at the same time (smallest first). |
| `nodes[].box` | string | Box type, as named in the engine registry. |
| `nodes[].params` | object, optional | Parameter values (numbers) by name, each name at most once. Unset parameters use their default. |
| `connections` | array | Cables, in any order, each at most once. |
| `connections[].from` | `[box id, outlet index]`, index 0 to 65535 | Source outlet (indices start at 0). |
| `connections[].to` | `[box id, inlet index]`, index 0 to 65535 | Destination inlet (indices start at 0). |

## Rules

- **Unknown fields are rejected**, at every level: a typo never goes unnoticed.
- **Repetitions are rejected**: two boxes with the same id, the same cable twice, or the same parameter name twice in one box.
- **Size limits**: a document of at most 16 MiB (16,777,216 bytes), at most 65,536 boxes and 262,144 cables. Larger patches are rejected, never truncated.
- Box types, parameter names and ranges, and port indices are checked against the engine registry when the patch is loaded.
- A single cable passes its samples unchanged, bit for bit. Several cables into one inlet are summed in the reduction order ([`engine-design.md`](engine-design.md), decision 28) of a fixed order of their terms that does not depend on the order of the document: by source box id, then source outlet index (floating-point addition is not associative, so the order is part of the result). One outlet may feed several inlets.
- A cycle without delay is rejected. Cycles through an explicit delay box are planned ([`engine-design.md`](engine-design.md), decision 3).
- **Parameter values are IEEE 754 binary32** (single precision): a number in the document is rounded to the nearest binary32 value (ties to even), identically on every target. `440.1` is played as 440.100006103515625 Hz; tools that compute what a patch sounds like use that value too. One exception, the same on every target: an integer written without a fraction or an exponent, below -2^63 and above -2^64 (a negative integer of at most 20 digits that no 64-bit signed integer holds), is read as binary64 first, then rounded to binary32, so it can be rounded twice: `-9223372586610589697`, -(2^63 + 2^39 + 1), reads as -2^63, where the nearest binary32 value, which `-9223372586610589697.0` reads as, is -(2^63 + 2^40). A longer integer, -(2^64 + 2^40 + 1) for example, is rounded once. Write such a value with a fraction for one rounding. Version 2 reads parameters as binary64 (below, and [`engine-design.md`](engine-design.md), decision 10); version 1 documents keep their binary32 values.
- **A subnormal parameter is zero** (`engine-design.md`, decisions 5 and 11): a binary32 value that is nonzero and below the smallest normal, 2^-126, in magnitude, becomes a zero of its sign before its range is checked, and the box is given that zero; `1e-40` plays as 0 Hz, `-1e-40` is accepted where a range starts at 0. The test is made on the binary32 value, exact in binary64: a number below 2^-126 that rounds to 2^-126 is that normal value. A box type's range has no bound below 2^-126 in magnitude but zero (no value could reach it: `audio_core::ParamSpec::new` refuses it), so the check compares normal numbers and zeros only, which no floating-point mode of a host changes. Version 2's binary64 parameters will be compared with 2^-126 in binary64, before any rounding to binary32: a number in [2^-126 - 2^-150, 2^-126) is 2^-126 in version 1 and a zero in version 2, and the migration from version 1 keeps the value version 1 read (#3 step 7).

## Version 2, a draft

Version 2 is being written slice by slice (#3 steps 5 to 9 and 12), each slice with its migration from version 1 and its shared vectors, and stays a **draft** until a later decision freezes it. A draft document says which draft it is:

```json
{ "format": 2, "draft": 2, "nodes": [ … ], "connections": [ … ] }
```

- **`draft`** (integer, required in version 2 until the freeze): the draft the document is written in. A reader reads one draft, the latest (`audio_patch::DRAFT`); a document of another draft is refused for its number (`PatchError::OtherDraft`), whatever else it holds. A reader refuses every version-2 document (`PatchError::Draft`) unless it is opened for drafts (`audio_patch::Read::Drafts`), which only tests do: no command a user runs (the engine, the WebAssembly module and `audio-cli` read through `audio_patch::parse_patch`, which is not opened for drafts), and nothing that saves a patch, reads or writes a draft, so that no user file depends on a format that can still change. The key is removed when version 2 freezes, and a frozen version-2 reader refuses it.
- **Parameter values are IEEE 754 binary64** (draft 1): a number in the document is rounded once to the nearest binary64 value (ties to even), identically on every target, and a value below 2^-126 in magnitude is a zero of its sign, compared in binary64 before any rounding ([`engine-design.md`](engine-design.md), decisions 5, 10 and 11).
- **The order of `connections` is meaningful** (draft 1): the cables of one outlet that carry messages are delivered in their order in the list ([`engine-design.md`](engine-design.md), decision 4), resolved when the plan is built. Signal cables keep their rule: several into one inlet are summed in the fixed order above, whatever their order in the list. Until message ports exist (#12 step 15, which makes the patch keep the order, version 1's included), every cable is a signal cable, and the order changes nothing a plan renders.
- **A cable may end on a parameter, by its name** (draft 2): the end of a cable is an inlet's index, `[2, 0]`, or the name of a parameter of its box, `[2, "frequency"]`, a string; anything else (an index above 65535, a negative or fractional number, `null`, a list) is refused, naming what an end is. A name stays the same parameter across the versions of a box type that keep it, where an index would shift as parameters are added. The plan checks the name against the box type: a name it lacks is refused as an unknown parameter (`audio_core::CoreError::UnknownParam`). A parameter is an event inlet of its box, so only an event outlet feeds it. Two cables from one outlet to one parameter are one cable listed twice, refused.
- **A cable joins two ports of one kind** (draft 2): a port carries an audio signal or events, and a parameter is an event inlet. Whether a cable carries events follows from the ports it joins, with no field of its own. A cable from a signal outlet to an event inlet or a parameter, or from an event outlet to a signal inlet, is refused, naming both kinds (`audio_core::CoreError::KindMismatch`); a cable of events into a parameter changes it at each event's frame ([`engine-design.md`](engine-design.md), decision 4, "Events into a parameter"). A version-1 document has no event ports, so it reads unchanged.
- Every rule of version 1 holds otherwise: unknown fields, repetitions and the size limits are refused alike.

**Version 1 read as version 2** (#3 step 7): a version-1 document is read into the patch a version-2 document gives, each parameter the binary64 value of the binary32 version 1 reads, exact, so that it renders the bits it rendered (the conformance hashes, unchanged). Written as the draft with those values, in the shortest text that reads back exactly, it reads as the same patch (a law over random documents, `audio-testkit`'s `a_draft_reads_each_version_1_patch_it_migrates_as_version_1_does`). The writer of that migration comes with the freeze, since nothing writes a draft.

## The document's layers

Normative for format version 2 on (#3 steps 5 and 9); version 1 has the semantic layer alone. A document has three layers:

- **semantics**: what a plan reads (boxes, parameters, cables, subpatches, endpoints, versions, resources and externals by hash). The SHA-256 of its canonical serialization is the patch's **render identity**, specified with its vectors and read by two independent readers (#3 step 9).
- **views**: each with its kind (the patch view, which lays out its boxes and cables; the interface view, which holds the controls a performer sees), the layout of the boxes and cables of the semantics it shows, named by identifier, and its own controls. A position is an integer in a unit the view names: a cell divided by a power of two the format fixes, so that a fine unit keeps free placement possible; the integer is at most 2^24 in magnitude, the reader refusing beyond it, so that every coordinate, in cells, is exact in binary32. A view of hexagonal cells stores cell indices, never their centers. A camera is never stored, nor anything computed from text shaped in a locale or a font (a box's width as displayed): stored geometry is the same in every locale, and an automatic layout's result is stored as positions, never computed again by each reader.
- **metadata**: title, authors, license, references and notes, which no plan reads.

An edit of a view or of the metadata keeps the render identity, and every edit that changes the semantics changes it; one patch edited and laid out under two locales and two fonts gives the same document bits (both to be held by tests, #3 step 9). **Endpoints** are boxes of the semantics: a `param` box holds an ordinary parameter (kind, range, unit, taper, default and smoothing, [`engine-design.md`](engine-design.md), decision 25), and a `display` box writes a latest-value slot (decision 19), which a plan never waits on; a control of the interface view is bound to an endpoint by the endpoint's identifier within the document, while the public API reaches an endpoint by its name (#3 step 9).
