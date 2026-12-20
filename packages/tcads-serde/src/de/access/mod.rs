use crate::resolvers::ResolvedField;

pub mod array_access;
pub mod enum_access;
pub mod map_access;
pub mod struct_access;

pub use array_access::AdsArrayAccess;
pub use enum_access::AdsEnumAccess;
pub use map_access::AdsMapAccess;
pub use struct_access::AdsStructAccess;

pub type AdsRpcFieldAccess<'de, P> = AdsStructAccess<'de, P>;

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
