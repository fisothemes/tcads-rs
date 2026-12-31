//! What a formatter collects about a type, and how it becomes an [`AdsTypeInfo`].

use super::super::wire::{LONG, SHORT};
use super::super::{
    AdsArrayInfo, AdsAttribute, AdsEnumInfo, AdsFieldInfo, AdsMethodFlags, AdsMethodInfo,
    AdsMethodParamFlags, AdsMethodParamInfo, AdsMethodReturnTypeInfo, AdsTypeFlags, AdsTypeId,
    AdsTypeInfo, Guid,
};
use super::{AdsTypeTarget, Result};
use crate::ads::error::AdsDescribeError;

/// Name and value.
pub(crate) type Attribute = (String, String);

/// Where the GUID of a type comes from.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum GuidSource {
    /// It is known.
    Fixed(Guid),
    /// Nobody knows how TwinCAT makes it, so we make one from the content of the type.
    Content,
    /// It follows from the type that the pointer points to.
    Pointer(String),
    /// It follows from the type that the reference points to.
    Reference(String),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TypeModel {
    pub name: String,
    /// The type that this one is based on, such as the type of the elements.
    pub type_name: String,
    pub comment: String,
    pub guid: GuidSource,
    pub size: u32,
    pub align: u32,
    pub type_id: AdsTypeId,
    pub flags: AdsTypeFlags,
    /// First index and length of each dimension.
    pub dimensions: Vec<(i32, u32)>,
    pub fields: Vec<FieldModel>,
    pub methods: Vec<MethodModel>,
    pub attributes: Vec<Attribute>,
    pub values: Vec<ValueModel>,
    /// The number type that a field of this type gets.
    pub field_type_id: AdsTypeId,
    /// The flags that a field of this type gets.
    pub field_flags: AdsTypeFlags,
    /// What is somewhere inside, such as a pointer. A type that contains this one gets these flags.
    pub contains: AdsTypeFlags,
    /// A pointer or reference.
    pub is_indirect: bool,
}

impl TypeModel {
    pub fn new(name: &str, size: u32, align: u32, type_id: AdsTypeId) -> Self {
        Self {
            name: name.into(),
            type_name: String::new(),
            comment: String::new(),
            guid: GuidSource::Content,
            size,
            align: align.max(1),
            type_id,
            flags: AdsTypeFlags::empty(),
            dimensions: Vec::new(),
            fields: Vec::new(),
            methods: Vec::new(),
            attributes: Vec::new(),
            values: Vec::new(),
            field_type_id: type_id,
            field_flags: AdsTypeFlags::empty(),
            contains: AdsTypeFlags::empty(),
            is_indirect: false,
        }
    }

