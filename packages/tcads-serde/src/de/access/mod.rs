use crate::TypeProvider;
use crate::de::AdsDeserializer;
use crate::resolvers::ResolvedField;
use serde::de::DeserializeSeed;
use tcads_core::AdsStringEncoding;

pub mod array_access;
pub mod enum_access;
pub mod map_access;
pub mod struct_access;

pub use array_access::AdsArrayAccess;
pub use enum_access::AdsEnumAccess;
pub use map_access::AdsMapAccess;
pub use struct_access::AdsStructAccess;

pub type AdsRpcFieldAccess<'de, P> = AdsStructAccess<'de, P>;

/// Decodes a field from its own bytes, see [`field_input`]. `encoding` is for every `STRING` without a
/// mark.
pub(crate) fn deserialize_field<'de, S, P>(
    seed: S,
    field: &ResolvedField<'de>,
    input: &'de [u8],
    provider: &'de P,
    encoding: AdsStringEncoding,
) -> Result<S::Value, crate::Error>
where
    S: DeserializeSeed<'de>,
    P: TypeProvider,
{
    let encoding = field.encoding().unwrap_or(encoding);
    match field.dimensions() {
        Some(dimensions) => seed.deserialize(
            AdsArrayAccess::with_element_type(dimensions, field.type_info(), input, provider)?
                .with_encoding(encoding),
        ),
        None => seed.deserialize(
            AdsDeserializer::new(input, field.type_info(), provider).with_encoding(encoding),
        ),
    }
}

/// Returns the bytes a struct field's value is decoded from.
///
/// For a packed `BIT` member that is a single `0` or `1` byte taken from its bit, so it
/// decodes exactly like a `BOOL`. Static slices are used because the result must live as
/// long as `input`.
pub fn field_input<'de>(
    field: &ResolvedField<'_>,
    input: &'de [u8],
) -> Result<&'de [u8], crate::Error> {
    let start = field.offset() as usize;
    let end = start + field.size() as usize;
    let bytes = input.get(start..end).ok_or(crate::Error::SizeMismatch {
        expected: end,
        got: input.len(),
    })?;

    Ok(match field.bit() {
        Some(bit) if (bytes[0] >> bit) & 1 == 1 => &[1],
        Some(_) => &[0],
        None => bytes,
    })
}
