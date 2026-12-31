//! Turns a description into the bytes that a PLC sends.

use super::super::{AdsTypeFlags, AdsTypeId, Guid};
use super::model::{Attribute, FieldModel, MethodModel, TypeModel};
use super::{AdsTypeTarget, Result};
use crate::ads::error::AdsDescribeError;

/// What an entry has to know about another type.
pub(crate) struct Part {
    pub size: u32,
    pub align: u32,
    pub type_id: AdsTypeId,
    pub guid: Guid,
}

/// The numbers at the start of a type or field.
struct Header<'a> {
    name: &'a str,
    type_name: &'a str,
    comment: &'a str,
    hash: u32,
    size: u32,
    offset: u32,
    type_id: AdsTypeId,
    flags: AdsTypeFlags,
    dimensions: usize,
    fields: usize,
}

/// The first methods of a function block belong to TwinCAT.
const FIRST_METHOD: u32 = 6;

/// Writes the entry of a type. `part` looks up a type by its name.
pub(crate) fn type_entry(
    target: AdsTypeTarget,
    model: &TypeModel,
    guid: &Guid,
    mut part: impl FnMut(&str) -> Result<Part>,
) -> Result<Vec<u8>> {
    let is_extended = target.is_4026()
        && model
            .values
            .iter()
            .any(|value| !value.comment.is_empty() || !value.attributes.is_empty());

    let mut flags =
        AdsTypeFlags::DATA_TYPE | AdsTypeFlags::TYPE_GUID | model.flags | model.contains;
    flags.set(AdsTypeFlags::ATTRIBUTES, !model.attributes.is_empty());
    flags.set(AdsTypeFlags::ENUM_INFOS, !model.values.is_empty());
    flags.set(AdsTypeFlags::EXTENDED_ENUM_INFOS, is_extended);
    flags.set(AdsTypeFlags::METHOD_INFOS, !model.methods.is_empty());

    let mut entry = header(
        target,
        Header {
            name: &model.name,
            type_name: &model.type_name,
            comment: &model.comment,
            hash: 0,
            size: model.size,
            offset: 0,
            type_id: model.type_id,
            flags,
            dimensions: model.dimensions.len(),
            fields: model.fields.len(),
        },
    )?;
    for (low, length) in &model.dimensions {
        entry.extend(low.to_le_bytes());
        entry.extend(length.to_le_bytes());
    }
    for (index, field) in model.fields.iter().enumerate() {
        // TwinCAT numbers the fields only if there are 4 or more
        let is_numbered = model.fields.len() >= 4 && !field.flags.is_prop_item();
        let index = if is_numbered { index as u32 } else { 0 };
        let guid = part(&field.type_name)?.guid;
        entry.extend(field_entry(target, field, index, &guid)?);
    }
    entry.extend(guid.as_bytes());
    if !model.methods.is_empty() {
        entry.extend(count(model.methods.len())?);
        for (index, method) in (FIRST_METHOD..).zip(&model.methods) {
            entry.extend(method_entry(target, method, index, &mut part)?);
        }
    }
    if !model.attributes.is_empty() {
        entry.extend(count(model.attributes.len())?);
        entry.extend(attributes(target, &model.attributes)?);
    }
    if !model.values.is_empty() {
        entry.extend(count(model.values.len())?);
        for value in &model.values {
            let name = target.encode(&value.name)?;
            entry.push(short_count(name.len())?);
            entry.extend(name);
            entry.push(0);
            entry.extend(&value.value.to_le_bytes()[..model.size as usize]);
        }
    }
    if is_extended {
        for value in &model.values {
            let comment = target.encode(&value.comment)?;
            let attributes = attributes(target, &value.attributes)?;
            entry.extend(count(comment.len() + attributes.len() + 5)?);
            entry.push(short_count(comment.len())?);
            entry.push(short_count(value.attributes.len())?);
            entry.extend(comment);
            entry.push(0);
            entry.extend(attributes);
        }
    }
    entry.resize(entry.len().next_multiple_of(8), 0);
    with_length(entry)
}

