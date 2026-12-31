use super::access::{
    AdsArrayAccess, AdsEnumAccess, AdsMapAccess, AdsRpcFieldAccess, AdsStructAccess,
};
use crate::resolvers::{ResolvedField, resolve_alias, resolve_number_type};
use crate::validators::{validate_exact_size, validate_type_category, validate_type_id};
use crate::{Float, Integer, Number, SignedInteger, TypeProvider, UnsignedInteger};
use serde::de::{Deserializer, Visitor};
use std::borrow::Cow;
use std::rc::Rc;
use tcads_core::{AdsStringEncoding, AdsTypeCategory, AdsTypeId, AdsTypeInfo};

/// Deserializes a PLC memory layout into a Rust type using the [`AdsTypeInfo`].
pub struct AdsDeserializer<'de, P: TypeProvider> {
    input: &'de [u8],
    type_info: &'de AdsTypeInfo,
    provider: &'de P,
    resolved_fields: Option<Rc<[ResolvedField<'de>]>>,
    encoding: AdsStringEncoding,
}

impl<'de, P: TypeProvider> AdsDeserializer<'de, P> {
    /// Creates a new instance of the [`AdsDeserializer`].
    pub fn new(input: &'de [u8], type_info: &'de AdsTypeInfo, provider: &'de P) -> Self {
        Self {
            input,
            type_info,
            provider,
            resolved_fields: None,
            encoding: AdsStringEncoding::default(),
        }
    }

    /// Same as [`new`](Self::new), but carrying fields the caller already
    /// resolved (see [`AdsArrayAccess`]'s doc comment for why this exists).
    pub fn with_resolved_fields(
        input: &'de [u8],
        type_info: &'de AdsTypeInfo,
        provider: &'de P,
        resolved_fields: Rc<[ResolvedField<'de>]>,
    ) -> Self {
        Self {
            input,
            type_info,
            provider,
            resolved_fields: Some(resolved_fields),
            encoding: AdsStringEncoding::default(),
        }
    }

    /// Sets the encoding of every `STRING` that has no mark of its own.
    pub fn with_encoding(self, encoding: AdsStringEncoding) -> Self {
        Self { encoding, ..self }
    }

    /// The buffer that was passed to the deserializer, i.e. the memory layout that was obtained
    /// from the PLC.
    pub fn input(&self) -> &[u8] {
        self.input
    }

    /// The [`AdsTypeInfo`] that was passed to the deserializer.
    pub fn type_info(&self) -> &AdsTypeInfo {
        self.type_info
    }

    /// The [`TypeProvider`] that is used to resolve the type further if necessary, e.g. for
    /// aliases, structs, arrays, etc.
    pub fn provider(&self) -> &P {
        self.provider
    }

    /// Reads the exact number of bytes from the input buffer.
    ///
    /// # Type Parameters
    ///
    /// - `N`: The size of the byte array, determined at compile time.
    pub fn read_bytes<const N: usize>(data: impl AsRef<[u8]>) -> Result<[u8; N], crate::Error> {
        data.as_ref()
            .try_into()
            .map_err(|_| crate::Error::SizeMismatch {
                expected: N,
                got: data.as_ref().len(),
            })
    }

    /// Decodes a `STRING`'s raw bytes (null-terminated) to UTF-8.
    fn read_string(
        input: &'de [u8],
        encoding: AdsStringEncoding,
    ) -> Result<Cow<'de, str>, crate::Error> {
        let null_pos = input.iter().position(|&b| b == 0).unwrap_or(input.len());
        let text = &input[..null_pos];
        Ok(match encoding {
            AdsStringEncoding::Windows1252 => encoding_rs::WINDOWS_1252.decode(text).0,
            AdsStringEncoding::Utf8 => Cow::Borrowed(std::str::from_utf8(text)?),
        })
    }

