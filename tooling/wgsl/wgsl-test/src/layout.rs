//! The bindings of a compute kernel, read from the shader itself, and the check of the
//! buffers a test gives it against them, before anything reaches the GPU.
//!
//! Read from naga's module rather than declared by hand: what the shader says is what the
//! test must give, and a test that disagrees with its shader is refused with the binding
//! named, not run.

use core::fmt;

use naga::valid::ModuleInfo;
use naga::{AddressSpace, ArraySize, Module, ScalarKind, StorageAccess, TypeInner, VectorSize};

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;

/// How a kernel reaches a buffer it binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Access {
    /// A uniform buffer (`var<uniform>`): read only, a fixed size.
    Uniform,
    /// A storage buffer the kernel only reads (`var<storage, read>`).
    Read,
    /// A storage buffer the kernel may write (`var<storage, read_write>`): read back after
    /// the dispatch.
    ReadWrite,
}

/// The bytes a binding holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Size {
    /// Exactly this many bytes.
    Fixed(u64),
    /// A runtime-sized array, alone or as the last member of a structure: `base` bytes
    /// before it (0 for a bare array), then one or more elements of `stride` bytes, and at
    /// least `least` bytes in all.
    Runtime {
        /// The bytes before the array.
        base: u64,
        /// The bytes of one element, its padding included.
        stride: u64,
        /// The fewest bytes a buffer of it holds: its size with one element, which WebGPU
        /// requires of a binding (its minimum binding size). For a structure that is its span,
        /// padded to its alignment, so that it can exceed `base` and one element: a `vec4`
        /// header and an array of `f32` take 32 bytes, not 20.
        least: u64,
    },
}

impl Size {
    /// Why `bytes` bytes do not fit this size, if they do not.
    fn refuses(self, bytes: u64) -> Option<String> {
        match self {
            Self::Fixed(size) => {
                (bytes != size).then(|| format!("{bytes} bytes given, {size} expected"))
            }
            Self::Runtime {
                base,
                stride,
                least,
            } => {
                let elements = bytes.checked_sub(base).filter(|after| *after > 0);
                match elements {
                    Some(after) if after.checked_rem(stride) == Some(0) => (bytes < least)
                        .then(|| {
                            format!(
                                "{bytes} bytes given, at least {least} expected (its size with one element)"
                            )
                        }),
                    _ => Some(format!(
                        "{bytes} bytes given, {base} then a positive multiple of {stride} expected"
                    )),
                }
            }
        }
    }
}

/// The 32-bit scalar every value of a binding is made of, when it is made of one kind only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Scalar {
    /// `u32`.
    U32,
    /// `i32`.
    I32,
    /// `f32`.
    F32,
}

impl Scalar {
    /// The scalar of naga's `kind` of `width` bytes, if it is one of the three.
    const fn of(kind: ScalarKind, width: u8) -> Option<Self> {
        match (kind, width) {
            (ScalarKind::Uint, 4) => Some(Self::U32),
            (ScalarKind::Sint, 4) => Some(Self::I32),
            (ScalarKind::Float, 4) => Some(Self::F32),
            _ => None,
        }
    }
}

impl fmt::Display for Scalar {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::U32 => "u32",
            Self::I32 => "i32",
            Self::F32 => "f32",
        })
    }
}

/// One buffer a kernel binds, as its shader declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    /// Its bind group (`@group`).
    group: u32,
    /// Its binding in the group (`@binding`).
    number: u32,
    /// How the kernel reaches it.
    access: Access,
    /// The bytes it holds.
    size: Size,
    /// The one scalar its values are made of, if they are made of one of `u32`, `i32` and
    /// `f32` only, with no padding between them (a structure of mixed members has none, nor
    /// a layout with padding: either is given as bytes).
    scalar: Option<Scalar>,
    /// Whether its values are of one scalar but laid out with padding between them (an array
    /// of `vec3<f32>`, a structure with gaps), so that values given one after the other would
    /// land in the wrong places.
    padded: bool,
}

impl Binding {
    /// Its bind group (`@group`).
    #[must_use]
    pub const fn group(&self) -> u32 {
        self.group
    }

    /// Its binding in the group (`@binding`).
    #[must_use]
    pub const fn binding(&self) -> u32 {
        self.number
    }

    /// How the kernel reaches it.
    #[must_use]
    pub const fn access(&self) -> Access {
        self.access
    }

