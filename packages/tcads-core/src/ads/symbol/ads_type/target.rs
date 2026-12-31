use super::super::AdsStringEncoding;
use crate::ads::error::AdsDescribeError;

/// The PLC that types are made for.
///
/// The same type looks different on different PLCs. A pointer has 4 or 8 bytes, and TwinCAT 3.1.4026
/// adds information that version 4024 does not know.
///
/// # Example
///
/// ```
/// use tcads_core::{AdsStringEncoding, AdsTypeTarget};
///
/// let target = AdsTypeTarget::X64_4026.with_encoding(AdsStringEncoding::Windows1252);
/// assert_eq!(target.pointer_size(), 8);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsTypeTarget {
    pointer_size: u8,
    build: u32,
    encoding: AdsStringEncoding,
}

impl AdsTypeTarget {
    /// TwinCAT 3.1.4026 on a 64-bit computer.
    pub const X64_4026: Self = Self::new(8, 4026, AdsStringEncoding::Utf8);
    /// TwinCAT 3.1.4026 on a 32-bit computer. Not compared with a real PLC yet.
    pub const X86_4026: Self = Self::new(4, 4026, AdsStringEncoding::Utf8);
    /// TwinCAT 3.1.4024 on a 64-bit computer. Not compared with a real PLC yet.
    pub const X64_4024: Self = Self::new(8, 4024, AdsStringEncoding::Windows1252);
    /// TwinCAT 3.1.4024 on a 32-bit computer, such as one with Windows CE.
    pub const X86_4024: Self = Self::new(4, 4024, AdsStringEncoding::Windows1252);

    const fn new(pointer_size: u8, build: u32, encoding: AdsStringEncoding) -> Self {
        Self {
            pointer_size,
            build,
            encoding,
        }
    }

    /// Changes how names, comments and attributes are stored.
    ///
    /// This does not change the values of `STRING` variables.
    pub const fn with_encoding(mut self, encoding: AdsStringEncoding) -> Self {
        self.encoding = encoding;
        self
    }

    /// The size of a pointer in bytes, 4 or 8.
    pub const fn pointer_size(&self) -> u8 {
        self.pointer_size
    }

    /// The last part of the TwinCAT version, 4024 or 4026.
    pub const fn build(&self) -> u32 {
        self.build
    }

    /// How names, comments and attributes are stored.
    pub const fn encoding(&self) -> AdsStringEncoding {
        self.encoding
    }

    pub(crate) const fn is_4026(&self) -> bool {
        self.build >= 4026
    }

    /// The number of the code page, as the upload info has it.
    pub(crate) const fn code_page(&self) -> u32 {
        match self.encoding {
            AdsStringEncoding::Utf8 => 65001,
            AdsStringEncoding::Windows1252 => 1252,
        }
    }

    /// Returns the text if the PLC can store it in `max` bytes.
    pub(crate) fn text(&self, text: &str, max: usize) -> Result<String, AdsDescribeError> {
        let length = match self.encoding {
            AdsStringEncoding::Utf8 => Some(text.len()),
            AdsStringEncoding::Windows1252 => {
                let (bytes, _, is_wrong) = encoding_rs::WINDOWS_1252.encode(text);
                (!is_wrong).then_some(bytes.len())
            }
        };
        match length {
            Some(got) if got > max => Err(AdsDescribeError::TooLong { max, got }),
            Some(_) if !text.contains('\0') => Ok(text.into()),
            _ => Err(AdsDescribeError::InvalidText { text: text.into() }),
        }
    }
}