    /// Decodes a `WSTRING`'s raw bytes (null-terminated UTF-16LE) to UTF-8.
    fn read_wstring(input: &'de [u8]) -> Cow<'de, str> {
        let mut null_pos = input.len();
        for (i, chunk) in input.as_chunks::<2>().0.iter().enumerate() {
            if chunk[0] == 0 && chunk[1] == 0 {
                null_pos = i * 2;
                break;
            }
        }
        encoding_rs::UTF_16LE.decode(&input[..null_pos]).0
    }

    fn read_number(&self) -> Result<Number, crate::Error> {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;

        Ok(match resolve_number_type(type_info, ptr_size)? {
            AdsTypeId::Int8 => Number::from(i8::from_le_bytes(Self::read_bytes(self.input)?)),
            AdsTypeId::Int16 => Number::from(i16::from_le_bytes(Self::read_bytes(self.input)?)),
            AdsTypeId::Int32 => Number::from(i32::from_le_bytes(Self::read_bytes(self.input)?)),
            AdsTypeId::Int64 => Number::from(i64::from_le_bytes(Self::read_bytes(self.input)?)),
            AdsTypeId::UInt8 => Number::from(u8::from_le_bytes(Self::read_bytes(self.input)?)),
            AdsTypeId::UInt16 => Number::from(u16::from_le_bytes(Self::read_bytes(self.input)?)),
            AdsTypeId::UInt32 => Number::from(u32::from_le_bytes(Self::read_bytes(self.input)?)),
            AdsTypeId::UInt64 => Number::from(u64::from_le_bytes(Self::read_bytes(self.input)?)),
            AdsTypeId::Real32 => Number::from(f32::from_le_bytes(Self::read_bytes(self.input)?)),
            AdsTypeId::Real64 => Number::from(f64::from_le_bytes(Self::read_bytes(self.input)?)),
            other => {
                return Err(crate::Error::TypeMismatch {
                    expected: format!(
                        "a numeric PLC type, but '{}' is {other:?}",
                        type_info.name()
                    ),
                });
            }
        })
    }

    /// Passes the number on to `visitor`, in the width that the PLC stores it in.
    fn visit_number<V>(self, visitor: V) -> Result<V::Value, crate::Error>
    where
        V: Visitor<'de>,
    {
        match self.read_number()? {
            Number::Integer(Integer::Signed(n)) => match n {
                SignedInteger::SInt(n) => visitor.visit_i8(n),
                SignedInteger::Int(n) => visitor.visit_i16(n),
                SignedInteger::DInt(n) => visitor.visit_i32(n),
                SignedInteger::LInt(n) => visitor.visit_i64(n),
            },
            Number::Integer(Integer::Unsigned(n)) => match n {
                UnsignedInteger::Byte(n) => visitor.visit_u8(n),
                UnsignedInteger::UInt(n) => visitor.visit_u16(n),
                UnsignedInteger::UDInt(n) => visitor.visit_u32(n),
                UnsignedInteger::ULInt(n) => visitor.visit_u64(n),
            },
            Number::Float(Float::Real(n)) => visitor.visit_f32(n),
            Number::Float(Float::LReal(n)) => visitor.visit_f64(n),
        }
    }

    /// Returns the name of the enum variant in the input, if the enum has one for it.
    fn enum_variant(&self, type_info: &'de AdsTypeInfo) -> Option<&'de str> {
        type_info
            .enum_infos()
            .iter()
            .find(|e| e.value() == self.input)
            .map(|e| e.name())
    }
}

macro_rules! deserialize_numeric {
    ($($method:ident: $visit:ident($ty:ty),)*) => {$(
        fn $method<V>(self, visitor: V) -> Result<V::Value, Self::Error>
        where
            V: Visitor<'de>,
        {
            visitor.$visit(<$ty>::try_from(self.read_number()?)?)
        }
    )*};
}

impl<'de, P: TypeProvider> Deserializer<'de> for AdsDeserializer<'de, P> {
    type Error = crate::Error;

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        let type_info = self.type_info;
        let pointer_size = self.provider.get_platform_ptr_size();

        match AdsTypeCategory::determine(type_info, pointer_size) {
            AdsTypeCategory::Primitive | AdsTypeCategory::SubRange | AdsTypeCategory::Bitset => {
                match type_info.type_id() {
                    AdsTypeId::Bit => self.deserialize_bool(visitor),
                    _ => self.visit_number(visitor),
                }
            }
            AdsTypeCategory::String => self.deserialize_string(visitor),
            AdsTypeCategory::Enum => match self.enum_variant(type_info) {
                Some(name) => visitor.visit_enum(AdsEnumAccess::new(name)),
                // The PLC can hold any number here, for example if it never set the variable.
                None => self.visit_number(visitor),
            },
            AdsTypeCategory::Pointer | AdsTypeCategory::Reference | AdsTypeCategory::Interface => {
                self.visit_number(visitor)
            }
            AdsTypeCategory::Alias => {
                let target = resolve_alias(type_info, self.provider, pointer_size)?;
                Self::new(self.input, target, self.provider)
                    .with_encoding(self.encoding)
                    .deserialize_any(visitor)
            }
            AdsTypeCategory::Struct | AdsTypeCategory::FunctionBlock | AdsTypeCategory::Union => {
                self.deserialize_map(visitor)
            }
            AdsTypeCategory::Array => self.deserialize_seq(visitor),
            AdsTypeCategory::None => self.deserialize_unit(visitor),
            AdsTypeCategory::Program | AdsTypeCategory::Function => {
                unreachable!("AdsTypeCategory::determine never returns Program/Function")
            }
        }
    }

