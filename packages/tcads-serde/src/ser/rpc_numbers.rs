use super::access::{serialize_field, unsupported_serialize_methods};
use crate::resolvers::ResolvedField;
use crate::{TypeProvider, from_bytes};
use serde::ser::{
    Impossible, Serialize, SerializeSeq, SerializeStruct, SerializeTuple, SerializeTupleStruct,
    Serializer,
};
use tcads_core::AdsStringEncoding;

/// Takes the inputs of a method, and only keeps some of its numbers. See
/// [`rpc_numbers`](super::rpc_numbers).
pub struct RpcNumbers<'a, P: TypeProvider> {
    fields: &'a [ResolvedField<'a>],
    indices: &'a [usize],
    provider: &'a P,
    position: usize,
    found: Vec<(usize, u32)>,
}

impl<'a, P: TypeProvider> RpcNumbers<'a, P> {
    pub fn new(fields: &'a [ResolvedField<'a>], indices: &'a [usize], provider: &'a P) -> Self {
        Self {
            fields,
            indices,
            provider,
            position: 0,
            found: Vec::new(),
        }
    }

    pub fn next<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), crate::Error> {
        let position = self.position;
        self.position += 1;
        if !self.indices.contains(&position) {
            return Ok(());
        }

        // Too many values are reported when all inputs are serialized.
        if let Some(field) = self.fields.get(position) {
            let field = ResolvedField::new(0, field.size(), field.type_info());
            let mut bytes = vec![0; field.size() as usize];
            let encoding = AdsStringEncoding::default();
            serialize_field(value, &field, &mut bytes, self.provider, encoding)?;
            let number = from_bytes(&bytes, field.type_info(), self.provider)?;
            self.found.push((position, number));
        }
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<u32>, crate::Error> {
        let number = |index: &usize| {
            let found = self.found.iter().find(|(position, _)| position == index);
            found
                .map(|(_, number)| *number)
                .ok_or(crate::Error::ShapeMismatch {
                    expected: self.position,
                    got: self.fields.len(),
                })
        };
        self.indices.iter().map(number).collect()
    }

    fn not_supported() -> crate::Error {
        crate::Error::InvalidRpcShape {
            got: "a scalar, map, or named-struct value".into(),
        }
    }
}

impl<P: TypeProvider> SerializeSeq for RpcNumbers<'_, P> {
    type Ok = Vec<u32>;
    type Error = crate::Error;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.next(value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.finish()
    }
}

impl<P: TypeProvider> SerializeTuple for RpcNumbers<'_, P> {
    type Ok = Vec<u32>;
    type Error = crate::Error;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.next(value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.finish()
    }
}

impl<P: TypeProvider> SerializeTupleStruct for RpcNumbers<'_, P> {
    type Ok = Vec<u32>;
    type Error = crate::Error;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.next(value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.finish()
    }
}

impl<P: TypeProvider> SerializeStruct for RpcNumbers<'_, P> {
    type Ok = Vec<u32>;
    type Error = crate::Error;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.next(value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.finish()
    }
}

impl<P: TypeProvider> Serializer for RpcNumbers<'_, P> {
    type Ok = Vec<u32>;
    type Error = crate::Error;

    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Impossible<Vec<u32>, crate::Error>;
    type SerializeMap = Impossible<Vec<u32>, crate::Error>;
    type SerializeStruct = Self;
    type SerializeStructVariant = Impossible<Vec<u32>, crate::Error>;

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        self.finish()
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        Err(Self::not_supported())
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Ok(self)
    }

    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Ok(self)
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Ok(self)
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(self)
    }

    unsupported_serialize_methods! {
        Self::not_supported =>
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str bytes none some
        unit_struct unit_variant newtype_variant tuple_variant map struct_variant
    }
}