    /// The bytes it holds.
    #[must_use]
    pub const fn size(&self) -> Size {
        self.size
    }

    /// The one scalar its values are made of, packed with no padding between them, if any:
    /// only then are they given and read back as values rather than bytes.
    #[must_use]
    pub const fn scalar(&self) -> Option<Scalar> {
        self.scalar
    }

    /// Why a buffer of `bytes` bytes, of values of `scalar` (none for raw bytes), does not fit
    /// this binding, if it does not.
    pub(crate) fn refuses(&self, bytes: u64, scalar: Option<Scalar>) -> Option<String> {
        self.refuses_scalar(scalar)
            .or_else(|| self.size.refuses(bytes))
    }

    /// Why values of `scalar` (none for raw bytes) are not what this binding declares, if they
    /// are not.
    pub(crate) fn refuses_scalar(&self, scalar: Option<Scalar>) -> Option<String> {
        match (scalar, self.scalar) {
            (Some(given), Some(declared)) if given != declared => Some(format!(
                "{given} values given, the shader declares {declared}"
            )),
            (Some(given), None) if self.padded => Some(format!(
                "{given} values given, the shader lays its values out with padding between them: give bytes, padding included"
            )),
            (Some(given), None) => Some(format!(
                "{given} values given, the shader declares values of several kinds: give bytes"
            )),
            _ => None,
        }
    }
}

/// What the harness reads of a type: the scalar every one of its values is made of, if one
/// of the three, whether its values follow one another with no padding, and the bytes it
/// holds as a buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Facts {
    /// The one scalar of its values, if any.
    pub(crate) scalar: Option<Scalar>,
    /// Whether its values follow one another with no padding: each array's stride is its
    /// element's size, each structure's members are contiguous up to its span, and no matrix
    /// has columns of three rows (each padded to four).
    pub(crate) packed: bool,
    /// The bytes it holds as a buffer.
    pub(crate) size: Size,
}

impl Facts {
    /// What a type the harness knows nothing of, or one that is no buffer, gives: no scalar,
    /// not packed, so that its buffers are given and read as bytes, and no bytes. A type that
    /// is no buffer (a texture, a sampler, a pointer, a binding array) is never the type of a
    /// binding the harness reads: [`bindings`] refuses a texture's or a sampler's, and naga's
    /// validator, under its default capabilities, every other's.
    const BYTES: Self = Self {
        scalar: None,
        packed: false,
        size: Size::Fixed(0),
    };
}

/// The [`Facts`] of every type of `module`, by the index of its handle, each computed once
/// from its members' and its element's: naga's arena holds a type after every type it is
/// made of, so one pass in its order reads only what is already known, and the pass is the
/// one loop below, no function of this file calling itself. Walking each type's tree instead
/// would read a type shared by two members twice, `2^n` leaves for `n` structures each
/// holding two of the one before.
///
/// A member or an element not yet known reads as [`facts_of`] says.
pub(crate) fn type_facts(module: &Module) -> Vec<Facts> {
    let mut facts: Vec<Facts> = Vec::with_capacity(module.types.len());
    for (_, declared) in module.types.iter() {
        let of = |ty: naga::Handle<naga::Type>| facts_of(&facts, ty);
        let fixed = || {
            Size::Fixed(u64::from(
                declared.inner.try_size(module.to_ctx()).unwrap_or(0),
            ))
        };
        let found = match declared.inner {
            TypeInner::Scalar(scalar)
            | TypeInner::Atomic(scalar)
            | TypeInner::Vector { scalar, .. } => Facts {
                scalar: Scalar::of(scalar.kind, scalar.width),
                packed: true,
                size: fixed(),
            },
            TypeInner::Matrix { scalar, rows, .. } => Facts {
                scalar: Scalar::of(scalar.kind, scalar.width),
                packed: rows != VectorSize::Tri,
                size: fixed(),
            },
            TypeInner::Array { base, stride, size } => Facts {
                scalar: of(base).scalar,
                packed: of(base).packed && of(base).size == Size::Fixed(u64::from(stride)),
                size: match size {
                    ArraySize::Dynamic => Size::Runtime {
                        base: 0,
                        stride: u64::from(stride),
                        least: u64::from(stride),
                    },
                    ArraySize::Constant(_) | ArraySize::Pending(_) => fixed(),
                },
            },
            TypeInner::Struct { ref members, span } => {
                let mut kinds = members.iter().map(|member| of(member.ty).scalar);
                let scalar = kinds
                    .next()
                    .flatten()
                    .filter(|first| kinds.all(|kind| kind == Some(*first)));
                let mut end = 0_u64;
                let packed = members.iter().all(|member| {
                    let start = u64::from(member.offset);
                    let contiguous = start == end && of(member.ty).packed;
                    end = match of(member.ty).size {
                        Size::Fixed(bytes) => start.saturating_add(bytes),
                        Size::Runtime { .. } => u64::from(span),
                    };
                    contiguous
                }) && end == u64::from(span);
                let size = members
                    .last()
                    .and_then(|last| match of(last.ty).size {
                        Size::Runtime { stride, .. } => Some(Size::Runtime {
                            base: u64::from(last.offset),
                            stride,
                            least: u64::from(span),
                        }),
                        Size::Fixed(_) => None,
                    })
                    .unwrap_or_else(|| Size::Fixed(u64::from(span)));
                Facts {
                    scalar,
                    packed,
                    size,
                }
            }
            TypeInner::CooperativeMatrix { .. }
            | TypeInner::Pointer { .. }
            | TypeInner::ValuePointer { .. }
            | TypeInner::Image { .. }
            | TypeInner::Sampler { .. }
            | TypeInner::AccelerationStructure { .. }
            | TypeInner::RayQuery { .. }
            | TypeInner::BindingArray { .. } => Facts::BYTES,
        };
        facts.push(found);
    }
    facts
}