    fn deserialize_bool<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        validate_type_id(self.type_info, AdsTypeId::Bit)?;
        let byte = Self::read_bytes::<1>(self.input)?[0];

        visitor.visit_bool(byte != 0)
    }

    deserialize_numeric! {
        deserialize_i8:  visit_i8(i8),
        deserialize_i16: visit_i16(i16),
        deserialize_i32: visit_i32(i32),
        deserialize_i64: visit_i64(i64),
        deserialize_u8:  visit_u8(u8),
        deserialize_u16: visit_u16(u16),
        deserialize_u32: visit_u32(u32),
        deserialize_u64: visit_u64(u64),
        deserialize_f32: visit_f32(f32),
        deserialize_f64: visit_f64(f64),
    }

    fn deserialize_char<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        self.deserialize_str(visitor)
    }

    fn deserialize_str<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        validate_exact_size(self.input, self.type_info.size() as usize)?;

        match self.type_info.type_id() {
            AdsTypeId::String => match Self::read_string(self.input, self.encoding)? {
                Cow::Borrowed(s) => visitor.visit_borrowed_str(s),
                Cow::Owned(s) => visitor.visit_string(s),
            },
            AdsTypeId::WString => match Self::read_wstring(self.input) {
                Cow::Borrowed(s) => visitor.visit_borrowed_str(s),
                Cow::Owned(s) => visitor.visit_string(s),
            },
            other => Err(crate::Error::TypeMismatch {
                expected: format!(
                    "STRING/WSTRING, but PLC type is '{}' ({other:?})",
                    self.type_info.name(),
                ),
            }),
        }
    }

    fn deserialize_string<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        validate_exact_size(self.input, self.type_info.size() as usize)?;

        let decoded_string = match self.type_info.type_id() {
            AdsTypeId::String => Self::read_string(self.input, self.encoding)?.into_owned(),
            AdsTypeId::WString => Self::read_wstring(self.input).into_owned(),
            other => {
                return Err(crate::Error::TypeMismatch {
                    expected: format!(
                        "STRING/WSTRING, but PLC type is '{}' ({other:?})",
                        self.type_info.name(),
                    ),
                });
            }
        };

        visitor.visit_string(decoded_string)
    }

    fn deserialize_bytes<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        visitor.visit_borrowed_bytes(self.input)
    }

    fn deserialize_byte_buf<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_option<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        visitor.visit_some(self)
    }

    fn deserialize_unit<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        visitor.visit_unit()
    }

    fn deserialize_newtype_struct<V>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;

        validate_type_category(type_info, &[AdsTypeCategory::Array], ptr_size)?;
        validate_exact_size(self.input, type_info.size() as usize)?;

        let array = AdsArrayAccess::new(
            type_info.array_infos(),
            type_info.type_name(),
            self.input,
            self.provider,
        )?
        .with_encoding(self.encoding);
        visitor.visit_seq(array)
    }

    fn deserialize_tuple<V>(self, len: usize, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;

        validate_type_category(
            type_info,
            &[
                AdsTypeCategory::Struct,
                AdsTypeCategory::FunctionBlock,
                AdsTypeCategory::Union,
                AdsTypeCategory::Array,
            ],
            ptr_size,
        )?;
        validate_exact_size(self.input, type_info.size() as usize)?;

        match AdsTypeCategory::determine(type_info, ptr_size) {
            AdsTypeCategory::Array => {
                // Other dimensions are nested, and checked on their own.
                let count = type_info.array_infos()[0].element_count() as usize;
                if count != len {
                    return Err(crate::Error::ShapeMismatch {
                        expected: len,
                        got: count,
                    });
                }
                let array = AdsArrayAccess::new(
                    type_info.array_infos(),
                    type_info.type_name(),
                    self.input,
                    self.provider,
                )?
                .with_encoding(self.encoding);
                visitor.visit_seq(array)
            }
            AdsTypeCategory::Struct | AdsTypeCategory::FunctionBlock | AdsTypeCategory::Union => {
                if let Some(resolved) = &self.resolved_fields {
                    if resolved.len() != len {
                        return Err(crate::Error::ShapeMismatch {
                            expected: len,
                            got: resolved.len(),
                        });
                    }
                    return visitor.visit_seq(
                        AdsStructAccess::new(resolved.clone(), self.input, self.provider)
                            .with_encoding(self.encoding),
                    );
                }
                let resolved = self.provider.get_fields(type_info)?;
                if resolved.len() != len {
                    return Err(crate::Error::ShapeMismatch {
                        expected: len,
                        got: resolved.len(),
                    });
                }
                visitor.visit_seq(
                    AdsStructAccess::new(resolved, self.input, self.provider)
                        .with_encoding(self.encoding),
                )
            }
            _ => Err(crate::Error::TypeMismatch {
                expected: "array or struct (for tuple deserialization)".into(),
            }),
        }
    }

    fn deserialize_tuple_struct<V>(
        self,
        _name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        self.deserialize_tuple(len, visitor)
    }

    fn deserialize_map<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;

        validate_type_category(
            type_info,
            &[
                AdsTypeCategory::Struct,
                AdsTypeCategory::FunctionBlock,
                AdsTypeCategory::Union,
            ],
            ptr_size,
        )?;
        validate_exact_size(self.input, type_info.size() as usize)?;

        if let Some(resolved) = &self.resolved_fields {
            return visitor.visit_map(
                AdsMapAccess::new(resolved.clone(), self.input, self.provider)
                    .with_encoding(self.encoding),
            );
        }

        let resolved = self.provider.get_fields(type_info)?;
        visitor.visit_map(
            AdsMapAccess::new(resolved, self.input, self.provider).with_encoding(self.encoding),
        )
    }

    fn deserialize_struct<V>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;

        validate_type_category(
            type_info,
            &[
                AdsTypeCategory::Struct,
                AdsTypeCategory::FunctionBlock,
                AdsTypeCategory::Union,
            ],
            ptr_size,
        )?;
        validate_exact_size(self.input, type_info.size() as usize)?;

        if let Some(resolved) = &self.resolved_fields {
            if resolved.len() != fields.len() {
                return Err(crate::Error::ShapeMismatch {
                    expected: fields.len(),
                    got: resolved.len(),
                });
            }
            return visitor.visit_seq(
                AdsStructAccess::new(resolved.clone(), self.input, self.provider)
                    .with_encoding(self.encoding),
            );
        }

        let resolved = self.provider.get_fields(type_info)?;
        if resolved.len() != fields.len() {
            return Err(crate::Error::ShapeMismatch {
                expected: fields.len(),
                got: resolved.len(),
            });
        }

        visitor.visit_seq(
            AdsStructAccess::new(resolved, self.input, self.provider).with_encoding(self.encoding),
        )
    }

    fn deserialize_enum<V>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;

        validate_type_category(type_info, &[AdsTypeCategory::Enum], ptr_size)?;
        validate_exact_size(self.input, type_info.size() as usize)?;

        match self.enum_variant(type_info) {
            Some(name) => visitor.visit_enum(AdsEnumAccess::new(name)),
            None => {
                let discriminant =
                    Integer::try_from_le_slice(self.input, self.type_info.type_id())?;
                Err(crate::Error::UnknownEnumDiscriminant(
                    discriminant,
                    self.type_info.name().to_string(),
                ))
            }
        }
    }

    fn deserialize_identifier<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        self.deserialize_any(visitor)
    }

    fn deserialize_ignored_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        visitor.visit_unit()
    }
}

