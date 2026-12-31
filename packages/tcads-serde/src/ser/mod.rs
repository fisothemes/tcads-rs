pub mod access;
pub mod serializer;

pub use serializer::{AdsRpcSerializer, AdsSerializer};

use crate::TypeProvider;
use crate::resolvers::ResolvedField;
use serde::Serialize;
use std::rc::Rc;
use tcads_core::{AdsStringEncoding, AdsTypeInfo};

/// Serializes a Rust value into a byte buffer, using the given PLC type metadata.
///
/// A `STRING` is written as Windows-1252, unless it is a field that the PLC code marks as UTF-8. See
/// [`to_bytes_with`] for other cases.
///
/// # Note
///
/// `buf` must be exactly [`type_info.size()`](AdsTypeInfo::size) bytes.
pub fn to_bytes<P>(
    value: impl Serialize,
    buf: &mut [u8],
    type_info: &AdsTypeInfo,
    provider: &P,
) -> crate::Result<()>
where
    P: TypeProvider,
{
    to_bytes_with(
        value,
        buf,
        type_info,
        provider,
        AdsStringEncoding::default(),
    )
}

/// Like [`to_bytes`], with the encoding of every `STRING` that has no mark of its own.
///
/// Fields of a struct that the PLC code marks as UTF-8 are always UTF-8. For a single `STRING`, or an
/// array of them, pass the encoding of the variable:
/// [`AdsSymbolInfo::string_encoding`](tcads_core::AdsSymbolInfo::string_encoding).
pub fn to_bytes_with<P>(
    value: impl Serialize,
    buf: &mut [u8],
    type_info: &AdsTypeInfo,
    provider: &P,
    encoding: AdsStringEncoding,
) -> crate::Result<()>
where
    P: TypeProvider,
{
    let serializer = AdsSerializer::new(buf, type_info, provider).with_encoding(encoding);
    value.serialize(serializer)?;
    Ok(())
}

/// Serializes a Rust value into a byte vector, using the given PLC type metadata.
pub fn to_vec<P>(
    value: impl Serialize,
    type_info: &AdsTypeInfo,
    provider: &P,
) -> crate::Result<Vec<u8>>
where
    P: TypeProvider,
{
    let mut buf = vec![0u8; type_info.size() as usize];
    to_bytes(value, &mut buf, type_info, provider)?;
    Ok(buf)
}

/// Serializes a plain tuple (or `()`) into a byte buffer, positionally,
/// against a caller-supplied field list rather than a named PLC type.
///
/// # Note
///
/// `buf` must be exactly the sum of every field's size.
pub fn to_rpc_fields<'ser, P>(
    value: impl Serialize,
    buf: &'ser mut [u8],
    fields: Rc<[ResolvedField<'ser>]>,
    provider: &'ser P,
) -> crate::Result<()>
where
    P: TypeProvider,
{
    let serializer = AdsRpcSerializer::new(fields, buf, provider);
    value.serialize(serializer)?;
    Ok(())
}