/// The [`Facts`] of the type `ty` among `facts`, or [`Facts::BYTES`] when they hold none of it:
/// the buffer is then given and read as bytes, never as values it may not hold.
///
/// The absence is legitimate here, not on the path that ships: a module naga has validated
/// holds a type after every type it is made of, but one it has not may hold one before
/// (naga's public `UniqueArena::replace` inserts the new type last, then moves it into the
/// old one's place, read in naga 30.0.2; its SPIR-V reader calls it), and a handle of another
/// module may index past them.
fn facts_of(facts: &[Facts], ty: naga::Handle<naga::Type>) -> Facts {
    facts.get(ty.index()).copied().unwrap_or(Facts::BYTES)
}

/// The buffers the entry point `entry` of a validated `module` binds, in group then binding
/// order: every uniform and storage global it uses.
///
/// # Errors
///
/// Returns why the entry point cannot be run as a compute kernel: no compute entry point of
/// that name, or a binding other than a buffer (a texture, a sampler), which the harness does
/// not bind yet (roadmap #46 step 17).
pub(crate) fn bindings(
    module: &Module,
    info: &ModuleInfo,
    entry: &str,
) -> Result<Vec<Binding>, String> {
    let (index, _) = module
        .entry_points
        .iter()
        .enumerate()
        .find(|(_, point)| point.name == entry && point.stage == naga::ShaderStage::Compute)
        .ok_or_else(|| format!("no compute entry point named {entry}"))?;
    let used = info.get_entry_point(index);
    let facts = type_facts(module);
    let mut found = Vec::new();
    for (handle, global) in module.global_variables.iter() {
        let Some(resource) = global.binding.as_ref() else {
            continue;
        };
        if used[handle].is_empty() {
            continue;
        }
        let access = match global.space {
            AddressSpace::Uniform => Access::Uniform,
            AddressSpace::Storage { access } if access.contains(StorageAccess::STORE) => {
                Access::ReadWrite
            }
            AddressSpace::Storage { .. } => Access::Read,
            AddressSpace::Function
            | AddressSpace::Private
            | AddressSpace::WorkGroup
            | AddressSpace::Handle
            | AddressSpace::Immediate
            | AddressSpace::TaskPayload
            | AddressSpace::RayPayload
            | AddressSpace::IncomingRayPayload => {
                return Err(format!(
                    "group {} binding {} is not a buffer: the harness binds buffers only",
                    resource.group, resource.binding
                ));
            }
        };
        let Facts {
            scalar,
            packed: tight,
            size,
        } = facts_of(&facts, global.ty);
        found.push(Binding {
            group: resource.group,
            number: resource.binding,
            access,
            size,
            scalar: scalar.filter(|_| tight),
            padded: scalar.is_some() && !tight,
        });
    }
    found.sort_by_key(|binding| (binding.group, binding.number));
    Ok(found)
}
