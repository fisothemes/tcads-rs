pub mod access;
pub mod deserializer;

pub use deserializer::{AdsDeserializer, AdsRpcDeserializer};

use crate::TypeProvider;
use crate::resolvers::ResolvedField;
use serde::de::DeserializeOwned;
use std::marker::PhantomData;
use std::rc::Rc;
use tcads_core::{AdsStringEncoding, AdsTypeInfo};

/// Deserializes a byte buffer into a Rust value, using the given PLC type metadata.
///
/// A `STRING` is read as Windows-1252, unless it is a field that the PLC code marks as UTF-8. See
/// [`from_bytes_with`] for other cases.
pub fn from_bytes<T, P>(data: &[u8], type_info: &AdsTypeInfo, provider: &P) -> crate::Result<T>
where
    T: DeserializeOwned,
    P: TypeProvider,
{
    from_bytes_with(data, type_info, provider, AdsStringEncoding::default())
}

/// Like [`from_bytes`], with the encoding of every `STRING` that has no mark of its own.
///
/// Fields of a struct that the PLC code marks as UTF-8 are always UTF-8. For a single `STRING`, or an
/// array of them, pass the encoding of the variable:
/// [`AdsSymbolInfo::string_encoding`](tcads_core::AdsSymbolInfo::string_encoding).
pub fn from_bytes_with<T, P>(
    data: &[u8],
    type_info: &AdsTypeInfo,
    provider: &P,
    encoding: AdsStringEncoding,
) -> crate::Result<T>
where
    T: DeserializeOwned,
    P: TypeProvider,
{
    let deserializer = AdsDeserializer::new(data, type_info, provider).with_encoding(encoding);
    T::deserialize(deserializer)
}

/// Deserializes the only output of a method. It is not wrapped in a tuple, unlike in
/// [`from_rpc_fields`].
pub fn from_rpc_field<'de, T, P>(
    data: &'de [u8],
    field: &ResolvedField<'de>,
    provider: &'de P,
) -> crate::Result<T>
where
    T: DeserializeOwned,
    P: TypeProvider,
{
    let input = access::field_input(field, data)?;
    let encoding = AdsStringEncoding::default();
    access::deserialize_field(PhantomData, field, input, provider, encoding)
}

/// Deserializes a byte buffer into a plain tuple (or `()`), positionally,
/// against a caller-supplied field list rather than a named PLC type.
pub fn from_rpc_fields<'de, T, P>(
    data: &'de [u8],
    fields: Rc<[ResolvedField<'de>]>,
    provider: &'de P,
) -> crate::Result<T>
where
    T: DeserializeOwned,
    P: TypeProvider,
{
    let deserializer = AdsRpcDeserializer::new(fields, data, provider);
    T::deserialize(deserializer)
}