/// Deserializes a plain Rust tuple (or `()`) directly out of a caller-supplied,
/// positional field list.
///
/// The read-side mirror of [`AdsRpcSerializer`](crate::ser::AdsRpcSerializer).
pub struct AdsRpcDeserializer<'de, P: TypeProvider> {
    fields: Rc<[ResolvedField<'de>]>,
    input: &'de [u8],
    provider: &'de P,
}

impl<'de, P: TypeProvider> AdsRpcDeserializer<'de, P> {
    /// Creates a new instance of the [`AdsRpcDeserializer`].
    pub fn new(fields: Rc<[ResolvedField<'de>]>, input: &'de [u8], provider: &'de P) -> Self {
        Self {
            fields,
            input,
            provider,
        }
    }
}

impl<'de, P: TypeProvider> Deserializer<'de> for AdsRpcDeserializer<'de, P> {
    type Error = crate::Error;

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        if self.fields.is_empty() {
            visitor.visit_unit()
        } else {
            visitor.visit_seq(AdsRpcFieldAccess::new(
                self.fields,
                self.input,
                self.provider,
            ))
        }
    }

    fn deserialize_unit<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        if !self.fields.is_empty() {
            return Err(crate::Error::ShapeMismatch {
                expected: 0,
                got: self.fields.len(),
            });
        }
        visitor.visit_unit()
    }

    fn deserialize_seq<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        visitor.visit_seq(AdsRpcFieldAccess::new(
            self.fields,
            self.input,
            self.provider,
        ))
    }

    fn deserialize_tuple<V>(self, len: usize, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        if self.fields.len() != len {
            return Err(crate::Error::ShapeMismatch {
                expected: len,
                got: self.fields.len(),
            });
        }
        visitor.visit_seq(AdsRpcFieldAccess::new(
            self.fields,
            self.input,
            self.provider,
        ))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf
        option unit_struct newtype_struct tuple_struct map struct
        enum identifier ignored_any
    }
}
