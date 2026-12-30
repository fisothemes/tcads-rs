use super::error::GuidParseError;
use std::fmt;
use std::str::FromStr;

/// A 16-byte Globally Unique Identifier (GUID) as used in TwinCAT ADS type info entries.
///
/// Present in [`AdsTypeInfo`](super::AdsTypeInfo) when
/// [`AdsTypeFlags::TYPE_GUID`](super::AdsTypeFlags::TYPE_GUID) is set.
/// The bytes are stored in the order they appear on the wire without any field
/// decomposition. TwinCAT treats GUIDs as opaque identifiers for type versioning.
///
/// # Wire Format
///
/// | Offset | Size | Field   | Description              |
/// |--------|------|---------|--------------------------|
/// | 0      | 16   | `bytes` | Raw GUID bytes, as-is    |
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(transparent)]
pub struct Guid([u8; 16]);

impl Guid {
    pub const LENGTH: usize = 16;

    /// Creates a new instance of the [`Guid`]()
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Creates a new GUID from 16 random bytes, as RFC 4122 describes for version 4.
    ///
    /// This crate has no source of random numbers, so that it works everywhere, including wasm.
    /// Use one that suits your program, such as the `getrandom` or `rand` crate. The same bytes
    /// always give the same GUID.
    ///
    /// 6 of the 128 bits are replaced, because they say which kind of GUID it is.
    ///
    /// # Example
    ///
    /// ```
    /// use tcads_core::Guid;
    ///
    /// let random_bytes = [0xFF; 16]; // For example from `rand::random()`
    /// let guid = Guid::from_random_bytes(random_bytes);
    /// assert_eq!(guid.to_string(), "ffffffff-ffff-4fff-bfff-ffffffffffff");
    /// ```
    pub const fn from_random_bytes(mut bytes: [u8; 16]) -> Self {
        bytes[6] = (bytes[6] & 0x0F) | 0x40; // Version 4
        bytes[8] = (bytes[8] & 0x3F) | 0x80; // Variant of RFC 4122
        Self(bytes)
    }

    /// Returns the inner byte array.
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// Consumes the `Guid` and returns the inner byte array.
    pub const fn into_bytes(self) -> [u8; 16] {
        self.0
    }

    /// Parses from a slice.
    pub fn try_from_slice(slice: &[u8]) -> Result<Self, GuidParseError> {
        Guid::try_from(slice)
    }

    /// Converts between the order GUIDs are usually printed in and the order Windows stores them in.
    ///
    /// Windows stores the first three fields (4, 2, and 2 bytes) in little-endian. A [`Guid`] keeps
    /// its bytes as they are, so a GUID that was parsed from text has to be converted before it is
    /// sent to a service that works with Windows GUIDs, such as the license server. Converting twice
    /// gives the original.
    pub const fn swap_fields(self) -> Self {
        let b = self.0;
        Self([
            b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13],
            b[14], b[15],
        ])
    }

    /// Returns `true` if the GUID is all zeros.
    pub fn is_nil(&self) -> bool {
        self.0 == [0u8; 16]
    }
}

impl AsRef<[u8]> for Guid {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl From<[u8; 16]> for Guid {
    fn from(bytes: [u8; 16]) -> Self {
        Self::new(bytes)
    }
}

impl From<Guid> for [u8; 16] {
    fn from(guid: Guid) -> Self {
        guid.into_bytes()
    }
}

impl TryFrom<&[u8]> for Guid {
    type Error = GuidParseError;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if bytes.len() != Self::LENGTH {
            return Err(GuidParseError::InvalidLength(bytes.len()));
        }
        let mut guid = [0u8; 16];
        guid.copy_from_slice(bytes);
        Ok(Self::new(guid))
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Guid({})", self)
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, &b) in self.0.iter().enumerate() {
            if i == 4 || i == 6 || i == 8 || i == 10 {
                write!(f, "-")?;
            }
            write!(f, "{:02x}", b)?;
        }
        Ok(())
    }
}

impl FromStr for Guid {
    type Err = GuidParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim().replace('-', "");

        if s.len() != 32 {
            return Err(GuidParseError::InvalidLength(s.len()));
        }

        let mut bytes = [0u8; 16];
        for (i, chunk) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            let byte = u8::from_str_radix(
                std::str::from_utf8(chunk).map_err(|_| GuidParseError::InvalidHex)?,
                16,
            )
            .map_err(|_| GuidParseError::InvalidHex)?;
            bytes[i] = byte;
        }
        Ok(Guid::new(bytes))
    }
}

impl serde::Serialize for Guid {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        if serializer.is_human_readable() {
            serializer.serialize_str(&self.to_string())
        } else {
            self.0.serialize(serializer)
        }
    }
}

impl<'de> serde::Deserialize<'de> for Guid {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        if deserializer.is_human_readable() {
            let s = String::deserialize(deserializer)?;
            Ok(Guid::from_str(&s).map_err(serde::de::Error::custom)?)
        } else {
            let bytes = <[u8; 16]>::deserialize(deserializer)?;
            Ok(Guid::new(bytes))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_BYTES: [u8; 16] = [
        0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE,
        0xF0,
    ];

    #[test]
    fn test_from_into_array() {
        let guid: Guid = TEST_BYTES.into();
        let bytes: [u8; 16] = guid.into();
        assert_eq!(bytes, TEST_BYTES);
    }

    #[test]
    fn test_from_random_bytes_only_sets_version_and_variant() {
        for byte in [0x00, 0x5A, 0xFF] {
            let guid = Guid::from_random_bytes([byte; 16]);
            let bytes = guid.as_bytes();

            assert_eq!(bytes[6], 0x40 | (byte & 0x0F));
            assert_eq!(bytes[8], 0x80 | (byte & 0x3F));
            for i in (0..16).filter(|i| ![6, 8].contains(i)) {
                assert_eq!(bytes[i], byte);
            }
        }
    }

    #[test]
    fn test_swap_fields() {
        let guid: Guid = "01234567-89AB-CDEF-1122-334455667788".parse().unwrap();
        let swapped = guid.clone().swap_fields();
        assert_eq!(
            swapped.as_bytes(),
            &[
                0x67, 0x45, 0x23, 0x01, 0xAB, 0x89, 0xEF, 0xCD, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66,
                0x77, 0x88
            ]
        );
        assert_eq!(swapped.swap_fields(), guid);
    }

    #[test]
    fn test_display_and_debug() {
        let guid = Guid::new(TEST_BYTES);
        let expected = "12345678-9abc-def0-1234-56789abcdef0";

        assert_eq!(format!("{}", guid), expected);
        assert_eq!(format!("{:?}", guid), format!("Guid({})", expected));
    }

    #[test]
    fn test_from_str_success() {
        let expected = Guid::new(TEST_BYTES);

        // Standard format with hyphens
        assert_eq!(
            "12345678-9abc-def0-1234-56789abcdef0"
                .parse::<Guid>()
                .unwrap(),
            expected
        );

        // Without hyphens
        assert_eq!(
            "123456789abcdef0123456789abcdef0".parse::<Guid>().unwrap(),
            expected
        );

        // Mixed case + whitespace
        assert_eq!(
            "  12345678-9ABC-DEF0-1234-56789ABCDEF0  "
                .parse::<Guid>()
                .unwrap(),
            expected
        );
    }

    #[test]
    fn test_serde_json_roundtrip() {
        let original = Guid::new(TEST_BYTES);
        let json = serde_json::to_string(&original).unwrap();

        assert_eq!(json, "\"12345678-9abc-def0-1234-56789abcdef0\"");

        let deserialized: Guid = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized, original);
    }
}