    pub fn is_bit(&self) -> bool {
        self.flags.is_bit_values()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FieldModel {
    pub name: String,
    pub type_name: String,
    pub comment: String,
    /// In bits for a `BIT`, otherwise in bytes.
    pub offset: u32,
    pub size: u32,
    pub type_id: AdsTypeId,
    pub flags: AdsTypeFlags,
    pub attributes: Vec<Attribute>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ValueModel {
    pub name: String,
    pub value: i128,
    pub comment: String,
    pub attributes: Vec<Attribute>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MethodModel {
    pub name: String,
    pub return_type: Option<String>,
    pub params: Vec<ParamModel>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParamModel {
    pub name: String,
    pub type_name: String,
    pub is_output: bool,
}

/// What the description of a type says about another type.
pub(crate) struct Part {
    pub size: u32,
    pub align: u32,
    pub type_id: AdsTypeId,
    pub guid: Guid,
}

/// The first methods of a function block belong to TwinCAT.
const FIRST_METHOD: u32 = 6;

impl TypeModel {
    /// Turns the description into the one that the PLC would send. `part` looks up a type by its name.
    pub fn info(
        &self,
        target: AdsTypeTarget,
        guid: Guid,
        mut part: impl FnMut(&str) -> Result<Part>,
    ) -> Result<AdsTypeInfo> {
        for length in [
            self.dimensions.len(),
            self.fields.len(),
            self.methods.len(),
            self.values.len(),
        ] {
            check_count(length, LONG)?;
        }
        let is_extended = target.is_4026()
            && self
                .values
                .iter()
                .any(|value| !value.comment.is_empty() || !value.attributes.is_empty());

        let mut flags =
            AdsTypeFlags::DATA_TYPE | AdsTypeFlags::TYPE_GUID | self.flags | self.contains;
        flags.set(AdsTypeFlags::ATTRIBUTES, !self.attributes.is_empty());
        flags.set(AdsTypeFlags::ENUM_INFOS, !self.values.is_empty());
        flags.set(AdsTypeFlags::EXTENDED_ENUM_INFOS, is_extended);
        flags.set(AdsTypeFlags::METHOD_INFOS, !self.methods.is_empty());

        let mut info = AdsTypeInfo {
            version: 1,
            hash_value: 0,
            type_hash_value: 0,
            size: self.size,
            type_id: self.type_id,
            flags,
            name: target.text(&self.name, LONG)?,
            type_name: target.text(&self.type_name, LONG)?,
            comment: target.text(&self.comment, LONG)?,
            array_infos: Vec::new(),
            field_infos: Vec::new(),
            guid: Some(guid),
            method_infos: Vec::new(),
            attributes: attributes(target, &self.attributes)?,
            enum_infos: Vec::new(),
            refactor_infos: Vec::new(),
            copy_mask: Vec::new(),
            extended_flags: None,
            derefs: Vec::new(),
            rest: Vec::new(),
        };
        for (lower_bound, element_count) in &self.dimensions {
            info.array_infos.push(AdsArrayInfo {
                lower_bound: *lower_bound,
                element_count: *element_count,
            });
        }
        for (index, field) in self.fields.iter().enumerate() {
            // TwinCAT numbers the fields only if there are 4 or more
            let is_numbered = self.fields.len() >= 4 && !field.flags.is_prop_item();
            let index = if is_numbered { index as u32 } else { 0 };
            let guid = part(&field.type_name)?.guid;
            info.field_infos.push(field.info(target, index, guid)?);
        }
        for (index, method) in (FIRST_METHOD..).zip(&self.methods) {
            info.method_infos
                .push(method.info(target, index, &mut part)?);
        }
        for value in &self.values {
            check_count(value.attributes.len(), SHORT)?;
            let bytes = value.value.to_le_bytes();
            let mut value_info = AdsEnumInfo::new(
                target.text(&value.name, SHORT)?,
                &bytes[..self.size as usize],
            );
            if is_extended {
                let comment = target.text(&value.comment, SHORT)?;
                value_info = value_info.with_ext(comment, attributes(target, &value.attributes)?);
            }
            info.enum_infos.push(value_info);
        }

        // The length of an entry is a multiple of 8
        let length = info.to_vec(target.encoding()).len();
        info.rest = vec![0; length.next_multiple_of(8) - length];
        Ok(info)
    }
}

impl FieldModel {
    fn info(&self, target: AdsTypeTarget, index: u32, guid: Guid) -> Result<AdsFieldInfo> {
        let mut flags = AdsTypeFlags::DATA_ITEM | AdsTypeFlags::TYPE_GUID | self.flags;
        flags.set(AdsTypeFlags::ATTRIBUTES, !self.attributes.is_empty());
        Ok(AdsFieldInfo {
            version: 1,
            hash_value: index,
            type_hash_value: 0,
            size: self.size,
            offset: self.offset,
            type_id: self.type_id,
            flags,
            name: target.text(&self.name, LONG)?,
            type_name: target.text(&self.type_name, LONG)?,
            comment: target.text(&self.comment, LONG)?,
            guid: Some(guid),
            attributes: attributes(target, &self.attributes)?,
            copy_mask: Vec::new(),
            rest: Vec::new(),
        })
    }
}

impl MethodModel {
    fn info(
        &self,
        target: AdsTypeTarget,
        index: u32,
        part: &mut impl FnMut(&str) -> Result<Part>,
    ) -> Result<AdsMethodInfo> {
        check_count(self.params.len(), LONG)?;
        let mut params = Vec::new();
        for param in &self.params {
            let flags = if param.is_output {
                AdsMethodParamFlags::OUT
            } else {
                AdsMethodParamFlags::IN
            };
            let of_type = part(&param.type_name)?;
            params.push(AdsMethodParamInfo::new(
                of_type.size,
                of_type.align,
                of_type.type_id,
                flags,
                of_type.guid,
                0,
                target.text(&param.name, LONG)?,
                target.text(&param.type_name, LONG)?,
            ));
        }
        let name = target.text(&self.name, LONG)?;
        let mut method = AdsMethodInfo::new(index, AdsMethodFlags::PLC_CALLING_CONVENTION, name)
            .with_parameters(params);
        if let Some(name) = &self.return_type {
            let returned = part(name)?;
            method = method.with_return_type(AdsMethodReturnTypeInfo::new(
                returned.size,
                returned.align,
                returned.type_id,
                returned.guid,
                target.text(name, LONG)?,
            ));
        }
        Ok(method)
    }
}

fn attributes(target: AdsTypeTarget, attributes: &[Attribute]) -> Result<Vec<AdsAttribute>> {
    check_count(attributes.len(), LONG)?;
    let mut result = Vec::new();
    for (name, value) in attributes {
        let (name, value) = (target.text(name, SHORT)?, target.text(value, SHORT)?);
        result.push(AdsAttribute::new(name, value));
    }
    Ok(result)
}

fn check_count(got: usize, max: usize) -> Result {
    if got > max {
        return Err(AdsDescribeError::TooLong { max, got });
    }
    Ok(())
}
