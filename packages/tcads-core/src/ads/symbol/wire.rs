//! Reads and writes the parts that the entries of types and symbols have in common.
//!
//! The lengths in an entry come from another computer, so they can be wrong. Reading returns an error instead
//! of going past the end.

use super::error::AdsTypeInfoError;
use super::{AdsAttribute, AdsStringEncoding};

/// Text that is not valid UTF-8 is read as Windows-1252, so that one wrong comment does not make a type
/// unusable.
pub(crate) fn decode(bytes: &[u8], encoding: AdsStringEncoding) -> String {
    if encoding == AdsStringEncoding::Utf8
        && let Ok(text) = std::str::from_utf8(bytes)
    {
        return text.to_owned();
    }
    encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned()
}

/// Returns the entry at the start of `data`. Its first 4 bytes are its length.
pub(crate) fn entry(data: &[u8], min_length: usize) -> Result<&[u8], AdsTypeInfoError> {
    let length = match data.first_chunk() {
        Some(length) if data.len() >= min_length => u32::from_le_bytes(*length) as usize,
        _ => {
            return Err(AdsTypeInfoError::TooShort {
                expected: min_length,
                got: data.len(),
            });
        }
    };
    if length < min_length {
        return Err(AdsTypeInfoError::TooShort {
            expected: min_length,
            got: length,
        });
    }
    data.get(..length)
        .ok_or(AdsTypeInfoError::EntryLengthMismatch {
            expected: length,
            got: data.len(),
        })
}

/// Returns the next `length` bytes, and moves `pos` behind them.
pub(crate) fn take<'a>(
    entry: &'a [u8],
    pos: &mut usize,
    length: usize,
) -> Result<&'a [u8], AdsTypeInfoError> {
    let end = pos.saturating_add(length);
    let bytes = entry
        .get(*pos..end)
        .ok_or(AdsTypeInfoError::EntryLengthMismatch {
            expected: end,
            got: entry.len(),
        })?;
    *pos = end;
    Ok(bytes)
}

/// Reads a text with `length` bytes and the zero after it.
pub(crate) fn text(
    entry: &[u8],
    pos: &mut usize,
    length: usize,
    encoding: AdsStringEncoding,
) -> Result<String, AdsTypeInfoError> {
    let bytes = take(entry, pos, length + 1)?;
    Ok(decode(&bytes[..length], encoding))
}

/// Reads the number of items in a list.
pub(crate) fn count(entry: &[u8], pos: &mut usize) -> Result<usize, AdsTypeInfoError> {
    let bytes = take(entry, pos, 2)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]).into())
}

/// Reads `count` attributes, or fewer if the entry ends before.
pub(crate) fn attributes(
    entry: &[u8],
    pos: &mut usize,
    count: usize,
    encoding: AdsStringEncoding,
) -> Result<Vec<AdsAttribute>, AdsTypeInfoError> {
    let mut attributes = Vec::new();
    for _ in 0..count {
        let Some(rest) = entry.get(*pos..).filter(|rest| !rest.is_empty()) else {
            break;
        };
        let (attribute, length) = AdsAttribute::try_from_slice(rest, encoding)?;
        *pos += length;
        attributes.push(attribute);
    }
    Ok(attributes)
}

/// The bytes of a text, at most `max`, so that its length fits in front of it. A character that the
/// encoding does not have becomes `?`.
pub(crate) fn encode(text: &str, max: usize, encoding: AdsStringEncoding) -> Vec<u8> {
    let mut bytes = Vec::new();
    for character in text.chars() {
        let mut buffer = [0; 4];
        let utf8 = character.encode_utf8(&mut buffer);
        let character = match encoding {
            AdsStringEncoding::Utf8 => utf8.as_bytes().into(),
            AdsStringEncoding::Windows1252 => match encoding_rs::WINDOWS_1252.encode(utf8) {
                (bytes, _, false) => bytes,
                _ => b"?".as_slice().into(),
            },
        };
        if bytes.len() + character.len() > max {
            break;
        }
        bytes.extend_from_slice(&character);
    }
    bytes
}

/// The longest text whose length is stored in 2 bytes.
pub(crate) const LONG: usize = u16::MAX as usize;
/// The longest text whose length is stored in 1 byte.
pub(crate) const SHORT: usize = u8::MAX as usize;

