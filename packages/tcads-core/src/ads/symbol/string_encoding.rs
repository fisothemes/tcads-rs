use super::AdsAttribute;

/// How the text of a PLC `STRING` is stored. A `WSTRING` is always UTF-16.
///
/// A `STRING` is Windows-1252, unless its variable is marked as UTF-8 in the PLC code:
///
/// ```text
/// {attribute 'TcEncoding' := 'UTF-8'}
/// sName : STRING(80);
/// ```
///
/// The mark belongs to the variable, not to its type. Two variables of the same type can have
/// different encodings.
#[derive(
    serde::Serialize,
    serde::Deserialize,
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
)]
pub enum AdsStringEncoding {
    /// One byte for each character, for Western European languages.
    #[default]
    Windows1252,
    /// One to four bytes for each character, for all languages.
    Utf8,
}

impl AdsStringEncoding {
    /// The name of the attribute that marks a `STRING` as UTF-8.
    pub const ATTRIBUTE: &'static str = "TcEncoding";

    /// Returns the encoding that the attributes ask for, or `None` if they don't.
    pub fn from_attributes(attributes: &[AdsAttribute]) -> Option<Self> {
        attributes
            .iter()
            .find(|attribute| attribute.name().eq_ignore_ascii_case(Self::ATTRIBUTE))
            .filter(|attribute| attribute.value().eq_ignore_ascii_case("UTF-8"))
            .map(|_| Self::Utf8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_needs_the_attribute() {
        let encoding = |name, value| {
            let attributes = [
                AdsAttribute::new("unit", "m"),
                AdsAttribute::new(name, value),
            ];
            AdsStringEncoding::from_attributes(&attributes)
        };
        assert_eq!(
            encoding("TcEncoding", "UTF-8"),
            Some(AdsStringEncoding::Utf8)
        );
        assert_eq!(
            encoding("tcencoding", "utf-8"),
            Some(AdsStringEncoding::Utf8)
        );
        assert_eq!(encoding("TcEncoding", "other"), None);
        assert_eq!(encoding("other", "UTF-8"), None);
        assert_eq!(AdsStringEncoding::from_attributes(&[]), None);
    }
}
