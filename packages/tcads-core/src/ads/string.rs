use super::error::AdsStringError;
use encoding_rs::WINDOWS_1252;
use std::borrow::Cow;
use std::fmt;
use std::ops::{Index, IndexMut};
use std::str::FromStr;

/// A fixed-length ADS string.
///
/// Maps to `STRING(K)` in the PLC, where `N = K + 1`.
/// The generic parameter `N` represents the **total byte size** of the buffer,
/// including the null terminator.
///
/// # Representation
/// * PLC: `STRING(80)` (holds 80 chars + 1 null)
/// * Rust: `AdsString<81>`
///
/// # Encoding
/// Handles conversion between Rust `UTF-8` and `PLC Windows-1252 (CP1252)` automatically.
///
/// # Example
///
/// ```rust
/// # use tcads_core::ads::AdsString;
/// let mut s = AdsString::<81>::try_from("Hello")?;
/// s.push_str(", world")?;
/// assert_eq!(s.as_str(), "Hello, world");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AdsString<const N: usize>([u8; N]);

impl<const N: usize> AdsString<N> {
    /// Creates a new empty string (all zeros).
    pub const fn new() -> Self {
        Self([0; N])
    }

    /// Returns the raw byte array (Windows-1252 encoded).
    ///
    /// Prefer [`as_bytes_until_nul`](Self::as_bytes_until_nul) for the logical string content.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Returns the bytes up to (but not including) the first null terminator.
    ///
    /// This represents the actual string content as stored in the buffer.
    pub fn as_bytes_until_nul(&self) -> &[u8] {
        let end = self.0.iter().position(|&b| b == 0).unwrap_or(N);
        &self.0[..end]
    }

    /// Returns an iterator over the `CP1252`-encoded bytes of the string content,
    /// excluding the null terminator.
    pub fn bytes(&self) -> std::slice::Iter<'_, u8> {
        self.as_bytes_until_nul().iter()
    }

    /// Decodes the string content into a Rust UTF-8 string (lossy).
    ///
    /// This handles the CP1252 -> UTF-8 conversion.
    /// Returns `Cow::Borrowed` if the content is ASCII, or `Cow::Owned` if decoding was required
    pub fn as_str(&self) -> Cow<'_, str> {
        let (cow, _, _) = WINDOWS_1252.decode(self.as_bytes_until_nul());
        cow
    }

    /// Returns the length of the string (excluding null terminator).
    pub fn len(&self) -> usize {
        self.as_bytes_until_nul().len()
    }

    /// Returns `true` if the string is empty (contains no characters).
    pub fn is_empty(&self) -> bool {
        self.0[0] == 0
    }

    /// Returns the maximum number of characters the buffer can hold.
    ///
    /// This is `N - 1`, reserving one byte for the null terminator.
    /// A `STRING(80)` PLC type corresponds to a capacity of `80`.
    pub const fn capacity(&self) -> usize {
        N.saturating_sub(1)
    }

    /// Appends a string slice to the end of this string.
    ///
    /// Returns an error if the string exceeds the capacity or contains invalid characters.
    pub fn push_str(&mut self, s: &str) -> Result<(), AdsStringError> {
        let (encoded, _, has_errors) = WINDOWS_1252.encode(s);
        if has_errors {
            return Err(AdsStringError::EncodingError);
        }

        let current_len = self.len();
        let available = self.capacity() - current_len;

        if encoded.len() > available {
            return Err(AdsStringError::TooLong {
                expected: available,
                got: encoded.len(),
            });
        }

        self.0[current_len..current_len + encoded.len()].copy_from_slice(&encoded);
        self.0[current_len + encoded.len()] = 0;

        Ok(())
    }

    /// Appends a single character to the end of this string.
    ///
    /// Errors for the same reason as [`push_str`](Self::push_str).
    pub fn push(&mut self, c: char) -> Result<(), AdsStringError> {
        let mut buf = [0u8; 4];
        self.push_str(c.encode_utf8(&mut buf))
    }

    /// Shortens the string to `new_len` bytes.
    ///
    /// If `new_len` is greater than or equal to the current length, this is a no-op.
    ///
    /// # Note
    ///
    /// `new_len` is a **byte offset**, not a character index. Truncating in the middle
    /// of a multi-byte CP1252 sequence is safe (no heap allocation), but the resulting
    /// string may end mid-character when decoded.
    pub fn truncate(&mut self, new_len: usize) {
        if new_len < self.len() {
            self.0[new_len] = 0;
        }
    }

    /// Clears the string (sets length to 0).
    pub fn clear(&mut self) {
        self.0[0] = 0;
    }
}

impl<const N: usize> Index<usize> for AdsString<N> {
    type Output = u8;

    fn index(&self, index: usize) -> &Self::Output {
        &self.0[index]
    }
}

impl<const N: usize> IndexMut<usize> for AdsString<N> {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        &mut self.0[index]
    }
}

impl<'a, const N: usize> IntoIterator for &'a AdsString<N> {
    type Item = &'a u8;
    type IntoIter = std::slice::Iter<'a, u8>;

    fn into_iter(self) -> Self::IntoIter {
        self.bytes()
    }
}

impl<const N: usize> fmt::Write for AdsString<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s).map_err(|_| fmt::Error)
    }
}

