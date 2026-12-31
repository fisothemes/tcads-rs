use std::net::Ipv4Addr;
use tcads_core::{
    AdsError, AdsFileFlags, AdsFilePathType, AdsIpAddressInfo, AdsReturnCode, AdsRouteFlags,
    AdsRouteInfo, AdsState, AdsTransportType, AmsNetId, IndexOffset, WinRegistryValueType,
};

/// The buffer size for reading a name.
///
/// The names of registry subkeys are reported as not found if the buffer is as large as 64 KiB.
pub const MAX_STRING_LEN: u32 = 1024;

/// The buffer size for reading an entry of unknown length.
pub const MAX_ENTRY_LEN: u32 = 64 * 1024;

/// The buffer size for reading network information.
pub const MAX_NETWORK_LEN: u32 = 64 * 1024;

/// Builds the write payload for a
/// [`SYSTEM_SERVICE_START_PROCESS`](tcads_core::IndexGroup::SYSTEM_SERVICE_START_PROCESS)
/// request.
///
/// # Wire Format
///
/// | Offset  | Size | name      | Description                              |
/// |---------|------|-----------|------------------------------------------|
/// | 0       | 4    | `app_len` | Length of the application name in bytes. |
/// | 4       | 4    | `dir_len` | Length of the directory name in bytes.   |
/// | 8       | 4    | `cmd_len` | Length of the command line in bytes.     |
/// | 12      | dyn  | `app`     | Application name.                        |
/// | dyn + 1 | 1    | `0`       | Null terminator.                         |
/// | dyn     | dyn  | `dir`     | Directory name.                          |
/// | dyn + 1 | 1    | `0`       | Null terminator.                         |
/// | dyn     | dyn  | `args`    | Command line arguments.                  |
/// | dyn + 1 | 1    | `0`       | Null terminator.                         |
pub fn build_start_host_process_request(
    app: &str,
    dir: &str,
    args: &str,
) -> crate::Result<Vec<u8>> {
    let app_len = u32::try_from(app.len()).map_err(|_| crate::Error::InvalidPayload)?;
    let dir_len = u32::try_from(dir.len()).map_err(|_| crate::Error::InvalidPayload)?;
    let args_len = u32::try_from(args.len()).map_err(|_| crate::Error::InvalidPayload)?;

    let mut data = Vec::with_capacity(12 + app.len() + dir.len() + args.len() + 3);

    data.extend_from_slice(&app_len.to_le_bytes());
    data.extend_from_slice(&dir_len.to_le_bytes());
    data.extend_from_slice(&args_len.to_le_bytes());

    data.extend_from_slice(app.as_bytes());
    data.push(0);
    data.extend_from_slice(dir.as_bytes());
    data.push(0);
    data.extend_from_slice(args.as_bytes());
    data.push(0);

    Ok(data)
}

/// Builds the write payload for a
/// [`SYSTEM_SERVICE_FRENAME`](tcads_core::IndexGroup::SYSTEM_SERVICE_FRENAME) /
/// [`SYSTEM_SERVICE_FCOPY`](tcads_core::IndexGroup::SYSTEM_SERVICE_FCOPY) request.
pub fn build_rename_or_copy_request(from: &str, to: &str) -> crate::Result<Vec<u8>> {
    let mut data = Vec::with_capacity(from.len() + to.len() + 2);

    data.extend_from_slice(from.as_bytes());
    data.push(0);
    data.extend_from_slice(to.as_bytes());
    data.push(0);

    Ok(data)
}

