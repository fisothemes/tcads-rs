use crate::TypeProvider;
use std::collections::HashSet;
use tcads_core::{
    AdsArrayInfo, AdsFieldInfo, AdsStringEncoding, AdsTypeCategory, AdsTypeId, AdsTypeInfo,
};

// The maximum allowed depth when recursively unwrapping `ALIAS` types.
/// Prevents cyclic alias declarations in the PLC from causing an infinite loop.
pub const MAX_ALIAS_DEPTH: usize = 32;

/// Recursively resolves an IEC 61131-3 `ALIAS` type down to its underlying base memory type.
///
/// If the provided `type_info` is not an alias, it is immediately returned.
/// If it is an alias, this function requests the target types sequentially from the
/// [`TypeProvider`] until a non-alias type (like a Struct, Enum, or Primitive) is reached.
///
/// # Errors
///
/// - Returns [`crate::Error::TypeNotFound`] if the `TypeProvider` is missing a type in the chain.
///
/// - Returns [`crate::Error::Custom`] if the resolution chain exceeds `MAX_ALIAS_DEPTH`,
///   which typically indicates a cyclic type definition in the PLC.
pub fn resolve_alias<'a>(
    type_info: &'a AdsTypeInfo,
    provider: &'a impl TypeProvider,
    platform_ptr_size: u8,
) -> Result<&'a AdsTypeInfo, crate::Error> {
    let mut type_info = type_info;
    for _ in 0..MAX_ALIAS_DEPTH {
        if AdsTypeCategory::determine(type_info, platform_ptr_size) != AdsTypeCategory::Alias {
            return Ok(type_info);
        }
        type_info = provider
            .get_type_info(type_info.type_name())
            .ok_or_else(|| crate::Error::TypeNotFound(type_info.type_name().to_string()))?;
    }
    Err(crate::Error::Custom(format!(
        "alias chain exceeds {MAX_ALIAS_DEPTH} levels resolving '{}': type table likely contains a cycle",
        type_info.name(),
    )))
}

/// The maximum allowed depth when recursively unwrapping `ALIAS` or
/// `REFERENCE TO` types via [`resolve_indirection`].
pub const MAX_INDIRECTION_DEPTH: usize = 32;

/// Recursively resolves an IEC 61131-3 `ALIAS` or `REFERENCE TO` type down
/// to its underlying base memory type.
///
/// If the provided `type_info` is not an alias/reference, it is immediately returned.
/// If it is an alias/reference, this function requests the target types sequentially from the
/// [`TypeProvider`] until a non-alias type (like a Struct, Enum, or Primitive) is reached.
///
/// # Errors
///
/// - Returns [`crate::Error::TypeNotFound`] if the `TypeProvider` is missing a type in the chain.
///
/// - Returns [`crate::Error::Custom`] if the resolution chain exceeds `MAX_INDIRECTION_DEPTH`,
///   which typically indicates a cyclic type definition in the PLC.
pub fn resolve_indirection<'a>(
    type_info: &'a AdsTypeInfo,
    provider: &'a impl TypeProvider,
    platform_ptr_size: u8,
) -> Result<&'a AdsTypeInfo, crate::Error> {
    let mut type_info = type_info;
    for _ in 0..MAX_INDIRECTION_DEPTH {
        if !matches!(
            AdsTypeCategory::determine(type_info, platform_ptr_size),
            AdsTypeCategory::Alias | AdsTypeCategory::Reference
        ) {
            return Ok(type_info);
        }
        type_info = provider
            .get_type_info(type_info.type_name())
            .ok_or_else(|| crate::Error::TypeNotFound(type_info.type_name().to_string()))?;
    }
    Err(crate::Error::Custom(format!(
        "alias/reference chain exceeds {MAX_INDIRECTION_DEPTH} levels resolving '{}': type table likely contains a cycle",
        type_info.name(),
    )))
}

/// The maximum number of distinct type names to visit before assuming a
/// corrupted type table. Distinct from cycle detection (which is exact, via a
/// visited set): this only guards against pathologically wide type graphs.
pub const MAX_TYPES_VISITED: usize = 4096;

