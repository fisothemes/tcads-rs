use super::access::{
    AdsArraySerializer, AdsMapSerializer, AdsRpcFieldSerializer, AdsStructSerializer,
    AdsTupleSerializer, unsupported_serialize_methods,
};
use crate::TypeProvider;
use crate::resolvers::{ResolvedField, resolve_alias, resolve_number_type};
use crate::validators::{validate_exact_size, validate_type_category, validate_type_id};
use crate::value::number::convert::lossy;
use crate::{Float, Number};
use serde::Serialize;
use serde::ser::{Impossible, Serializer};
use std::rc::Rc;
use tcads_core::{AdsStringEncoding, AdsTypeCategory, AdsTypeId, AdsTypeInfo};

/// Serializes a Rust value into a PLC memory layout, driven by `AdsTypeInfo` metadata.
///
/// # Note
///
/// The size of the buffer must be the size of [`AdsTypeInfo::size()`]
pub struct AdsSerializer<'ser, P: TypeProvider> {
    output: &'ser mut [u8],
    type_info: &'ser AdsTypeInfo,
    provider: &'ser P,
    resolved_fields: Option<Rc<[ResolvedField<'ser>]>>,
    encoding: AdsStringEncoding,
}

impl<'ser, P: TypeProvider> AdsSerializer<'ser, P> {
    /// Creates a new instance of the [`AdsSerializer`].
    pub fn new(output: &'ser mut [u8], type_info: &'ser AdsTypeInfo, provider: &'ser P) -> Self {
        Self {
            output,
            type_info,
            provider,
            resolved_fields: None,
            encoding: AdsStringEncoding::default(),
        }
    }

