use super::unsupported_serialize_methods;
use crate::TypeProvider;
use crate::resolvers::ResolvedField;
use serde::ser::{Impossible, SerializeMap};
use std::rc::Rc;
use tcads_core::AdsStringEncoding;

/// Writes struct fields by name, for dynamically keyed values (`Value`, `HashMap<String, _>`)
/// where there's no compile-time field order to fall back on.
///
/// Every field has to be there, or at least one of them for a union.
pub struct AdsMapSerializer<'ser, P: TypeProvider> {
    type_name: &'ser str,
    fields: Rc<[ResolvedField<'ser>]>,
    output: &'ser mut [u8],
    provider: &'ser P,
    pending_field: Option<ResolvedField<'ser>>,
    /// Which of `fields` were written.
    written: Vec<bool>,
    is_union: bool,
    encoding: AdsStringEncoding,
}

impl<'ser, P: TypeProvider> AdsMapSerializer<'ser, P> {
    /// Sets the encoding of every `STRING` that has no mark of its own.
    pub fn with_encoding(self, encoding: AdsStringEncoding) -> Self {
        Self { encoding, ..self }
    }

    pub(crate) fn new(
        type_name: &'ser str,
        fields: Rc<[ResolvedField<'ser>]>,
        output: &'ser mut [u8],
        provider: &'ser P,
        is_union: bool,
    ) -> Self {
        Self {
            written: vec![false; fields.len()],
            is_union,
            type_name,
            fields,
            output,
            provider,
            encoding: AdsStringEncoding::default(),
            pending_field: None,
        }
    }

    fn take_field(&mut self, name: &str) -> Result<ResolvedField<'ser>, crate::Error> {
        let index = self
            .fields
            .iter()
            .position(|f| f.name() == name)
            .ok_or_else(|| {
                crate::Error::UnknownField(name.to_string(), self.type_name.to_string())
            })?;
        self.written[index] = true;
        Ok(self.fields[index].clone())
    }

    /// Returns the name of the first field that the map should have had.
    fn missing_field(&self) -> Option<&'ser str> {
        let is_written = |name: &str| {
            let mut fields = self.fields.iter().zip(&self.written);
            fields.any(|(field, written)| *written && field.name() == name)
        };

        if self.is_union && self.written.contains(&true) {
            return None;
        }
        self.fields
            .iter()
            .map(|field| field.name())
            .find(|name| !is_written(name))
    }
}

impl<'ser, P: TypeProvider> SerializeMap for AdsMapSerializer<'ser, P> {
    type Ok = ();
    type Error = crate::Error;

    fn serialize_key<T>(&mut self, key: &T) -> Result<(), Self::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        let name = key.serialize(FieldNameSerializer)?;
        self.pending_field = Some(self.take_field(&name)?);
        Ok(())
    }

    fn serialize_value<T>(&mut self, value: &T) -> Result<(), Self::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        let field = self
            .pending_field
            .take()
            .expect("serialize_value called before serialize_key");

        super::serialize_field(value, &field, self.output, self.provider, self.encoding)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        match self.missing_field() {
            Some(name) => Err(crate::Error::MissingField(
                name.to_string(),
                self.type_name.to_string(),
            )),
            None => Ok(()),
        }
    }
}

/// Renders a map key to a `String` so it can be matched against a field name.
///
/// Struct fields in PLC memory are always addressed by name, so only string-like keys
/// make sense here (e.g. `HashMap<String, Value>` or an enum used as a key).
struct FieldNameSerializer;

impl FieldNameSerializer {
    fn not_a_field_name() -> crate::Error {
        crate::Error::Custom("struct field names must be string-like".into())
    }
}

impl serde::Serializer for FieldNameSerializer {
    type Ok = String;
    type Error = crate::Error;

    type SerializeSeq = Impossible<String, crate::Error>;
    type SerializeTuple = Impossible<String, crate::Error>;
    type SerializeTupleStruct = Impossible<String, crate::Error>;
    type SerializeTupleVariant = Impossible<String, crate::Error>;
    type SerializeMap = Impossible<String, crate::Error>;
    type SerializeStruct = Impossible<String, crate::Error>;
    type SerializeStructVariant = Impossible<String, crate::Error>;

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_some<T>(self, value: &T) -> Result<Self::Ok, Self::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        value.serialize(self)
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Ok(variant.to_string())
    }

    fn serialize_newtype_struct<T>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        value.serialize(self)
    }

    unsupported_serialize_methods! {
        Self::not_a_field_name =>
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 bytes none unit unit_struct
        newtype_variant seq tuple tuple_struct tuple_variant map r#struct struct_variant
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AdsTypeCache, Error};
    use tcads_core::AdsTypeInfo;

    fn byte_type() -> AdsTypeInfo {
        let mut entry = vec![0u8; 49];
        entry[0] = 49; // Length
        entry[4] = 1; // Version
        entry[16] = 1; // Size
        entry[24] = 17; // BYTE
        entry[28] = 1; // Flags: data type
        entry[32] = 4; // Length of the name
        entry[42..46].copy_from_slice(b"BYTE");
        AdsTypeInfo::try_from_slice(&entry, AdsStringEncoding::Windows1252)
            .unwrap()
            .0
    }

    /// Writes a map with these names over a struct or union with the fields `a` and `b`.
    fn write(names: &[&str], is_union: bool) -> crate::Result<[u8; 2]> {
        let byte = byte_type();
        let types = AdsTypeCache::new(8);
        let fields: Rc<[_]> = [
            ResolvedField::new(0, 1, &byte).with_name("a"),
            ResolvedField::new(if is_union { 0 } else { 1 }, 1, &byte).with_name("b"),
        ]
        .into();

        let mut output = [0; 2];
        let mut map = AdsMapSerializer::new("ST_Test", fields, &mut output, &types, is_union);
        for name in names {
            map.serialize_entry(name, &5u8)?;
        }
        map.end()?;
        Ok(output)
    }

    #[test]
    fn a_map_with_every_field_is_written_in_any_order() {
        assert_eq!(write(&["a", "b"], false).unwrap(), [5, 5]);
        assert_eq!(write(&["b", "a"], false).unwrap(), [5, 5]);
    }

    #[test]
    fn a_missing_field_is_an_error() {
        for (names, missing) in [(&["a"][..], "b"), (&["b"], "a"), (&[], "a")] {
            match write(names, false) {
                Err(Error::MissingField(field, _)) => assert_eq!(field, missing),
                other => panic!("expected MissingField, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_union_needs_only_one_field() {
        assert_eq!(write(&["b"], true).unwrap(), [5, 0]);
        assert!(matches!(write(&[], true), Err(Error::MissingField(..))));
    }

    #[test]
    fn an_unknown_field_is_an_error() {
        assert!(matches!(
            write(&["a", "b", "c"], false),
            Err(Error::UnknownField(..))
        ));
    }
}