fn field_entry(
    target: AdsTypeTarget,
    field: &FieldModel,
    index: u32,
    guid: &Guid,
) -> Result<Vec<u8>> {
    let mut flags = AdsTypeFlags::DATA_ITEM | AdsTypeFlags::TYPE_GUID | field.flags;
    flags.set(AdsTypeFlags::ATTRIBUTES, !field.attributes.is_empty());

    let mut entry = header(
        target,
        Header {
            name: &field.name,
            type_name: &field.type_name,
            comment: &field.comment,
            hash: index,
            size: field.size,
            offset: field.offset,
            type_id: field.type_id,
            flags,
            dimensions: 0,
            fields: 0,
        },
    )?;
    entry.extend(guid.as_bytes());
    if !field.attributes.is_empty() {
        entry.extend(count(field.attributes.len())?);
        entry.extend(attributes(target, &field.attributes)?);
    }
    with_length(entry)
}

fn header(target: AdsTypeTarget, header: Header<'_>) -> Result<Vec<u8>> {
    let texts = [
        target.encode(header.name)?,
        target.encode(header.type_name)?,
        target.encode(header.comment)?,
    ];
    let mut entry = vec![0; 4]; // The length is added at the end
    for number in [
        1, // Version
        header.hash,
        0,
        header.size,
        header.offset,
        header.type_id.into(),
        header.flags.bits(),
    ] {
        entry.extend(number.to_le_bytes());
    }
    for text in &texts {
        entry.extend(count(text.len())?);
    }
    entry.extend(count(header.dimensions)?);
    entry.extend(count(header.fields)?);
    for text in texts {
        entry.extend(text);
        entry.push(0);
    }
    Ok(entry)
}

fn method_entry(
    target: AdsTypeTarget,
    method: &MethodModel,
    index: u32,
    part: &mut impl FnMut(&str) -> Result<Part>,
) -> Result<Vec<u8>> {
    let returned = match &method.return_type {
        Some(name) => part(name)?,
        None => Part {
            size: 0,
            align: 0,
            type_id: AdsTypeId::Void,
            guid: Guid::default(),
        },
    };
    let texts = [
        target.encode(&method.name)?,
        target.encode(method.return_type.as_deref().unwrap_or_default())?,
        Vec::new(), // Comment
    ];

    let mut entry = vec![0; 4];
    for number in [1, index, returned.size, returned.align, 0] {
        entry.extend(number.to_le_bytes());
    }
    entry.extend(returned.guid.as_bytes());
    entry.extend(returned.type_id.to_bytes());
    entry.extend(1u32.to_le_bytes()); // Flags
    for text in &texts {
        entry.extend(count(text.len())?);
    }
    entry.extend(count(method.params.len())?);
    for text in texts {
        entry.extend(text);
        entry.push(0);
    }

    for param in &method.params {
        let is_output = if param.is_output { 2 } else { 1 };
        let texts = [
            target.encode(&param.name)?,
            target.encode(&param.type_name)?,
            Vec::new(), // Comment
        ];
        let param = part(&param.type_name)?;
        let mut item = vec![0; 4];
        for number in [param.size, param.align, param.type_id.into(), is_output, 0] {
            item.extend(number.to_le_bytes());
        }
        item.extend(param.guid.as_bytes());
        item.extend([0; 2]);
        for text in &texts {
            item.extend(count(text.len())?);
        }
        for text in texts {
            item.extend(text);
            item.push(0);
        }
        entry.extend(with_length(item)?);
    }
    with_length(entry)
}

/// Without the number of attributes at the start.
fn attributes(target: AdsTypeTarget, attributes: &[Attribute]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for (name, value) in attributes {
        let (name, value) = (target.encode(name)?, target.encode(value)?);
        bytes.push(short_count(name.len())?);
        bytes.push(short_count(value.len())?);
        bytes.extend(name);
        bytes.push(0);
        bytes.extend(value);
        bytes.push(0);
    }
    Ok(bytes)
}

/// Puts the length of an entry into its first 4 bytes.
pub(crate) fn with_length(mut entry: Vec<u8>) -> Result<Vec<u8>> {
    let length = u32::try_from(entry.len()).map_err(|_| too_long(u32::MAX as usize, &entry))?;
    entry[..4].copy_from_slice(&length.to_le_bytes());
    Ok(entry)
}

pub(crate) fn count(number: usize) -> Result<[u8; 2]> {
    let max = u16::MAX.into();
    let count =
        u16::try_from(number).map_err(|_| AdsDescribeError::TooLong { max, got: number })?;
    Ok(count.to_le_bytes())
}

fn short_count(number: usize) -> Result<u8> {
    let max = u8::MAX.into();
    u8::try_from(number).map_err(|_| AdsDescribeError::TooLong { max, got: number })
}

fn too_long(max: usize, entry: &[u8]) -> AdsDescribeError {
    AdsDescribeError::TooLong {
        max,
        got: entry.len(),
    }
}