    /// Same as [`new`](Self::new), but carrying fields the caller already.
    pub fn with_resolved_fields(
        output: &'ser mut [u8],
        type_info: &'ser AdsTypeInfo,
        provider: &'ser P,
        resolved_fields: Rc<[ResolvedField<'ser>]>,
    ) -> Self {
        Self {
            output,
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

    /// The buffer that was passed to the serializer, i.e. the memory layout that will be written to
    /// the PLC.
    pub fn output(&self) -> &[u8] {
        self.output
    }

    /// The [`AdsTypeInfo`] that was used to resolve the type.
    pub fn type_info(&self) -> &AdsTypeInfo {
        self.type_info
    }

    /// The [`TypeProvider`] that is used to resolve the type if necessary, e.g. for aliases,
    /// structs, arrays, etc.
    pub fn provider(&self) -> &P {
        self.provider
    }

    /// Writes an exact number of bytes into a mutable output buffer.
    ///
    /// # Type Parameters
    ///
    /// - `N`: The size of the byte array, determined at compile time.
    pub fn write_bytes<const N: usize>(
        data: &mut [u8],
        bytes: [u8; N],
    ) -> Result<(), crate::Error> {
        validate_exact_size(data, N)?;
        data.copy_from_slice(&bytes);
        Ok(())
    }

    /// Encodes a `STRING` into a fixed-width, null-terminated Windows-1252 buffer.
    ///
    /// # Errors
    ///
    /// - [`Error::UnsupportedCharacter`](crate::Error::UnsupportedCharacter) if a character is not
    ///   in Windows-1252.
    /// - [`Error::SizeMismatch`](crate::Error::SizeMismatch) if the text is too long.
    pub fn write_string(output: &mut [u8], value: &str) -> Result<(), crate::Error> {
        let (encoded, _, has_errors) = encoding_rs::WINDOWS_1252.encode(value);
        if has_errors {
            // Otherwise they would be written as codes, such as `&#26085;`.
            let is_unsupported = |c: &char| {
                encoding_rs::WINDOWS_1252
                    .encode(c.encode_utf8(&mut [0; 4]))
                    .2
            };
            let character = value.chars().find(is_unsupported).unwrap_or_default();
            return Err(crate::Error::UnsupportedCharacter(character));
        }
        Self::write_text(output, &encoded)
    }

    /// Writes a `STRING` that is marked as UTF-8 into a fixed-width, null-terminated buffer.
    ///
    /// # Errors
    ///
    /// [`Error::SizeMismatch`](crate::Error::SizeMismatch) if the text is too long. Characters other
    /// than ASCII need more than one byte.
    pub fn write_utf8_string(output: &mut [u8], value: &str) -> Result<(), crate::Error> {
        Self::write_text(output, value.as_bytes())
    }

    fn write_text(output: &mut [u8], text: &[u8]) -> Result<(), crate::Error> {
        if text.len() + 1 > output.len() {
            return Err(crate::Error::SizeMismatch {
                expected: output.len(),
                got: text.len() + 1,
            });
        }

        output[..text.len()].copy_from_slice(text);
        output[text.len()..].fill(0);
        Ok(())
    }

    /// Encodes a `WSTRING` into a fixed-width, null-terminated UTF-16LE buffer.
    pub fn write_wstring(output: &mut [u8], value: &str) -> Result<(), crate::Error> {
        let encoded = value.encode_utf16();
        let needed = encoded.clone().count() * 2 + 2;
        if needed > output.len() {
            return Err(crate::Error::SizeMismatch {
                expected: output.len(),
                got: needed,
            });
        }

        let mut pos = 0;
        for unit in encoded {
            output[pos..pos + 2].copy_from_slice(&unit.to_le_bytes());
            pos += 2;
        }
        output[pos..].fill(0);
        Ok(())
    }

    fn write_enum_variant(self, variant: &str) -> Result<(), crate::Error> {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;

        validate_type_category(type_info, &[AdsTypeCategory::Enum], ptr_size)?;
        validate_exact_size(self.output, type_info.size() as usize)?;

        let value = type_info
            .enum_infos()
            .iter()
            .find(|e| e.name() == variant)
            .map(|e| e.value())
            .ok_or_else(|| {
                crate::Error::UnknownEnumVariant(variant.to_string(), type_info.name().to_string())
            })?;

        validate_exact_size(self.output, value.len())?;
        self.output.copy_from_slice(value);
        Ok(())
    }

    /// Converts a number to a `REAL`. An `f64` is rounded, because a `REAL` can't hold most decimal
    /// numbers exactly, such as `0.1`. Whole numbers must still fit exactly.
    fn to_real(number: Number) -> Result<f32, crate::Error> {
        let Number::Float(Float::LReal(n)) = number else {
            return f32::try_from(number);
        };

        let rounded = n as f32;
        if rounded.is_infinite() && n.is_finite() {
            return Err(lossy(n, "f32"));
        }
        Ok(rounded)
    }

    /// Writes a number in the type that the PLC stores it in. The value must stay the same, except
    /// for an `f64` in a `REAL`, see [`to_real`](Self::to_real).
    fn write_number(self, number: impl Into<Number>) -> Result<(), crate::Error> {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;
        let number = number.into();

        match resolve_number_type(type_info, ptr_size)? {
            AdsTypeId::Int8 => Self::write_bytes(self.output, i8::try_from(number)?.to_le_bytes()),
            AdsTypeId::Int16 => {
                Self::write_bytes(self.output, i16::try_from(number)?.to_le_bytes())
            }
            AdsTypeId::Int32 => {
                Self::write_bytes(self.output, i32::try_from(number)?.to_le_bytes())
            }
            AdsTypeId::Int64 => {
                Self::write_bytes(self.output, i64::try_from(number)?.to_le_bytes())
            }
            AdsTypeId::UInt8 => Self::write_bytes(self.output, u8::try_from(number)?.to_le_bytes()),
            AdsTypeId::UInt16 => {
                Self::write_bytes(self.output, u16::try_from(number)?.to_le_bytes())
            }
            AdsTypeId::UInt32 => {
                Self::write_bytes(self.output, u32::try_from(number)?.to_le_bytes())
            }
            AdsTypeId::UInt64 => {
                Self::write_bytes(self.output, u64::try_from(number)?.to_le_bytes())
            }
            AdsTypeId::Real32 => {
                Self::write_bytes(self.output, Self::to_real(number)?.to_le_bytes())
            }
            AdsTypeId::Real64 => {
                Self::write_bytes(self.output, f64::try_from(number)?.to_le_bytes())
            }
            other => Err(crate::Error::TypeMismatch {
                expected: format!(
                    "a numeric PLC type, but '{}' is {other:?}",
                    type_info.name()
                ),
            }),
        }
    }
}

impl<'ser, P: TypeProvider> Serializer for AdsSerializer<'ser, P> {
    type Ok = ();
    type Error = crate::Error;

    type SerializeSeq = AdsArraySerializer<'ser, P>;
    type SerializeTuple = AdsTupleSerializer<'ser, P>;
    type SerializeTupleStruct = AdsTupleSerializer<'ser, P>;
    type SerializeTupleVariant = Impossible<(), crate::Error>;
    type SerializeMap = AdsMapSerializer<'ser, P>;
    type SerializeStruct = AdsStructSerializer<'ser, P>;
    type SerializeStructVariant = Impossible<(), crate::Error>;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        validate_type_id(self.type_info, AdsTypeId::Bit)?;
        Self::write_bytes(self.output, [v as u8])
    }

    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        self.write_number(v)
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        let mut buf = [0u8; 4];
        self.serialize_str(v.encode_utf8(&mut buf))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;

        if AdsTypeCategory::determine(type_info, ptr_size) == AdsTypeCategory::Enum {
            return self.write_enum_variant(v);
        }

        match type_info.type_id() {
            AdsTypeId::String => match self.encoding {
                AdsStringEncoding::Windows1252 => Self::write_string(self.output, v),
                AdsStringEncoding::Utf8 => Self::write_utf8_string(self.output, v),
            },
            AdsTypeId::WString => Self::write_wstring(self.output, v),
            other => Err(crate::Error::TypeMismatch {
                expected: format!(
                    "STRING/WSTRING, but PLC type is '{}' ({other:?})",
                    self.type_info.name(),
                ),
            }),
        }
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        validate_exact_size(self.output, v.len())?;
        self.output.copy_from_slice(v);
        Ok(())
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Err(crate::Error::NoneNotRepresentable(
            self.type_info.name().into(),
        ))
    }

    fn serialize_some<T>(self, value: &T) -> Result<Self::Ok, Self::Error>
    where
        T: ?Sized + Serialize,
    {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Ok(())
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        self.write_enum_variant(variant)
    }

    fn serialize_newtype_struct<T>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error>
    where
        T: ?Sized + Serialize,
    {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error>
    where
        T: ?Sized + Serialize,
    {
        Err(crate::Error::TypeMismatch {
            expected: "unit enum variant (PLC enums carry no payload)".into(),
        })
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        let ptr_size = self.provider.get_platform_ptr_size();
        let type_info = resolve_alias(self.type_info, self.provider, ptr_size)?;

        validate_type_category(type_info, &[AdsTypeCategory::Array], ptr_size)?;
        validate_exact_size(self.output, type_info.size() as usize)?;

        AdsArraySerializer::new(
            type_info.array_infos(),
            type_info.type_name(),
            self.output,
            self.provider,
            len,
        )
        .map(|array| array.with_encoding(self.encoding))
    }

    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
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
        validate_exact_size(self.output, type_info.size() as usize)?;

        match AdsTypeCategory::determine(type_info, ptr_size) {
            AdsTypeCategory::Array => Ok(AdsTupleSerializer::Array(
                AdsArraySerializer::new(
                    type_info.array_infos(),
                    type_info.type_name(),
                    self.output,
                    self.provider,
                    Some(len),
                )?
                .with_encoding(self.encoding),
            )),
            AdsTypeCategory::Struct | AdsTypeCategory::FunctionBlock | AdsTypeCategory::Union => {
                if let Some(resolved) = &self.resolved_fields {
                    if resolved.len() != len {
                        return Err(crate::Error::ShapeMismatch {
                            expected: len,
                            got: resolved.len(),
                        });
                    }
                    return Ok(AdsTupleSerializer::Struct(
                        AdsStructSerializer::new(resolved.clone(), self.output, self.provider)
                            .with_encoding(self.encoding),
                    ));
                }
                let resolved = self.provider.get_fields(type_info)?;
                if resolved.len() != len {
                    return Err(crate::Error::ShapeMismatch {
                        expected: len,
                        got: resolved.len(),
                    });
                }
                Ok(AdsTupleSerializer::Struct(
                    AdsStructSerializer::new(resolved, self.output, self.provider)
                        .with_encoding(self.encoding),
                ))
            }
            _ => Err(crate::Error::TypeMismatch {
                expected: "array or struct (for tuple serialization)".into(),
            }),
        }
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        self.serialize_tuple(len)
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Err(crate::Error::TypeMismatch {
            expected: "unit enum variant (PLC enums carry no payload)".into(),
        })
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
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
        validate_exact_size(self.output, type_info.size() as usize)?;

        let type_name = type_info.name();
        let is_union = AdsTypeCategory::determine(type_info, ptr_size) == AdsTypeCategory::Union;
        if let Some(resolved) = self.resolved_fields {
            return Ok(AdsMapSerializer::new(
                type_name,
                resolved,
                self.output,
                self.provider,
                is_union,
            )
            .with_encoding(self.encoding));
        }

        let resolved = self.provider.get_fields(type_info)?;
        Ok(
            AdsMapSerializer::new(type_name, resolved, self.output, self.provider, is_union)
                .with_encoding(self.encoding),
        )
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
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
        validate_exact_size(self.output, type_info.size() as usize)?;

        if let Some(resolved) = &self.resolved_fields {
            if resolved.len() != len {
                return Err(crate::Error::ShapeMismatch {
                    expected: len,
                    got: resolved.len(),
                });
            }
            return Ok(
                AdsStructSerializer::new(resolved.clone(), self.output, self.provider)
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

        Ok(
            AdsStructSerializer::new(resolved, self.output, self.provider)
                .with_encoding(self.encoding),
        )
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Err(crate::Error::TypeMismatch {
            expected: "unit enum variant (PLC enums carry no payload)".into(),
        })
    }
}

/// Serializes a plain Rust tuple (or `()`) directly into a caller-supplied,
/// positional field list, with no wrapping PLC type involved at all.
///
/// Accepts exactly a plain tuple whose arity matches `fields.len()`, or `()`
/// when `fields` is empty. Anything else (a named struct, a bare scalar, a
/// seq) is rejected outright: a [`ShapeMismatch`](crate::Error::ShapeMismatch)
/// on an arity mismatch, or an explicit "not supported here" error for a
/// fundamentally different shape, never silently accepted or coerced.
pub struct AdsRpcSerializer<'ser, P: TypeProvider> {
    fields: Rc<[ResolvedField<'ser>]>,
    output: &'ser mut [u8],
    provider: &'ser P,
}

impl<'ser, P: TypeProvider> AdsRpcSerializer<'ser, P> {
    /// Creates a new instance of the [`AdsRpcSerializer`].
    pub fn new(
        fields: Rc<[ResolvedField<'ser>]>,
        output: &'ser mut [u8],
        provider: &'ser P,
    ) -> Self {
        Self {
            fields,
            output,
            provider,
        }
    }

    fn not_supported() -> crate::Error {
        crate::Error::InvalidRpcShape {
            got: "a scalar, map, or named-struct value".into(),
        }
    }
}

impl<'ser, P: TypeProvider> Serializer for AdsRpcSerializer<'ser, P> {
    type Ok = ();
    type Error = crate::Error;

    type SerializeSeq = AdsRpcFieldSerializer<'ser, P>;
    type SerializeTuple = AdsRpcFieldSerializer<'ser, P>;
    type SerializeTupleStruct = AdsRpcFieldSerializer<'ser, P>;
    type SerializeTupleVariant = Impossible<(), crate::Error>;
    type SerializeMap = Impossible<(), crate::Error>;
    type SerializeStruct = AdsRpcFieldSerializer<'ser, P>;
    type SerializeStructVariant = Impossible<(), crate::Error>;

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        if !self.fields.is_empty() {
            return Err(crate::Error::ShapeMismatch {
                expected: 0,
                got: self.fields.len(),
            });
        }
        Ok(())
    }

    fn serialize_newtype_struct<T>(
        self,
        _name: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        Err(Self::not_supported())
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        if let Some(len) = len
            && self.fields.len() != len
        {
            return Err(crate::Error::ShapeMismatch {
                expected: len,
                got: self.fields.len(),
            });
        }
        Ok(AdsRpcFieldSerializer::new(
            self.fields,
            self.output,
            self.provider,
        ))
    }

    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        if self.fields.len() != len {
            return Err(crate::Error::ShapeMismatch {
                expected: len,
                got: self.fields.len(),
            });
        }
        Ok(AdsRpcFieldSerializer::new(
            self.fields,
            self.output,
            self.provider,
        ))
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        self.serialize_tuple(len)
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        if self.fields.len() != len {
            return Err(crate::Error::ShapeMismatch {
                expected: len,
                got: self.fields.len(),
            });
        }
        Ok(AdsRpcFieldSerializer::new(
            self.fields,
            self.output,
            self.provider,
        ))
    }

    unsupported_serialize_methods! {
        Self::not_supported =>
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str bytes none some
        unit_struct unit_variant newtype_variant tuple_variant map struct_variant
    }
}

#[cfg(test)]
mod tests {
    use crate::resolvers::ResolvedField;
    use crate::{
        AdsTypeCache, Error, Value, from_bytes, from_bytes_with, from_rpc_fields, to_bytes_with,
        to_rpc_fields, to_vec,
    };
    use serde::Serialize;
    use std::rc::Rc;
    use tcads_core::{AdsStringEncoding, AdsTypeId, AdsTypeInfo};

    /// Describes a number type, the way the PLC does.
    fn number_type(name: &str, type_id: AdsTypeId, size: u32) -> AdsTypeInfo {
        let mut entry = vec![0u8; 42];
        entry[4..8].copy_from_slice(&1u32.to_le_bytes()); // Version
        entry[16..20].copy_from_slice(&size.to_le_bytes());
        entry[24..28].copy_from_slice(&type_id.to_bytes());
        entry[28..32].copy_from_slice(&1u32.to_le_bytes()); // Flags: data type
        entry[32..34].copy_from_slice(&(name.len() as u16).to_le_bytes());
        entry.extend_from_slice(name.as_bytes());
        entry.extend_from_slice(&[0; 3]); // Ends of the name, type name and comment

        let length = entry.len() as u32;
        entry[..4].copy_from_slice(&length.to_le_bytes());
        AdsTypeInfo::try_from_slice(&entry, AdsStringEncoding::Windows1252)
            .unwrap()
            .0
    }

    fn write_real(value: impl Serialize) -> crate::Result<f32> {
        let real = number_type("REAL", AdsTypeId::Real32, 4);
        let bytes = to_vec(value, &real, &AdsTypeCache::new(8))?;
        Ok(f32::from_le_bytes(bytes.try_into().unwrap()))
    }

    #[test]
    fn f64_is_rounded_to_real() {
        assert_eq!(write_real(0.1f64).unwrap(), 0.1f32);
        assert_eq!(write_real(-65.3f64).unwrap(), -65.3f32);
        assert_eq!(write_real(0.5f64).unwrap(), 0.5f32);
        assert_eq!(write_real(Value::from(0.1f64)).unwrap(), 0.1f32);
    }

    #[test]
    fn f64_too_large_for_real_is_an_error() {
        for value in [1e300f64, -1e300, f64::MAX] {
            assert!(matches!(
                write_real(value),
                Err(Error::LossyConversion { .. })
            ));
        }
        assert_eq!(write_real(f32::MAX as f64).unwrap(), f32::MAX);
    }

    #[test]
    fn infinity_and_nan_are_kept_in_real() {
        assert_eq!(write_real(f64::INFINITY).unwrap(), f32::INFINITY);
        assert_eq!(write_real(f64::NEG_INFINITY).unwrap(), f32::NEG_INFINITY);
        assert!(write_real(f64::NAN).unwrap().is_nan());
    }

    #[test]
    fn integers_must_fit_exactly_in_real() {
        assert_eq!(write_real(1u32).unwrap(), 1.0);
        assert_eq!(write_real(16_777_216u32).unwrap(), 16_777_216.0);
        assert!(matches!(
            write_real(16_777_217u32),
            Err(Error::LossyConversion { .. })
        ));
    }

    #[test]
    fn floats_must_fit_exactly_in_integers() {
        let dint = number_type("DINT", AdsTypeId::Int32, 4);
        let types = AdsTypeCache::new(8);
        assert_eq!(to_vec(1.0f64, &dint, &types).unwrap(), 1i32.to_le_bytes());
        assert!(matches!(
            to_vec(1.5f64, &dint, &types),
            Err(Error::LossyConversion { .. })
        ));
    }

    /// Otherwise reading a struct and writing it back could change a value.
    #[test]
    fn reading_lreal_as_f32_is_not_rounded() {
        let lreal = number_type("LREAL", AdsTypeId::Real64, 8);
        let types = AdsTypeCache::new(8);
        assert!(matches!(
            from_bytes::<f32, _>(&0.1f64.to_le_bytes(), &lreal, &types),
            Err(Error::LossyConversion { .. })
        ));
        assert_eq!(
            from_bytes::<f32, _>(&0.5f64.to_le_bytes(), &lreal, &types).unwrap(),
            0.5
        );
    }

    /// The PLC gives `LTIME` no number type, and it has 8 bytes on a 32-bit PLC too.
    #[test]
    fn ltime_has_eight_bytes_on_every_plc() {
        let ltime = number_type("LTIME", AdsTypeId::BigType, 8);
        for pointer_size in [4, 8] {
            let types = AdsTypeCache::new(pointer_size);
            let bytes = to_vec(3_600_000_000_000_001u64, &ltime, &types).unwrap();
            assert_eq!(bytes, 3_600_000_000_000_001u64.to_le_bytes());
            let value: u64 = from_bytes(&bytes, &ltime, &types).unwrap();
            assert_eq!(value, 3_600_000_000_000_001);
        }
    }

    #[test]
    fn pointer_sized_integers_follow_the_plc() {
        for size in [4u8, 8] {
            let uxint = number_type("__UXINT", AdsTypeId::BigType, size.into());
            let bytes = to_vec(7u32, &uxint, &AdsTypeCache::new(size)).unwrap();
            assert_eq!(bytes.len(), size as usize);
            assert_eq!(bytes[0], 7);
        }
    }

    fn write_text(type_id: AdsTypeId, size: u32, text: &str) -> crate::Result<Vec<u8>> {
        let text_type = number_type("Text", type_id, size);
        to_vec(text, &text_type, &AdsTypeCache::new(8))
    }

    #[test]
    fn string_holds_windows_1252() {
        let bytes = write_text(AdsTypeId::String, 6, "Aä€").unwrap();
        assert_eq!(bytes, [b'A', 0xE4, 0x80, 0, 0, 0]);
    }

    #[test]
    fn string_refuses_other_characters() {
        for text in ["日本", "Tank 日"] {
            assert!(matches!(
                write_text(AdsTypeId::String, 81, text),
                Err(Error::UnsupportedCharacter('日'))
            ));
        }
    }

    #[test]
    fn wstring_holds_other_characters() {
        let bytes = write_text(AdsTypeId::WString, 6, "日本").unwrap();
        assert_eq!(bytes, [0xE5, 0x65, 0x2C, 0x67, 0, 0]);
    }

    #[test]
    fn utf8_string_holds_every_character() {
        let string = number_type("STRING(5)", AdsTypeId::String, 6);
        let types = AdsTypeCache::new(8);
        let write = |text: &str| {
            let mut bytes = [0xFF; 6];
            to_bytes_with(text, &mut bytes, &string, &types, AdsStringEncoding::Utf8)?;
            Ok::<_, Error>(bytes)
        };
        let read = |bytes: &[u8]| {
            from_bytes_with::<String, _>(bytes, &string, &types, AdsStringEncoding::Utf8)
        };

        assert_eq!(write("ü漢").unwrap(), [0xC3, 0xBC, 0xE6, 0xBC, 0xA2, 0]);
        assert_eq!(read(&write("ü漢").unwrap()).unwrap(), "ü漢");

        // Six bytes, but there is only room for five and the end.
        assert!(matches!(write("üüü"), Err(Error::SizeMismatch { .. })));

        // The PLC cut the last character in half.
        assert!(matches!(read(b"a\xC3\0\0\0\0"), Err(Error::InvalidUtf8(_))));
    }

    /// The error names the Rust count first, and the PLC count second.
    #[test]
    fn wrong_number_of_rpc_values_is_reported_the_right_way_round() {
        let dint = number_type("DINT", AdsTypeId::Int32, 4);
        let types = AdsTypeCache::new(8);
        let fields: Rc<[_]> = [0, 4]
            .map(|offset| ResolvedField::new(offset, 4, &dint))
            .into();
        let write = |value: &dyn Fn(&mut [u8]) -> crate::Result<()>| value(&mut [0; 8]);

        #[derive(Serialize)]
        struct Three(i32, i32, i32);
        #[derive(Serialize)]
        struct Named {
            only: i32,
        }

        for (result, rust_count) in [
            (
                write(&|b| to_rpc_fields((1, 2, 3), b, fields.clone(), &types)),
                3,
            ),
            (
                write(&|b| to_rpc_fields(vec![1; 5], b, fields.clone(), &types)),
                5,
            ),
            (
                write(&|b| to_rpc_fields(Three(1, 2, 3), b, fields.clone(), &types)),
                3,
            ),
            (
                write(&|b| to_rpc_fields(Named { only: 1 }, b, fields.clone(), &types)),
                1,
            ),
            (write(&|b| to_rpc_fields((), b, fields.clone(), &types)), 0),
            (
                from_rpc_fields::<(i32, i32, i32), _>(&[0; 8], fields.clone(), &types).map(drop),
                3,
            ),
            (from_rpc_fields::<(), _>(&[0; 8], fields.clone(), &types), 0),
        ] {
            assert_shape(result, rust_count, 2);
        }
    }

    /// Every field has its own encoding, and the others get the one of the project.
    #[test]
    fn fields_keep_their_own_encoding() {
        let string = number_type("STRING(3)", AdsTypeId::String, 4);
        let types = AdsTypeCache::new(8);
        let marked = Some(AdsStringEncoding::Utf8);
        let fields: Rc<[_]> = [
            ResolvedField::new(0, 4, &string),
            ResolvedField::new(4, 4, &string).with_encoding(marked),
        ]
        .into();

        let mut bytes = [0; 8];
        to_rpc_fields(("ü", "ü"), &mut bytes, fields.clone(), &types).unwrap();
        assert_eq!(bytes, [0xFC, 0, 0, 0, 0xC3, 0xBC, 0, 0]);
        let read: (String, String) = from_rpc_fields(&bytes, fields, &types).unwrap();
        assert_eq!(read, ("ü".into(), "ü".into()));
    }

    /// Serializes as a list without a known length.
    struct Unsized(usize);

    impl Serialize for Unsized {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeSeq;
            let mut seq = serializer.serialize_seq(None)?;
            for _ in 0..self.0 {
                seq.serialize_element(&1u8)?;
            }
            seq.end()
        }
    }

    #[test]
    fn wrong_array_length_is_reported_the_right_way_round() {
        // ARRAY [0..7] OF BYTE
        let entry = [
            96, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 17, 0, 0, 0,
            129, 0, 0, 0, 20, 0, 4, 0, 0, 0, 1, 0, 0, 0, 65, 82, 82, 65, 89, 32, 91, 48, 46, 46,
            55, 93, 32, 79, 70, 32, 66, 89, 84, 69, 0, 66, 89, 84, 69, 0, 0, 0, 0, 0, 0, 8, 0, 0,
            0, 133, 93, 86, 254, 123, 146, 8, 45, 16, 67, 18, 79, 95, 146, 30, 53, 0, 0, 0,
        ];
        let array = AdsTypeInfo::try_from_slice(&entry, AdsStringEncoding::Windows1252)
            .unwrap()
            .0;
        let mut types = AdsTypeCache::new(8);
        types.insert(number_type("BYTE", AdsTypeId::UInt8, 1));

        assert_eq!(to_vec(Unsized(8), &array, &types).unwrap(), [1; 8]);
        assert_shape(to_vec(Unsized(5), &array, &types).map(drop), 5, 8);
        assert_shape(to_vec(Unsized(9), &array, &types).map(drop), 9, 8);
        assert_shape(to_vec(vec![1u8; 5], &array, &types).map(drop), 5, 8);
    }

    fn assert_shape(result: crate::Result<()>, rust_count: usize, plc_count: usize) {
        match result {
            Err(Error::ShapeMismatch { expected, got }) => {
                assert_eq!((expected, got), (rust_count, plc_count));
            }
            other => panic!("expected ShapeMismatch, got {other:?}"),
        }
    }
}
