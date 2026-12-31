use crate::TypeProvider;
use crate::resolvers::ResolvedField;
use serde::ser::{SerializeSeq, SerializeStruct, SerializeTuple, SerializeTupleStruct};
use std::rc::Rc;
use tcads_core::AdsStringEncoding;

/// Writes struct fields in declaration order rather than by name.
///
/// Takes pre-[`resolved`](ResolvedField) fields rather than raw `AdsFieldInfo`
/// plus a [`TypeProvider`] to look them up: resolution already happened once,
/// either fresh for a one-off struct encode or hoisted out of the loop by
/// [`AdsArraySerializer`](super::array_serializer::AdsArraySerializer) for a
/// repeated element type. This type never touches the `TypeProvider` itself.
///
/// Held as `Rc<[ResolvedField]>` rather than a borrowed slice for the same
/// reason as [`AdsStructAccess`](crate::de::access::AdsStructAccess) on the
/// deserialize side: when reused across array elements, the fields are owned
/// by `AdsArraySerializer`, which doesn't live as long as the output buffer's
/// own lifetime, an `Rc` clone (a refcount bump) sidesteps that.
pub struct AdsStructSerializer<'ser, P: TypeProvider> {
    fields: Rc<[ResolvedField<'ser>]>,
    index: usize,
    output: &'ser mut [u8],
    provider: &'ser P,
    encoding: AdsStringEncoding,
}

impl<'ser, P: TypeProvider> AdsStructSerializer<'ser, P> {
    /// Sets the encoding of every `STRING` that has no mark of its own.
    pub fn with_encoding(self, encoding: AdsStringEncoding) -> Self {
        Self { encoding, ..self }
    }

    /// Creates a new instance of the [`AdsStructSerializer`] over already-resolved fields.
    pub fn new(
        fields: Rc<[ResolvedField<'ser>]>,
        output: &'ser mut [u8],
        provider: &'ser P,
    ) -> Self {
        Self {
            fields,
            index: 0,
            output,
            provider,
            encoding: AdsStringEncoding::default(),
        }
    }

    fn serialize_next<T>(&mut self, value: &T) -> Result<(), crate::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        let field = self
            .fields
            .get(self.index)
            .cloned()
            .ok_or_else(|| crate::Error::Custom("too many fields for this PLC type".into()))?;
        self.index += 1;

        super::serialize_field(value, &field, self.output, self.provider, self.encoding)
    }
}

impl<'ser, P: TypeProvider> SerializeTuple for AdsStructSerializer<'ser, P> {
    type Ok = ();
    type Error = crate::Error;

    fn serialize_element<T>(&mut self, value: &T) -> Result<(), Self::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        self.serialize_next(value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(())
    }
}

impl<'ser, P: TypeProvider> SerializeTupleStruct for AdsStructSerializer<'ser, P> {
    type Ok = ();
    type Error = crate::Error;

    fn serialize_field<T>(&mut self, value: &T) -> Result<(), Self::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        self.serialize_next(value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(())
    }
}

impl<'ser, P: TypeProvider> SerializeStruct for AdsStructSerializer<'ser, P> {
    type Ok = ();
    type Error = crate::Error;

    fn serialize_field<T>(&mut self, _key: &'static str, value: &T) -> Result<(), Self::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        self.serialize_next(value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(())
    }
}

impl<'ser, P: TypeProvider> SerializeSeq for AdsStructSerializer<'ser, P> {
    type Ok = ();
    type Error = crate::Error;

    fn serialize_element<T>(&mut self, value: &T) -> Result<(), Self::Error>
    where
        T: ?Sized + serde::Serialize,
    {
        self.serialize_next(value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(())
    }
}