impl<const N: usize> From<[u8; N]> for AdsString<N> {
    fn from(bytes: [u8; N]) -> Self {
        Self(bytes)
    }
}

impl<const N: usize> From<&[u8; N]> for AdsString<N> {
    fn from(bytes: &[u8; N]) -> Self {
        Self(*bytes)
    }
}

impl<const N: usize> From<&[u8]> for AdsString<N> {
    fn from(bytes: &[u8]) -> Self {
        let mut buf = [0u8; N];

        if N == 0 {
            return Self(buf);
        }

        let len = bytes.len().min(N - 1);
        buf[..len].copy_from_slice(&bytes[..len]);
        buf[len] = 0;

        Self(buf)
    }
}

impl<const N: usize> FromStr for AdsString<N> {
    type Err = AdsStringError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (encoded_bytes, _, has_errors) = WINDOWS_1252.encode(value);

        if has_errors {
            return Err(AdsStringError::EncodingError);
        }

        if encoded_bytes.len() >= N {
            return Err(AdsStringError::TooLong {
                expected: N.saturating_sub(1),
                got: encoded_bytes.len(),
            });
        }

        let mut buf = [0u8; N];
        buf[..encoded_bytes.len()].copy_from_slice(&encoded_bytes);

        Ok(Self(buf))
    }
}

impl<const N: usize> TryFrom<&str> for AdsString<N> {
    type Error = AdsStringError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl<const N: usize> AsRef<[u8]> for AdsString<N> {
    fn as_ref(&self) -> &[u8] {
        self.as_bytes_until_nul()
    }
}

impl<const N: usize> PartialEq<str> for AdsString<N> {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl<const N: usize> PartialEq<&str> for AdsString<N> {
    fn eq(&self, other: &&str) -> bool {
        self.as_str().as_ref() == *other
    }
}

impl<const N: usize> fmt::Display for AdsString<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_str())
    }
}

impl<const N: usize> fmt::Debug for AdsString<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_str())
    }
}

impl<const N: usize> Default for AdsString<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> serde::Serialize for AdsString<N> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.as_str())
    }
}

impl<'de, const N: usize> serde::Deserialize<'de> for AdsString<N> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        AdsString::try_from(s.as_str()).map_err(serde::de::Error::custom)
    }
}

/// Decodes the text before the first null, or all of `data` if there is none.
///
/// Text that is not valid UTF-8 is read as Windows-1252, the encoding TwinCAT uses otherwise.
pub(crate) fn c_string(data: &[u8]) -> String {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    let data = &data[..end];
    match std::str::from_utf8(data) {
        Ok(text) => text.to_owned(),
        Err(_) => WINDOWS_1252.decode(data).0.into_owned(),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use std::fmt::Write;

    #[test]
    fn c_string_stops_at_null_and_falls_back_to_windows_1252() {
        assert_eq!(c_string(b"abc\0def"), "abc");
        assert_eq!(c_string(b"abc"), "abc");
        assert_eq!(c_string("gr\u{fc}n\0".as_bytes()), "gr\u{fc}n");
        assert_eq!(c_string(b"gr\xFCn\0"), "gr\u{fc}n");
    }

    #[test]
    fn test_encoding_roundtrip() {
        // "€" is 0x80 in CP1252, but 3 bytes in UTF-8
        let input = "Cost: 5€";
        let s: AdsString<20> = AdsString::try_from(input).expect("Should fit");
        assert_eq!(
            input.parse::<AdsString<20>>().unwrap().as_bytes(),
            s.as_bytes()
        );

        assert_eq!(s.as_str(), input);

        // Verify internal storage is CP1252 (0x80) not UTF-8
        let bytes = s.as_bytes_until_nul();
        assert!(bytes.contains(&0x80));
    }

    #[test]
    fn test_length_limit() {
        // AdsString<5> can hold 4 chars + 1 null
        let s: Result<AdsString<5>, _> = AdsString::try_from("1234");
        assert!(s.is_ok());

        let s: Result<AdsString<5>, _> = AdsString::try_from("12345");
        assert!(matches!(s, Err(AdsStringError::TooLong { .. })));
    }

    #[test]
    fn test_push_and_capacity() {
        let mut s: AdsString<10> = AdsString::new(); // Max 9 chars

        s.push_str("Hello").unwrap();
        assert_eq!(s.len(), 5);
        assert_eq!(s.as_str(), "Hello");

        s.push('!').unwrap();
        assert_eq!(s.as_str(), "Hello!");

        // Try to overflow
        let err = s.push_str("1234"); // 6 + 4 = 10 (Too big, needs 11 bytes for null)
        assert!(err.is_err());
    }

    #[test]
    fn test_indexing() {
        let mut s: AdsString<10> = AdsString::try_from("ABC").unwrap();
        assert_eq!(s[0], 65); // 'A'

        s[0] = 66; // 'B'
        assert_eq!(s.as_str(), "BBC");
    }

    #[test]
    fn test_format_macro() {
        let mut s: AdsString<20> = AdsString::new();
        write!(s, "Val: {}", 42).unwrap();
        assert_eq!(s.as_str(), "Val: 42");
    }

    #[test]
    fn test_iteration() {
        let s: AdsString<10> = AdsString::try_from("Hi").unwrap();
        let bytes: Vec<u8> = s.bytes().cloned().collect();
        assert_eq!(bytes, vec![b'H', b'i']);
    }
}