/// Decodes a little-endian `u32` from the start of `data`.
pub fn decode_u32_le(data: &[u8]) -> crate::Result<u32> {
    if data.len() != 4 {
        return Err(AdsError::UnexpectedDataLength {
            expected: 4,
            got: data.len(),
        }
        .into());
    }

    Ok(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
}

/// Decodes a [`SYSTEM_SERVICE_STARTUP_STATE`](tcads_core::IndexOffset::SYSTEM_SERVICE_STARTUP_STATE)
/// response, an [`AdsState`] stored as a `u32`. Values that do not fit in a state are invalid.
pub fn decode_startup_state(data: &[u8]) -> crate::Result<AdsState> {
    let state = decode_u32_le(data)?;
    Ok(u16::try_from(state).map_or(AdsState::Invalid, AdsState::from))
}

/// Parses a contiguous buffer of back-to-back [`AdsIpAddressInfo`] entries.
pub fn parse_ip_addresses(data: &[u8]) -> crate::Result<Vec<AdsIpAddressInfo>> {
    data.chunks(AdsIpAddressInfo::LENGTH)
        .map(|entry| Ok(AdsIpAddressInfo::try_from_slice(entry).map_err(AdsError::from)?))
        .collect()
}

/// Decodes an IPv4 address in network byte order.
pub fn decode_ipv4(data: &[u8]) -> crate::Result<Ipv4Addr> {
    let octets: [u8; 4] = data
        .try_into()
        .map_err(|_| AdsError::UnexpectedDataLength {
            expected: 4,
            got: data.len(),
        })?;
    Ok(octets.into())
}

/// Says what is missing if a registry request failed. The System Service answers with a Windows error
/// code, and as an ADS code it would mean something else.
pub fn registry_error(err: crate::Error, key: &str, name: &str) -> crate::Error {
    match err {
        crate::Error::AdsReturnCode(AdsReturnCode::ErrInternal) => {
            crate::Error::RegistryKeyNotFound { key: key.into() }
        }
        crate::Error::AdsReturnCode(AdsReturnCode::ErrNoRtime) => {
            crate::Error::RegistryValueNotFound {
                key: key.into(),
                name: name.into(),
            }
        }
        err => err,
    }
}

/// Like [`registry_error`], for a program that could not be started.
pub fn start_process_error(err: crate::Error, path: &str) -> crate::Error {
    match err {
        crate::Error::AdsReturnCode(AdsReturnCode::ErrNoRtime) => {
            crate::Error::ProgramNotFound { path: path.into() }
        }
        err => err,
    }
}

/// Turns the error that marks the end of a list into `None`.
pub fn end_of_list(
    result: crate::Result<Vec<u8>>,
    end: AdsReturnCode,
) -> crate::Result<Option<Vec<u8>>> {
    match result {
        Ok(data) => Ok(Some(data)),
        Err(crate::Error::AdsReturnCode(code)) if code == end => Ok(None),
        Err(err) => Err(err),
    }
}

/// The index offset of a request that opens, deletes, renames, or copies a file: the base location
/// in the upper half, and the flags in the lower half.
///
/// Adds the UTF-8 flag if one of the paths needs it, like [`path_offset`].
pub fn open_offset(paths: &[&str], path_type: AdsFilePathType, flags: AdsFileFlags) -> IndexOffset {
    let flags = if paths.iter().all(|path| path.is_ascii()) {
        flags
    } else {
        flags | AdsFileFlags::UTF8
    };
    IndexOffset::new(u32::from(path_type) << 16 | flags.as_raw())
}

/// The index offset of a request that finds, hashes, or reads the status of a file, or that creates
/// or removes a directory: the base location in the lower half, and whether the path is UTF-8.
///
/// Other requests with a path need [`open_offset`].
///
/// ASCII paths are sent without the flag, since they are the same in every encoding.
pub fn path_offset(path: &str, path_type: AdsFilePathType) -> IndexOffset {
    let offset = IndexOffset::new(path_type.into());
    if path.is_ascii() {
        offset
    } else {
        offset | IndexOffset::SYSTEM_SERVICE_FILE_UTF8
    }
}

/// The index offset of a request that searches for files: the base location, and that all names are
/// UTF-8.
///
/// Unlike [`path_offset`], it has the flag for ASCII patterns too, because the names in the answers
/// can have other characters. Without it, Windows sends `?` for the ones it can't encode.
pub fn find_offset(path_type: AdsFilePathType, is_windows_ce: bool) -> IndexOffset {
    let offset = IndexOffset::new(path_type.into());
    if is_windows_ce && path_type != AdsFilePathType::Generic {
        offset
    } else {
        offset | IndexOffset::SYSTEM_SERVICE_FILE_UTF8
    }
}

/// Decodes the text before the first null, or all of `data` if there is none.
pub fn c_string(data: &[u8]) -> String {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    String::from_utf8_lossy(&data[..end]).into_owned()
}

/// Parses the answer to a [`SYSTEM_SERVICE_ENV_VARS`](tcads_core::IndexGroup::SYSTEM_SERVICE_ENV_VARS)
/// read.
///
/// # Wire Format
///
/// | Offset | Size | Name   | Description                                        |
/// |--------|------|--------|----------------------------------------------------|
/// | 0      | 4    | `len`  | Length of the answer in bytes, including `len`.    |
/// | 4      | dyn  | `vars` | Null-terminated `NAME=value` strings in UTF-16 LE. |
pub fn parse_env_vars(data: &[u8]) -> crate::Result<Vec<(String, String)>> {
    let vars: Vec<u16> = after_len(data)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .collect();

    Ok(vars
        .split(|&unit| unit == 0)
        .filter_map(|var| {
            let var = String::from_utf16_lossy(var);
            // Windows has hidden variables whose names start with '='.
            let split = var.char_indices().skip(1).find(|(_, c)| *c == '=')?.0;
            Some((var[..split].to_owned(), var[split + 1..].to_owned()))
        })
        .collect())
}

/// Builds the write payload for a
/// [`SYSTEM_SERVICE_ENV_VARS_EXPAND`](tcads_core::IndexOffset::SYSTEM_SERVICE_ENV_VARS_EXPAND)
/// request.
///
/// # Wire Format
///
/// | Offset | Size | Name   | Description                                      |
/// |--------|------|--------|--------------------------------------------------|
/// | 0      | 4    | `len`  | Length of the request in bytes, including `len`. |
/// | 4      | dyn  | `text` | UTF-8 string.                                    |
/// | dyn    | 1    | `0`    | Null terminator.                                 |
pub fn build_expand_request(text: &str) -> crate::Result<Vec<u8>> {
    let len = u32::try_from(4 + text.len() + 1).map_err(|_| crate::Error::InvalidPayload)?;

    let mut data = Vec::with_capacity(len as usize);
    data.extend_from_slice(&len.to_le_bytes());
    data.extend_from_slice(text.as_bytes());
    data.push(0);
    Ok(data)
}

/// Parses the answer to a
/// [`SYSTEM_SERVICE_ENV_VARS_EXPAND`](tcads_core::IndexOffset::SYSTEM_SERVICE_ENV_VARS_EXPAND)
/// request: its length in bytes as a `u32`, followed by a null-terminated UTF-8 string.
pub fn parse_expanded(data: &[u8]) -> crate::Result<String> {
    Ok(c_string(after_len(data)?))
}

/// Returns what follows the leading `u32` length of the answer.
///
/// The length is all that is sent if the rest does not fit in the read buffer.
fn after_len(data: &[u8]) -> crate::Result<&[u8]> {
    let err = |expected| AdsError::UnexpectedDataLength {
        expected,
        got: data.len(),
    };

    let (len, rest) = data.split_first_chunk().ok_or_else(|| err(4))?;
    let len = u32::from_le_bytes(*len) as usize;

    if len > data.len() {
        return Err(err(len).into());
    }
    Ok(rest)
}

/// Builds the write payload for a registry request: each part followed by a null terminator.
pub fn build_registry_request(parts: &[&str]) -> Vec<u8> {
    let mut data = Vec::new();
    for part in parts {
        data.extend_from_slice(part.as_bytes());
        data.push(0);
    }
    data
}

/// Builds the write payload that sets a registry value.
///
/// # Wire Format
///
/// | Offset | Size | Name         | Description              |
/// |--------|------|--------------|--------------------------|
/// | 0      | dyn  | `key`        | Null-terminated string   |
/// | dyn    | dyn  | `name`       | Null-terminated string   |
/// | dyn    | 4    | `value_type` | [`WinRegistryValueType`] |
/// | dyn    | dyn  | `data`       | Data of the value        |
///
/// Without `value_type` and `data`, the System Service deletes the value.
pub fn build_set_registry_value_request(
    key: &str,
    name: &str,
    value_type: WinRegistryValueType,
    data: &[u8],
) -> crate::Result<Vec<u8>> {
    let mut request = build_registry_write_request(&[key, name])?;
    request.extend_from_slice(&value_type.to_bytes());
    request.extend_from_slice(data);
    Ok(request)
}

/// Same as [`build_registry_request`] but for requests that change something.
///
/// Rejects an empty key, which is the whole hive, and null characters, which would move the text
/// after them into the next field.
pub fn build_registry_write_request(parts: &[&str]) -> crate::Result<Vec<u8>> {
    let is_hive = |key: &&str| key.trim_matches('\\').is_empty();

    if parts.first().is_none_or(is_hive) || parts.iter().any(|part| part.contains('\0')) {
        return Err(AdsReturnCode::AdsErrClientInvalidParm.into());
    }

    Ok(build_registry_request(parts))
}

/// Builds the write payload for a
/// [`SYSTEM_SERVICE_ADD_REMOTE`](tcads_core::IndexGroup::SYSTEM_SERVICE_ADD_REMOTE) request.
///
/// It has the layout of an [`AdsRouteInfo`](tcads_core::AdsRouteInfo). The timeout and the largest
/// fragment are `0`, so the target uses its defaults.
///
/// Rejects flags for routes that need more data than this, and null characters in the texts.
pub fn build_add_route_request(
    name: &str,
    net_id: AmsNetId,
    address: &str,
    flags: AdsRouteFlags,
) -> crate::Result<Vec<u8>> {
    let not_supported = AdsRouteFlags::TLS | AdsRouteFlags::MQTT | AdsRouteFlags::REMOTE_NET_ID;
    let is_invalid = |text: &str| text.is_empty() || text.contains('\0');

    if flags.intersects(not_supported) || is_invalid(name) || is_invalid(address) {
        return Err(AdsReturnCode::AdsErrClientInvalidParm.into());
    }

    let strings = build_registry_request(&[address, name]);
    let mut request = Vec::with_capacity(AdsRouteInfo::MIN_LENGTH + strings.len());

    request.extend_from_slice(&net_id.to_bytes());
    request.extend_from_slice(&u16::from(AdsTransportType::TcpIp).to_le_bytes());
    request.extend_from_slice(&flags.bits().to_le_bytes());
    request.extend_from_slice(&[0; 20]);
    request.extend_from_slice(&(address.len() as u32 + 1).to_le_bytes());
    request.extend_from_slice(&(name.len() as u32 + 1).to_le_bytes());
    request.extend_from_slice(&[0; 4]);
    request.extend_from_slice(&strings);

    Ok(request)
}

/// Builds the write payload for a
/// [`SYSTEM_SERVICE_DEL_REMOTE`](tcads_core::IndexGroup::SYSTEM_SERVICE_DEL_REMOTE) request: the
/// null-terminated name.
pub fn build_remove_route_request(name: &str) -> crate::Result<Vec<u8>> {
    if name.is_empty() || name.contains('\0') {
        return Err(AdsReturnCode::AdsErrClientInvalidParm.into());
    }

    Ok(build_registry_request(&[name]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_startup_state() {
        assert_eq!(
            decode_startup_state(&15u32.to_le_bytes()).unwrap(),
            AdsState::Config
        );
        assert_eq!(
            decode_startup_state(&0x1_0005u32.to_le_bytes()).unwrap(),
            AdsState::Invalid
        );
        assert!(decode_startup_state(&[15, 0]).is_err());
    }

    #[test]
    fn encodes_registry_value() {
        let request =
            build_set_registry_value_request("A", "B", WinRegistryValueType::DWord, &[7, 0, 0, 0]);
        assert_eq!(request.unwrap(), b"A\0B\0\x04\0\0\0\x07\0\0\0");
    }

    #[test]
    fn rejects_registry_writes_to_a_whole_hive() {
        for key in ["", "\\", "\\\\"] {
            assert!(build_registry_write_request(&[key]).is_err());
            assert!(build_registry_write_request(&[key, "name"]).is_err());
        }
        assert!(build_registry_write_request(&["A\0B"]).is_err());
        assert!(build_registry_write_request(&["A", "B\0"]).is_err());
        assert_eq!(build_registry_write_request(&["A", ""]).unwrap(), b"A\0\0");
    }

    #[test]
    fn encodes_route_the_way_it_is_read() {
        let net_id = AmsNetId::new(192, 0, 2, 1, 1, 1);
        let flags = AdsRouteFlags::TEMPORARY | AdsRouteFlags::NO_OVERRIDE;
        let request = build_add_route_request("Line 1", net_id, "192.0.2.1", flags).unwrap();

        let route = AdsRouteInfo::try_from_slice(&request).unwrap();

        assert_eq!(request.len(), AdsRouteInfo::MIN_LENGTH + 10 + 7);
        assert_eq!(route.name(), "Line 1");
        assert_eq!(route.net_id(), net_id);
        assert_eq!(route.address(), "192.0.2.1");
        assert_eq!(route.transport(), AdsTransportType::TcpIp);
        assert_eq!(route.flags(), flags);
    }

    #[test]
    fn rejects_routes_that_cannot_be_encoded() {
        let net_id = AmsNetId::new(192, 0, 2, 1, 1, 1);
        let none = AdsRouteFlags::empty();

        for flags in [
            AdsRouteFlags::TLS,
            AdsRouteFlags::MQTT,
            AdsRouteFlags::REMOTE_NET_ID,
        ] {
            assert!(build_add_route_request("A", net_id, "192.0.2.1", flags).is_err());
        }
        assert!(build_add_route_request("", net_id, "192.0.2.1", none).is_err());
        assert!(build_add_route_request("A", net_id, "", none).is_err());
        assert!(build_add_route_request("A\0", net_id, "192.0.2.1", none).is_err());
        assert!(build_remove_route_request("").is_err());
        assert_eq!(build_remove_route_request("A").unwrap(), b"A\0");
    }

    #[test]
    fn encodes_registry_request() {
        assert_eq!(build_registry_request(&["A\\B", "C"]), b"A\\B\0C\0");
    }

    #[test]
    fn parses_env_vars() {
        let mut data = vec![0; 4];
        for unit in "A=1\0=C:=C:\\\0B=x=y\0\0".encode_utf16() {
            data.extend_from_slice(&unit.to_le_bytes());
        }

        let vars = parse_env_vars(&data).unwrap();

        let expected = [("A", "1"), ("=C:", "C:\\"), ("B", "x=y")];
        assert_eq!(vars, expected.map(|(n, v)| (n.into(), v.into())));
        assert!(parse_env_vars(&[0; 3]).is_err());
    }

    #[test]
    fn parses_expanded_string() {
        assert_eq!(parse_expanded(b"\x07\0\0\0P%\0").unwrap(), "P%");
    }

    #[test]
    fn rejects_answer_without_its_text() {
        assert!(parse_expanded(b"\x07\0\0\0").is_err());
    }

    #[test]
    fn encodes_expand_request() {
        assert_eq!(build_expand_request("%A%").unwrap(), b"\x08\0\0\0%A%\0");
    }

    #[test]
    fn only_the_given_code_ends_a_list() {
        let end = AdsReturnCode::AdsErrDeviceNotFound;
        assert_eq!(end_of_list(Ok(vec![1]), end).unwrap(), Some(vec![1]));
        assert_eq!(end_of_list(Err(end.into()), end).unwrap(), None);
        assert!(end_of_list(Err(AdsReturnCode::AdsErrDeviceBusy.into()), end).is_err());
    }

    #[test]
    fn open_offset_has_path_type_in_upper_half() {
        let boot = AdsFilePathType::BootPath;
        let read = AdsFileFlags::READ;
        let none = AdsFileFlags::empty();
        assert_eq!(open_offset(&["a"], boot, read).as_u32(), 0x0004_0001);
        assert_eq!(open_offset(&["ä"], boot, read).as_u32(), 0x0004_1001);
        assert_eq!(open_offset(&["a", "b"], boot, none).as_u32(), 0x0004_0000);
        assert_eq!(open_offset(&["a", "ä"], boot, none).as_u32(), 0x0004_1000);
    }

    #[test]
    fn flags_paths_that_need_utf8() {
        let boot = AdsFilePathType::BootPath;
        assert_eq!(path_offset("a.txt", boot).as_u32(), 0x0000_0004);
        assert_eq!(path_offset("ä.txt", boot).as_u32(), 0x0001_0004);
    }

    #[test]
    fn windows_error_codes_say_what_is_missing() {
        let text = |code: AdsReturnCode| registry_error(code.into(), "Key", "Name").to_string();
        assert_eq!(
            text(AdsReturnCode::ErrInternal),
            "registry key 'Key' not found"
        );
        assert_eq!(
            text(AdsReturnCode::ErrNoRtime),
            "registry value 'Name' not found in key 'Key'"
        );
        let other = AdsReturnCode::AdsErrDeviceInvalidAccess;
        assert_eq!(text(other), other.to_string());

        let err = start_process_error(AdsReturnCode::ErrNoRtime.into(), "C:/a.exe");
        assert_eq!(err.to_string(), "program 'C:/a.exe' not found");
    }

    #[test]
    fn searches_ask_for_utf8_names() {
        let (generic, boot) = (AdsFilePathType::Generic, AdsFilePathType::BootPath);
        assert_eq!(find_offset(boot, false).as_u32(), 0x0001_0004);
        assert_eq!(find_offset(boot, true).as_u32(), 0x0000_0004);
        assert_eq!(find_offset(generic, true), find_offset(generic, false));
    }

    #[test]
    fn parses_ip_addresses() {
        let mut data = vec![0; 2 * AdsIpAddressInfo::LENGTH];
        data[24..28].copy_from_slice(&[192, 0, 2, 10]);

        let addresses = parse_ip_addresses(&data).unwrap();

        assert_eq!(addresses.len(), 2);
        assert_eq!(addresses[1].address(), Ipv4Addr::new(192, 0, 2, 10));
        assert!(parse_ip_addresses(&data[..40]).is_err());
    }

    #[test]
    fn decodes_ipv4_in_network_order() {
        let address = decode_ipv4(&[192, 0, 2, 10]).unwrap();
        assert_eq!(address, Ipv4Addr::new(192, 0, 2, 10));
        assert!(decode_ipv4(&[192, 0]).is_err());
    }

    #[test]
    fn encodes_header_and_null_terminated_strings() {
        let data = build_start_host_process_request("/usr/bin/ls", "/tmp", "-la").unwrap();

        assert_eq!(&data[0..4], &11u32.to_le_bytes());
        assert_eq!(&data[4..8], &4u32.to_le_bytes());
        assert_eq!(&data[8..12], &3u32.to_le_bytes());

        let rest = &data[12..];
        assert_eq!(rest, b"/usr/bin/ls\0/tmp\0-la\0");
    }

    #[test]
    fn encodes_empty_optional_fields() {
        let data = build_start_host_process_request("/usr/bin/ls", "", "").unwrap();
        assert_eq!(&data[0..4], &11u32.to_le_bytes());
        assert_eq!(&data[4..8], &0u32.to_le_bytes());
        assert_eq!(&data[8..12], &0u32.to_le_bytes());
        assert_eq!(&data[12..], b"/usr/bin/ls\0\0\0");
    }
}
