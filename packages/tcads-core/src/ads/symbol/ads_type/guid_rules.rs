//! The GUIDs of types.
//!
//! TwinCAT gives built-in types and strings a fixed GUID. The GUID of a pointer or reference follows
//! from its target, except for a pointer to a pointer in TwinCAT 3.1.4026.
//!
//! How TwinCAT makes the GUID of any other type is not known, so we make our own from the content of the
//! type. It stays the same until the type changes.

use super::super::Guid;
use super::model::{Attribute, TypeModel};

/// `0840a555-1bad-89a5-aa21-0d2629c1df41`, in the order of the wire.
const POINTER: [u8; 16] = [
    0x55, 0xa5, 0x40, 0x08, 0xad, 0x1b, 0xa5, 0x89, 0xaa, 0x21, 0x0d, 0x26, 0x29, 0xc1, 0xdf, 0x41,
];
/// `7edd398d-11ef-a65e-9754-46ef4082951f`, in the order of the wire.
const REFERENCE: [u8; 16] = [
    0x8d, 0x39, 0xdd, 0x7e, 0xef, 0x11, 0x5e, 0xa6, 0x97, 0x54, 0x46, 0xef, 0x40, 0x82, 0x95, 0x1f,
];

/// `18071995-0000-0000-0000-` and then the kind and the number.
const fn system(kind: u8, number: u32) -> Guid {
    let n = number.to_be_bytes();
    Guid::new([
        0x95, 0x19, 0x07, 0x18, 0, 0, 0, 0, 0, 0, 0, kind, n[0], n[1], n[2], n[3],
    ])
}

/// A type such as `INT`.
pub(crate) const fn built_in(number: u8) -> Guid {
    system(0, number as u32)
}

/// `STRING(length)`
pub(crate) const fn string(length: u32) -> Guid {
    system(1, length)
}

/// `WSTRING(length)`
pub(crate) const fn wide_string(length: u32) -> Guid {
    system(2, length)
}

pub(crate) fn pointer_to(target: &Guid) -> Guid {
    xor(&POINTER, target.as_bytes())
}

pub(crate) fn reference_to(target: &Guid) -> Guid {
    xor(&REFERENCE, target.as_bytes())
}

/// Changes the GUID of a pointer or reference to a pointer.
///
/// With XOR alone, `POINTER TO POINTER TO INT` has the GUID of `INT`. TwinCAT 3.1.4024 does that.
/// TwinCAT 3.1.4026 makes another GUID, but how is not known, so this is our own.
pub(crate) fn to_indirect(guid: &Guid) -> Guid {
    let mut hash = Fnv::new();
    hash.bytes(guid.as_bytes());
    hash.into_guid()
}

fn xor(a: &[u8; 16], b: &[u8; 16]) -> Guid {
    Guid::new(std::array::from_fn(|i| a[i] ^ b[i]))
}

/// Makes a GUID from the content of a type.
///
/// `inner` has the GUIDs of the types inside, without pointers, because they could lead back here.
pub(crate) fn from_content(model: &TypeModel, inner: &[Option<Guid>]) -> Guid {
    let mut hash = Fnv::new();
    hash.text(&model.name);
    hash.text(&model.type_name);
    hash.text(&model.comment);
    for number in [
        model.size,
        model.align,
        model.type_id.into(),
        model.flags.bits(),
    ] {
        hash.number(number.into());
    }
    hash.number(model.dimensions.len() as i128);
    for (first, length) in &model.dimensions {
        hash.number((*first).into());
        hash.number((*length).into());
    }
    hash.number(model.fields.len() as i128);
    for field in &model.fields {
        hash.text(&field.name);
        hash.text(&field.type_name);
        hash.text(&field.comment);
        for number in [field.offset, field.size, field.flags.bits()] {
            hash.number(number.into());
        }
        hash.attributes(&field.attributes);
    }
    hash.number(model.methods.len() as i128);
    for method in &model.methods {
        hash.text(&method.name);
        hash.text(&method.comment);
        hash.attributes(&method.attributes);
        hash.text(method.return_type.as_deref().unwrap_or_default());
        hash.number(method.params.len() as i128);
        for param in &method.params {
            hash.text(&param.name);
            hash.text(&param.type_name);
            hash.text(&param.comment);
            hash.attributes(&param.attributes);
            hash.number(param.direction.bits().into());
            hash.number(param.length_is.into());
        }
    }
    hash.attributes(&model.attributes);
    hash.number(model.values.len() as i128);
    for value in &model.values {
        hash.text(&value.name);
        hash.number(value.value);
        hash.text(&value.comment);
        hash.attributes(&value.attributes);
    }
    for guid in inner {
        hash.bytes(guid.as_ref().map_or(&[], |guid| guid.as_bytes()));
        hash.number(guid.is_some().into());
    }
    hash.into_guid()
}

/// FNV-1a with 128 bits. The hashers of the standard library can change between Rust versions.
struct Fnv(u128);

impl Fnv {
    fn new() -> Self {
        Self(0x6c62272e07bb014262b821756295c58d)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u128::from(*byte)).wrapping_mul(0x0000000001000000000000000000013b);
        }
    }

    fn number(&mut self, number: i128) {
        self.bytes(&number.to_le_bytes());
    }

    /// With the length, so that `"ab", "c"` and `"a", "bc"` are different.
    fn text(&mut self, text: &str) {
        self.number(text.len() as i128);
        self.bytes(text.as_bytes());
    }

    fn into_guid(self) -> Guid {
        // The version belongs to the third field, which is little-endian on the wire
        Guid::from_random_bytes(self.0.to_be_bytes()).swap_fields()
    }

    fn attributes(&mut self, attributes: &[Attribute]) {
        self.number(attributes.len() as i128);
        for (name, value) in attributes {
            self.text(name);
            self.text(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed(guid: Guid) -> String {
        guid.swap_fields().to_string()
    }

    #[test]
    fn known_guids() {
        let int = built_in(0x06);
        assert_eq!(printed(int.clone()), "18071995-0000-0000-0000-000000000006");
        assert_eq!(printed(string(80)), "18071995-0000-0000-0000-000100000050");
        assert_eq!(
            printed(wide_string(100_000)),
            "18071995-0000-0000-0000-0002000186a0"
        );
        assert_eq!(
            printed(pointer_to(&Guid::default())),
            "0840a555-1bad-89a5-aa21-0d2629c1df41"
        );
        assert_eq!(
            printed(reference_to(&Guid::default())),
            "7edd398d-11ef-a65e-9754-46ef4082951f"
        );
        assert_eq!(pointer_to(&pointer_to(&int)), int);
    }
}