/// Returns `true` if writing a value of this type requires a read-modify-write cycle.
///
/// Function block (and program) instances carry hidden runtime state at the start of
/// their memory layout (the vtable pointer). The [serializer](crate::ser) only writes
/// declared field bytes, so serializing into a zeroed buffer and sending it to the PLC
/// would clobber that state with zeros. For such types the caller must first read the
/// current bytes from the PLC, serialize the value *into* that buffer, and write the
/// result back.
///
/// The check is a graph search: a struct containing an FB, an array of FBs, or any
/// deeper composition thereof all require read-modify-write. Plain structs, unions,
/// arrays, strings, enums, and primitives do not. Implemented iteratively with an
/// explicit worklist and a visited-set, rather than recursion: a genuine cycle in the
/// type graph terminates cleanly (a type is only ever expanded once), a deep-but-acyclic
/// type (e.g. a long chain of nested arrays) isn't mistaken for one, and there's no
/// call-stack growth to bound.
///
/// Pointer, reference, and interface *fields* do not trigger RMW on their own: they map
/// to pointer-sized integers during (de)serialization, so the value supplied by the
/// caller covers those bytes. Preserving or corrupting them is the caller's
/// responsibility.
///
/// # Errors
///
/// - Returns [`crate::Error::TypeNotFound`] if the [`TypeProvider`] is missing a nested type.
/// - Returns [`crate::Error::Custom`] if more than [`MAX_TYPES_VISITED`] distinct types are
///   reachable from `type_info`, which typically indicates a corrupted type table
///   (genuine cycles do not hit this: they terminate via the visited set instead).
pub fn requires_read_modify_write(
    type_info: &AdsTypeInfo,
    provider: &impl TypeProvider,
) -> Result<bool, crate::Error> {
    let ptr_size = provider.get_platform_ptr_size();
    let mut worklist = vec![type_info.name()];
    let mut visited = HashSet::new();

    while let Some(name) = worklist.pop() {
        if !visited.insert(name) {
            continue;
        }
        if visited.len() > MAX_TYPES_VISITED {
            return Err(crate::Error::Custom(format!(
                "type graph of '{}' reaches over {MAX_TYPES_VISITED} distinct types: \
                 type table likely corrupted",
                type_info.name(),
            )));
        }

        let current = provider
            .get_type_info(name)
            .ok_or_else(|| crate::Error::TypeNotFound(name.into()))?;
        let current = resolve_alias(current, provider, ptr_size)?;

        match AdsTypeCategory::determine(current, ptr_size) {
            AdsTypeCategory::FunctionBlock | AdsTypeCategory::Program => return Ok(true),
            AdsTypeCategory::Array => {
                worklist.push(current.type_name());
            }
            AdsTypeCategory::Struct | AdsTypeCategory::Union => {
                for field in current.field_infos().iter().filter(|f| f.is_stored()) {
                    worklist.push(field.type_name());
                }
            }
            _ => {}
        }
    }

    Ok(false)
}

/// Collects every type name reachable from `type_info` that the `provider`
/// doesn't currently have, without erroring on the first one found.
///
/// [`requires_read_modify_write`] bails out with [`crate::Error::TypeNotFound`]
/// on the *first* missing type it hits mid-walk, which is the right behavior
/// for answering a yes/no question, but wrong for resolving a symbol's full
/// type closure: it means discovering missing types one at a time, each
/// requiring its own network fetch before the walk can even continue past it.
/// This does the equivalent walk but treats a missing type as a dead end to
/// record, not an error, so it can surface the *entire* current frontier of
/// missing types in one pass. The caller can then fetch all of them in a
/// single batched request (e.g. `get_multi_type_infos`), insert them, and
/// call this again: each round trip resolves one level of the type graph
/// (however wide) rather than one type (however many levels deep).
///
/// An empty result means the closure is already fully cached; the caller can
/// proceed straight to [`requires_read_modify_write`] (or any other traversal
/// that needs a complete `TypeProvider`).
pub fn missing_types(type_info: &AdsTypeInfo, provider: &impl TypeProvider) -> Vec<String> {
    let ptr_size = provider.get_platform_ptr_size();
    let mut worklist = vec![type_info.name()];
    let mut visited = HashSet::new();
    let mut missing = Vec::new();

    while let Some(name) = worklist.pop() {
        if !visited.insert(name) {
            continue;
        }

        if visited.len() > MAX_TYPES_VISITED {
            break;
        }

        let Some(current) = provider.get_type_info(name) else {
            missing.push(name.into());
            continue;
        };

        let current = match resolve_alias(current, provider, ptr_size) {
            Ok(resolved) => resolved,
            Err(crate::Error::TypeNotFound(missing_name)) => {
                missing.push(missing_name);
                continue;
            }
            Err(_) => continue,
        };

        match AdsTypeCategory::determine(current, ptr_size) {
            AdsTypeCategory::Array => worklist.push(current.type_name()),
            AdsTypeCategory::Struct | AdsTypeCategory::Union | AdsTypeCategory::FunctionBlock => {
                for field in current.field_infos().iter().filter(|f| f.is_stored()) {
                    worklist.push(field.type_name());
                }
            }
            _ => {}
        }
    }

    missing
}

