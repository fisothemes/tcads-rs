//! Builds the descriptions of PLC types and symbols that the tests of this module need, byte by
//! byte, the way a PLC sends them.

use std::ops::Range;
use tcads_core::{
    AdsMethodFlags, AdsMethodParamFlags, AdsStringEncoding, AdsSymbolInfo, AdsTypeFlags, AdsTypeId,
    AdsTypeInfo,
};

/// The part that the description of a type and of a field have in common. `bytes` is where a field
/// is in its struct, and starts at 0 for a type.
fn entry(
    name: &str,
    type_name: &str,
    type_id: AdsTypeId,
    bytes: Range<u32>,
    flags: AdsTypeFlags,
    field_count: u16,
    rest: &[u8],
) -> Vec<u8> {
    let mut entry = vec![0; 4]; // The length, filled in below
    entry.extend(1u32.to_le_bytes()); // Version
    entry.extend([0; 8]); // Hash values
    entry.extend((bytes.end - bytes.start).to_le_bytes());
    entry.extend(bytes.start.to_le_bytes());
    entry.extend(type_id.to_bytes());
    entry.extend(flags.to_bytes());
    entry.extend((name.len() as u16).to_le_bytes());
    entry.extend((type_name.len() as u16).to_le_bytes());
    entry.extend([0; 4]); // Length of the comment, number of array dimensions
    entry.extend(field_count.to_le_bytes());
    push_texts(&mut entry, [name, type_name, ""]);
    entry.extend(rest);
    with_length(entry)
}

fn push_texts(bytes: &mut Vec<u8>, texts: [&str; 3]) {
    for text in texts {
        bytes.extend(text.as_bytes());
        bytes.push(0);
    }
}

fn with_length(mut bytes: Vec<u8>) -> Vec<u8> {
    let length = bytes.len() as u32;
    bytes[..4].copy_from_slice(&length.to_le_bytes());
    bytes
}

fn parse(bytes: Vec<u8>) -> AdsTypeInfo {
    AdsTypeInfo::try_from_slice(&bytes, AdsStringEncoding::Windows1252)
        .unwrap()
        .0
}

pub fn dint() -> AdsTypeInfo {
    number("DINT", AdsTypeId::Int32, 4)
}

pub fn number(name: &str, type_id: AdsTypeId, size: u32) -> AdsTypeInfo {
    parse(entry(
        name,
        "",
        type_id,
        0..size,
        AdsTypeFlags::DATA_TYPE,
        0,
        &[],
    ))
}

/// An alias, or a reference if its name starts with `REFERENCE TO`.
pub fn alias(name: &str, target: &str, size: u32) -> AdsTypeInfo {
    parse(entry(
        name,
        target,
        AdsTypeId::BigType,
        0..size,
        AdsTypeFlags::DATA_TYPE,
        0,
        &[],
    ))
}

/// A struct with fields of 4 bytes: their name, type and offset. It is a function block if the
/// first field does not start at 0.
pub fn structure(name: &str, size: u32, fields: &[(&str, &str, u32)]) -> AdsTypeInfo {
    with_methods(name, size, fields, &[])
}

/// A function block with methods, see [`method`].
pub fn with_methods(
    name: &str,
    size: u32,
    fields: &[(&str, &str, u32)],
    methods: &[Vec<u8>],
) -> AdsTypeInfo {
    let mut rest: Vec<u8> = fields
        .iter()
        .flat_map(|(field, type_name, offset)| {
            let id = AdsTypeId::Int32;
            entry(
                field,
                type_name,
                id,
                *offset..offset + 4,
                AdsTypeFlags::DATA_ITEM,
                0,
                &[],
            )
        })
        .collect();

    let mut flags = AdsTypeFlags::DATA_TYPE;
    if !methods.is_empty() {
        flags |= AdsTypeFlags::METHOD_INFOS;
        rest.extend((methods.len() as u16).to_le_bytes());
        rest.extend(methods.concat());
    }
    let count = fields.len() as u16;
    parse(entry(
        name,
        "",
        AdsTypeId::BigType,
        0..size,
        flags,
        count,
        &rest,
    ))
}

/// A method with a return type, or an empty one for none, and its parameters.
pub fn method(
    name: &str,
    return_type: &str,
    flags: AdsMethodFlags,
    parameters: &[(&str, &str, AdsMethodParamFlags)],
) -> Vec<u8> {
    let return_size: u32 = if return_type.is_empty() { 0 } else { 4 };
    let mut bytes = vec![0; 4];
    bytes.extend(1u32.to_le_bytes()); // Version
    bytes.extend([0; 4]); // Index in the vtable
    bytes.extend(return_size.to_le_bytes());
    bytes.extend([0; 24]); // Alignment, reserved, GUID
    bytes.extend(AdsTypeId::Int32.to_bytes());
    bytes.extend(flags.to_bytes());
    bytes.extend((name.len() as u16).to_le_bytes());
    bytes.extend((return_type.len() as u16).to_le_bytes());
    bytes.extend([0; 2]); // Length of the comment
    bytes.extend((parameters.len() as u16).to_le_bytes());
    push_texts(&mut bytes, [name, return_type, ""]);
    for (name, type_name, flags) in parameters {
        let mut parameter = vec![0; 4];
        parameter.extend(4u32.to_le_bytes()); // Size
        parameter.extend([0; 4]); // Alignment
        parameter.extend(AdsTypeId::Int32.to_bytes());
        parameter.extend(flags.to_bytes());
        parameter.extend([0; 22]); // Reserved, GUID, length parameter
        parameter.extend((name.len() as u16).to_le_bytes());
        parameter.extend((type_name.len() as u16).to_le_bytes());
        parameter.extend([0; 2]); // Length of the comment
        push_texts(&mut parameter, [name, type_name, ""]);
        bytes.extend(with_length(parameter));
    }
    with_length(bytes)
}

/// The description of a variable, as the PLC sends it.
pub fn symbol_bytes(name: &str, type_name: &str, size: u32) -> Vec<u8> {
    let mut bytes = vec![0; 4];
    bytes.extend(0x4040u32.to_le_bytes()); // Index group
    bytes.extend(0u32.to_le_bytes()); // Index offset
    bytes.extend(size.to_le_bytes());
    bytes.extend(AdsTypeId::BigType.to_bytes());
    bytes.extend([0; 4]); // Flags, reserved
    bytes.extend((name.len() as u16).to_le_bytes());
    bytes.extend((type_name.len() as u16).to_le_bytes());
    bytes.extend([0; 2]); // Length of the comment
    push_texts(&mut bytes, [name, type_name, ""]);
    with_length(bytes)
}

pub fn symbol(name: &str, type_name: &str, size: u32) -> AdsSymbolInfo {
    AdsSymbolInfo::try_from_slice(
        &symbol_bytes(name, type_name, size),
        AdsStringEncoding::Windows1252,
    )
    .unwrap()
    .0
}