/// Writes the lengths of the texts, 2 bytes each.
pub(crate) fn put_lengths(entry: &mut Vec<u8>, texts: &[Vec<u8>]) {
    for text in texts {
        entry.extend((text.len() as u16).to_le_bytes());
    }
}

/// Writes the texts with a zero after each of them.
pub(crate) fn put_texts(entry: &mut Vec<u8>, texts: &[Vec<u8>]) {
    for text in texts {
        entry.extend(text);
        entry.push(0);
    }
}

/// Writes the number of attributes and the attributes.
pub(crate) fn put_attributes(
    entry: &mut Vec<u8>,
    attributes: &[AdsAttribute],
    encoding: AdsStringEncoding,
) {
    entry.extend((attributes.len() as u16).to_le_bytes());
    for attribute in attributes {
        entry.extend(attribute.to_vec(encoding));
    }
}

/// Puts the length of an entry into its first 4 bytes.
pub(crate) fn put_entry_length(entry: &mut [u8]) {
    let length = entry.len() as u32;
    entry[..4].copy_from_slice(&length.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::ads::error::AdsDescribeError;

    struct Block;

    impl AdsMethods for Block {
        fn describe_methods(f: &mut AdsMethodsFormatter<'_>) {
            f.method("Add")
                .input::<i16>("a")
                .output_named("b", "STRING(5)")
                .returns::<i32>();
            f.method("Reset");
        }
    }

    /// Types and variables that have every part we can create.
    fn entries(target: AdsTypeTarget) -> Result<(AdsTypeSet, AdsSymbolSet), AdsDescribeError> {
        let mut types = AdsTypeSet::new(target);
        types.add_with("E_State", |f| {
            f.comment("Zustände");
            f.enumeration::<i16>()
                .attribute("strict", "")
                .value("Off", 0)
                .value_with("Hot", 1, |o| {
                    o.comment("über 90 °C").attribute("unit", "°C")
                })
                .finish()
        })?;
        types.add_with("FB_Oven", |f| {
            f.comment("Größe in °C");
            f.function_block()
                .attribute("maß", "µm")
                .field_named_with("state", "E_State", |o| {
                    o.comment("Öffnung").attribute("unit", "°C")
                })
                .field_named("list", "ARRAY [1..2,0..3] OF INT")
                .methods::<Block>()
                .finish()
        })?;
        let mut symbols = AdsSymbolSet::new();
        symbols.add_named(&mut types, "MAIN.oven", "FB_Oven")?;
        Ok((types, symbols))
    }

    const TARGETS: [AdsTypeTarget; 2] = [AdsTypeTarget::X64_4026, AdsTypeTarget::X86_4024];

    /// Whatever another computer sends, it must not crash the program.
    #[test]
    fn broken_entries_do_not_panic() {
        for target in TARGETS {
            let (types, symbols) = entries(target).unwrap();
            let encoding = target.encoding();
            for info in types.iter() {
                break_entry(&info.to_vec(encoding), |data| {
                    let _ = AdsTypeInfo::try_from_slice(data, encoding);
                });
            }
            let symbol = symbols.iter().next().unwrap();
            break_entry(&symbol.to_vec(encoding), |data| {
                let _ = AdsSymbolInfo::try_from_slice(data, encoding);
            });
        }
    }

    /// Changes each byte, and cuts the entry off at each byte.
    fn break_entry(entry: &[u8], parse: impl Fn(&[u8])) {
        for at in 0..entry.len() {
            let mut data = entry.to_vec();
            for value in [0, 1, entry[at] ^ 0x80, entry[at].wrapping_add(1), 0xff] {
                data[at] = value;
                parse(&data);
            }
            let mut short = entry[..at].to_vec();
            parse(&short);
            if let Some(length) = short.first_chunk_mut() {
                *length = (at as u32).to_le_bytes();
                parse(&short);
            }
        }
    }

    /// Nobody knows where the next entry starts, so the list has to end.
    #[test]
    fn a_wrong_length_ends_the_list() {
        for length in [0u32, 3, 29, u32::MAX] {
            let mut data = [0; 200];
            data[..4].copy_from_slice(&length.to_le_bytes());
            let utf8 = AdsStringEncoding::Utf8;
            let types: Vec<_> = AdsTypeInfoIterator::new(&data, utf8).take(5).collect();
            assert!(matches!(types[..], [Err(_)]), "{length}");
            let symbols: Vec<_> = AdsSymbolInfoIterator::new(&data, utf8).take(5).collect();
            assert!(matches!(symbols[..], [Err(_)]), "{length}");
        }
    }

    #[test]
    fn text_is_read_in_the_encoding_of_the_plc() {
        for target in TARGETS {
            let (types, _) = entries(target).unwrap();
            let bytes = types.to_vec();
            let infos: Vec<_> = AdsTypeInfoIterator::new(&bytes, target.encoding())
                .map(|info| info.unwrap())
                .collect();
            assert!(infos.iter().eq(types.iter()));

            let find = |name| infos.iter().find(|info| info.name() == name).unwrap();
            let oven = find("FB_Oven");
            assert_eq!(oven.comment(), "Größe in °C");
            let is_ours = |attribute: &&AdsAttribute| attribute.name() == "maß";
            let attribute = oven.attributes().iter().find(is_ours).unwrap();
            assert_eq!(attribute.value(), "µm");
            let state = &oven.field_infos()[0];
            assert_eq!(state.comment(), "Öffnung");
            assert_eq!(state.attributes()[0].value(), "°C");

            let hot = &find("E_State").enum_infos()[1];
            assert_eq!(hot.name(), "Hot");
            if target.build() == 4026 {
                assert_eq!(hot.comment(), "über 90 °C");
                assert_eq!(hot.attributes()[0].value(), "°C");
            }
        }
    }

    #[test]
    fn text_that_is_not_utf8_is_windows_1252() {
        let utf8 = AdsStringEncoding::Utf8;
        assert_eq!(super::decode(b"\xc2\xb0C", utf8), "°C");
        assert_eq!(super::decode(b"\xb0C", utf8), "°C");
    }

    #[test]
    fn text_that_does_not_fit() {
        let (utf8, w1252) = (AdsStringEncoding::Utf8, AdsStringEncoding::Windows1252);
        assert_eq!(super::encode("°C 温", 9, w1252), b"\xb0C ?");
        assert_eq!(super::encode("a°b", 3, utf8), "a°".as_bytes());
        assert_eq!(super::encode("a°b", 2, utf8), b"a", "not half a character");
        assert_eq!(super::encode("a°b", 2, w1252), b"a\xb0");
    }

    /// Sections that no PLC has sent us yet. The layout is from `Ads.h` of the TwinCAT SDK.
    #[test]
    fn rare_sections_come_back_unchanged() {
        let flags = AdsTypeFlags::COPY_MASK
            | AdsTypeFlags::REFACTOR_INFO
            | AdsTypeFlags::EXTENDED_FLAGS
            | AdsTypeFlags::DEREF_TYPE_ITEM
            | AdsTypeFlags::SOFTWARE_PROTECTION_LEVELS;
        let mut entry = vec![0; 42];
        entry[4] = 1;
        entry[16] = 2; // Size, and so the length of the copy mask
        entry[28..32].copy_from_slice(&flags.to_bytes());
        entry[32] = 1;
        entry.extend(b"T\0\0\0");
        entry.extend([0xff, 0x0f]); // Copy mask
        entry.extend(0x8000_0023u32.to_le_bytes()); // 0x23 times, and another one follows
        entry.extend(b"\x03\0Old\0");
        entry.extend(1u32.to_le_bytes());
        entry.extend(b"\x05\0Older\0");
        entry.extend(0x1234_5678u32.to_le_bytes()); // Extended flags
        entry.extend(1u16.to_le_bytes()); // Derefs
        entry.extend(1..=16);
        entry.extend(b"protection levels");
        super::put_entry_length(&mut entry);

        let encoding = AdsStringEncoding::Utf8;
        let (info, length) = AdsTypeInfo::try_from_slice(&entry, encoding).unwrap();
        assert_eq!(length, entry.len());
        let old = info.refactor_infos();
        assert_eq!(
            (old[0].refactor_count(), old[0].name()),
            (0x23, Some("Old"))
        );
        assert_eq!((old[1].refactor_count(), old[1].name()), (1, Some("Older")));
        assert_eq!(info.to_vec(encoding), entry);
    }
}