/// Returns the type a value is stored as, for a type that holds a number.
///
/// Usually this is the type's own [`AdsTypeId`]. Some types have no number type there. For pointers,
/// references and interfaces it follows from the pointer size of the platform. For `LTIME`, which
/// always has 8 bytes, and the pointer-sized integers (`UXINT`, `XWORD` and `XINT`), it follows from
/// the size of the type. `type_info` must not be an alias.
pub fn resolve_number_type(
    type_info: &AdsTypeInfo,
    platform_ptr_size: u8,
) -> Result<AdsTypeId, crate::Error> {
    let size = match AdsTypeCategory::determine(type_info, platform_ptr_size) {
        AdsTypeCategory::Pointer | AdsTypeCategory::Reference | AdsTypeCategory::Interface => {
            u32::from(platform_ptr_size)
        }
        AdsTypeCategory::Primitive if type_info.type_id() == AdsTypeId::BigType => type_info.size(),
        _ => return Ok(type_info.type_id()),
    };

    let is_signed = matches!(type_info.name(), "XINT" | "__XINT");
    match (size, is_signed) {
        (2, false) => Ok(AdsTypeId::UInt16),
        (4, false) => Ok(AdsTypeId::UInt32),
        (8, false) => Ok(AdsTypeId::UInt64),
        (2, true) => Ok(AdsTypeId::Int16),
        (4, true) => Ok(AdsTypeId::Int32),
        (8, true) => Ok(AdsTypeId::Int64),
        (n, _) => Err(crate::Error::TypeMismatch {
            expected: format!(
                "a number of 2, 4 or 8 bytes, but {} has {n}",
                type_info.name()
            ),
        }),
    }
}

/// A struct/union field whose type has already been resolved (aliases unwound)
/// via the [`TypeProvider`], carrying its byte offset and size within the
/// struct.
///
/// A packed `BIT` member (a field with [`AdsTypeFlags::BIT_VALUES`](tcads_core::AdsTypeFlags::BIT_VALUES)
/// set) shares its byte with other members, and the PLC gives its offset and size in bits.
/// [`resolve_fields`] converts that to the byte holding the bit, with a size of 1, and
/// keeps the bit's position within that byte in [`bit`](Self::bit).
///
/// Resolving a field is a [`TypeProvider`] lookup by name plus alias unwinding.
/// A struct's field types are fixed for the type, identical across every
/// element of an array of that struct; only the underlying bytes differ per
/// element. Without hoisting resolution out of the per-element decode loop,
/// an array of N structs with F fields each repeats that lookup N*F times
/// for data that resolves to the same answer every time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedField<'a> {
    offset: u32,
    size: u32,
    bit: Option<u8>,
    type_info: &'a AdsTypeInfo,
    name: &'a str,
    encoding: Option<AdsStringEncoding>,
    dimensions: Option<&'a [AdsArrayInfo]>,
}

impl<'a> ResolvedField<'a> {
    /// Creates a new instance of [`ResolvedField`].
    pub fn new(offset: u32, size: u32, type_info: &'a AdsTypeInfo) -> Self {
        Self {
            offset,
            size,
            bit: None,
            type_info,
            name: "",
            encoding: None,
            dimensions: None,
        }
    }

    /// Adds a field name to the resolver.
    pub fn with_name(self, name: &'a str) -> Self {
        Self { name, ..self }
    }

    /// Marks a packed `BIT` member. `bit` is its position in the byte at `offset`.
    pub fn with_bit(self, bit: Option<u8>) -> Self {
        Self { bit, ..self }
    }

    /// Sets the encoding of every `STRING` in this field that has no mark of its own. With `None`,
    /// it is the same as for the struct that the field is in.
    pub fn with_encoding(self, encoding: Option<AdsStringEncoding>) -> Self {
        Self { encoding, ..self }
    }

