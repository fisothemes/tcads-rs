//! What a formatter collects about a type. The bytes are written from this.

use super::super::{AdsTypeFlags, AdsTypeId, Guid};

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