    /// Turns the field into an array of its type. The size of the field has to be the size of the
    /// whole array.
    ///
    /// This is for method parameters that are pointers. Their number of elements is only known when
    /// the method is called, so the PLC has no array type for them.
    pub fn with_dimensions(self, dimensions: &'a [AdsArrayInfo]) -> Self {
        Self {
            dimensions: Some(dimensions),
            ..self
        }
    }

    /// Returns the byte offset of this field within the struct.
    pub fn offset(&self) -> u32 {
        self.offset
    }

    /// Returns the size of this field in bytes.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Returns the bit position (0 to 7) within the byte at [`offset`](Self::offset), if this
    /// field is a packed `BIT` member. `None` for every other field.
    pub fn bit(&self) -> Option<u8> {
        self.bit
    }

    /// Returns the resolved type info for this field.
    pub fn type_info(&self) -> &'a AdsTypeInfo {
        self.type_info
    }

    /// Returns the encoding of the field, see [`with_encoding`](Self::with_encoding).
    pub fn encoding(&self) -> Option<AdsStringEncoding> {
        self.encoding
    }

    /// Returns the dimensions, see [`with_dimensions`](Self::with_dimensions).
    pub fn dimensions(&self) -> Option<&'a [AdsArrayInfo]> {
        self.dimensions
    }

    /// Returns the field name.
    pub fn name(&self) -> &'a str {
        self.name
    }
}

/// Returns the encoding a variable is marked with, if the mark has an effect on its type.
///
/// It has one on a `STRING` and on an array of them. The PLC ignores it on a struct, whose fields
/// have marks of their own.
pub fn marked_encoding(
    mark: Option<AdsStringEncoding>,
    type_info: &AdsTypeInfo,
    provider: &impl TypeProvider,
) -> Option<AdsStringEncoding> {
    mark?;
    let ptr_size = provider.get_platform_ptr_size();
    let mut type_info = resolve_alias(type_info, provider, ptr_size).ok()?;
    for _ in 0..MAX_ALIAS_DEPTH {
        match AdsTypeCategory::determine(type_info, ptr_size) {
            AdsTypeCategory::String => return mark,
            AdsTypeCategory::Array => {
                let element = provider.get_type_info(type_info.type_name())?;
                type_info = resolve_alias(element, provider, ptr_size).ok()?;
            }
            _ => return None,
        }
    }
    None
}

/// Resolves every field of a struct/union once, for reuse across repeated
/// decodes of the same type.
///
/// Static members and properties are left out, because an instance does not store them. See
/// [`AdsFieldInfo::is_stored`].
pub fn resolve_fields<'a>(
    fields: &'a [AdsFieldInfo],
    provider: &'a impl TypeProvider,
) -> Result<Vec<ResolvedField<'a>>, crate::Error> {
    let ptr_size = provider.get_platform_ptr_size();
    fields
        .iter()
        .filter(|field| field.is_stored())
        .map(|field| {
            let type_name = field.type_name();
            let raw = provider
                .get_type_info(type_name)
                .ok_or_else(|| crate::Error::TypeNotFound(type_name.to_string()))?;
            let type_info = resolve_alias(raw, provider, ptr_size)?;

            if field.flags().is_bit_values() {
                return resolve_bit_field(field, type_info);
            }

            Ok(ResolvedField {
                offset: field.offset(),
                size: field.size(),
                bit: None,
                type_info,
                name: field.name(),
                encoding: marked_encoding(field.string_encoding(), type_info, provider),
                dimensions: None,
            })
        })
        .collect()
}

/// Converts a packed `BIT` member's bit offset to the byte that holds it plus the bit
/// position within that byte.
///
/// TwinCAT packs consecutive `BIT` members into shared bytes, filling each byte from the
/// lowest bit up. Only single-bit `BIT` fields are known to carry the flag, so anything
/// else is refused rather than read at a guessed position.
fn resolve_bit_field<'a>(
    field: &'a AdsFieldInfo,
    type_info: &'a AdsTypeInfo,
) -> Result<ResolvedField<'a>, crate::Error> {
    if field.size() != 1 || type_info.type_id() != AdsTypeId::Bit {
        return Err(crate::Error::TypeMismatch {
            expected: format!(
                "a 1-bit BIT for packed field '{}', got {} bit(s) of {:?}",
                field.name(),
                field.size(),
                type_info.type_id()
            ),
        });
    }

    Ok(ResolvedField {
        offset: field.offset() / 8,
        size: 1,
        bit: Some((field.offset() % 8) as u8),
        type_info,
        name: field.name(),
        encoding: None,
        dimensions: None,
    })
}
