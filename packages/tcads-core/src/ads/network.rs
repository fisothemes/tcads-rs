use super::error::AdsNetworkInfoError;
use super::string::c_string;
use std::net::Ipv4Addr;

/// A network adapter of the target, returned by an
/// [`IP_HELPER_ADAPTERS`](super::IndexOffset::SYSTEM_SERVICE_IP_HELPER_ADAPTERS) read.
///
/// # Wire Format
///
/// The answer holds one Windows `IP_ADAPTER_INFO` for each adapter. `next` is the position of the
/// next one, counted from the start of the answer, and `0` for the last. They are not always
/// [`MIN_LENGTH`](Self::MIN_LENGTH) apart.
///
/// | Offset | Size | Field                                       |
/// |--------|------|---------------------------------------------|
/// | 0      | 4    | `next`                                      |
/// | 4      | 4    | reserved                                    |
/// | 8      | 260  | `name`                                      |
/// | 268    | 132  | `description`                               |
/// | 400    | 4    | length of `mac_address`                     |
/// | 404    | 8    | `mac_address`                               |
/// | 412    | 4    | `index`                                     |
/// | 416    | 4    | `interface_type`                            |
/// | 420    | 4    | `is_dhcp_enabled`                           |
/// | 424    | 4    | reserved                                    |
/// | 428    | 40   | `ip_addresses`, an address entry            |
/// | 468    | 40   | `gateways`, an address entry                |
/// | 508    | 40   | `dhcp_server`, an address entry             |
/// | 548    | 100  | WINS servers and DHCP lease, not decoded    |
///
/// An address entry has a `u32` position of the next entry (`0` for the last), the address and the
/// network mask as text with 16 bytes each, and 4 reserved bytes.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsNetworkAdapter {
    name: String,
    description: String,
    mac_address: Vec<u8>,
    index: u32,
    interface_type: u32,
    is_dhcp_enabled: bool,
    ip_addresses: Vec<(Ipv4Addr, Ipv4Addr)>,
    gateways: Vec<Ipv4Addr>,
    dhcp_server: Option<Ipv4Addr>,
}

impl AdsNetworkAdapter {
    /// Length of an adapter without additional addresses in bytes.
    pub const MIN_LENGTH: usize = 648;

    /// Returns the name Windows uses for the adapter, a GUID in braces.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the readable description of the adapter.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Returns the MAC address.
    pub fn mac_address(&self) -> &[u8] {
        &self.mac_address
    }

    /// Returns the interface index, the same as
    /// [`AdsIpAddressInfo::interface_index`].
    pub fn index(&self) -> u32 {
        self.index
    }

    /// Returns the IANA interface type, e.g. `6` for Ethernet and `71` for Wi-Fi.
    pub fn interface_type(&self) -> u32 {
        self.interface_type
    }

    /// Returns `true` if the adapter gets its address from a DHCP server.
    pub fn is_dhcp_enabled(&self) -> bool {
        self.is_dhcp_enabled
    }

    /// Returns the IPv4 addresses with their network masks. Empty if the adapter is not connected.
    ///
    /// Only seen with one address so far. Use the
    /// [address table](AdsIpAddressInfo) if an adapter can have several.
    pub fn ip_addresses(&self) -> &[(Ipv4Addr, Ipv4Addr)] {
        &self.ip_addresses
    }

    /// Returns the gateways.
    pub fn gateways(&self) -> &[Ipv4Addr] {
        &self.gateways
    }

    /// Returns the DHCP server, if one gave the adapter its address.
    pub fn dhcp_server(&self) -> Option<Ipv4Addr> {
        self.dhcp_server
    }

    /// Tries to parse every [`AdsNetworkAdapter`] of an answer.
    pub fn parse_all(data: &[u8]) -> Result<Vec<Self>, AdsNetworkInfoError> {
        let mut adapters = Vec::new();

        if data.is_empty() {
            return Ok(adapters);
        }

        let mut position = 0;
        loop {
            let next = u32_at(data, position)? as usize;
            adapters.push(Self::parse_at(data, position)?);

            if next == 0 {
                return Ok(adapters);
            }
            position = after(position, next)?;
        }
    }

    fn parse_at(data: &[u8], position: usize) -> Result<Self, AdsNetworkInfoError> {
        let entry = bytes_at(data, position, Self::MIN_LENGTH)?;
        let mac_len = (u32_at(entry, 400)? as usize).min(8);

        let ip_addresses = addresses(data, position + 428)?;
        let gateways = addresses(data, position + 468)?;
        let dhcp_servers = addresses(data, position + 508)?;

        Ok(Self {
            name: c_string(&entry[8..268]),
            description: c_string(&entry[268..400]),
            mac_address: entry[404..404 + mac_len].to_vec(),
            index: u32_at(entry, 412)?,
            interface_type: u32_at(entry, 416)?,
            is_dhcp_enabled: u32_at(entry, 420)? != 0,
            ip_addresses,
            gateways: gateways.into_iter().map(|(gateway, _)| gateway).collect(),
            dhcp_server: dhcp_servers.first().map(|(server, _)| *server),
        })
    }
}

/// An IPv4 address of the target, returned by an
/// [`IP_HELPER_ADDRESSES`](super::IndexOffset::SYSTEM_SERVICE_IP_HELPER_ADDRESSES) read.
///
/// # Wire Format
///
/// | Offset | Size | Field             |
/// |--------|------|-------------------|
/// | 0      | 4    | `address`         |
/// | 4      | 4    | `interface_index` |
/// | 8      | 4    | `mask`            |
/// | 12     | 12   | not decoded       |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsIpAddressInfo {
    address: Ipv4Addr,
    interface_index: u32,
    mask: Ipv4Addr,
}

impl AdsIpAddressInfo {
    /// Wire length of an [`AdsIpAddressInfo`] in bytes.
    pub const LENGTH: usize = 24;

    /// Returns the address.
    pub fn address(&self) -> Ipv4Addr {
        self.address
    }

    /// Returns the index of the interface, the same as [`AdsNetworkAdapter::index`].
    pub fn interface_index(&self) -> u32 {
        self.interface_index
    }

    /// Returns the network mask.
    pub fn mask(&self) -> Ipv4Addr {
        self.mask
    }

    /// Tries to parse an [`AdsIpAddressInfo`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsNetworkInfoError> {
        if data.len() != Self::LENGTH {
            return Err(AdsNetworkInfoError::UnexpectedLength {
                expected: Self::LENGTH,
                got: data.len(),
            });
        }

        Ok(Self {
            address: Ipv4Addr::new(data[0], data[1], data[2], data[3]),
            interface_index: u32_at(data, 4)?,
            mask: Ipv4Addr::new(data[8], data[9], data[10], data[11]),
        })
    }
}

impl TryFrom<&[u8]> for AdsIpAddressInfo {
    type Error = AdsNetworkInfoError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

/// Reads the list of address entries at `position`, leaving out the unused ones.
fn addresses(
    data: &[u8],
    mut position: usize,
) -> Result<Vec<(Ipv4Addr, Ipv4Addr)>, AdsNetworkInfoError> {
    let mut addresses = Vec::new();

    loop {
        let entry = bytes_at(data, position, 40)?;
        let address = ipv4(&entry[4..20])?;

        if !address.is_unspecified() {
            addresses.push((address, ipv4(&entry[20..36])?));
        }

        match u32_at(entry, 0)? as usize {
            0 => return Ok(addresses),
            next => position = after(position, next)?,
        }
    }
}

/// Parses an address sent as text. Unused ones are empty or `0.0.0.0`.
fn ipv4(text: &[u8]) -> Result<Ipv4Addr, AdsNetworkInfoError> {
    let text = c_string(text);
    if text.is_empty() {
        return Ok(Ipv4Addr::UNSPECIFIED);
    }
    text.parse()
        .map_err(|_| AdsNetworkInfoError::InvalidAddress(text))
}

/// Checks that a list only leads forward, so that reading it comes to an end.
fn after(position: usize, next: usize) -> Result<usize, AdsNetworkInfoError> {
    if next > position {
        Ok(next)
    } else {
        Err(AdsNetworkInfoError::InvalidPosition(next))
    }
}

fn bytes_at(data: &[u8], position: usize, len: usize) -> Result<&[u8], AdsNetworkInfoError> {
    data.get(position..)
        .and_then(|data| data.get(..len))
        .ok_or(AdsNetworkInfoError::TooShort {
            expected: position.saturating_add(len),
            got: data.len(),
        })
}

fn u32_at(data: &[u8], position: usize) -> Result<u32, AdsNetworkInfoError> {
    let bytes = bytes_at(data, position, 4)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(data: &mut [u8], position: usize, bytes: &[u8]) {
        data[position..position + bytes.len()].copy_from_slice(bytes);
    }

    /// Two adapters with a gap between them. The second one has two addresses.
    fn sample() -> Vec<u8> {
        let mut data = vec![0u8; 688 + AdsNetworkAdapter::MIN_LENGTH + 40];

        put(&mut data, 0, &688u32.to_le_bytes());
        put(&mut data, 268, b"Unplugged");
        put(&mut data, 432, b"0.0.0.0");
        put(&mut data, 472, b"0.0.0.0");
        put(&mut data, 488, b"255.255.255.255");

        let second = &mut data[688..];
        put(second, 8, b"{GUID}");
        put(second, 268, b"Ethernet");
        put(second, 400, &6u32.to_le_bytes());
        put(second, 404, &[2, 0, 0, 0, 0, 1]);
        put(second, 412, &7u32.to_le_bytes());
        put(second, 416, &6u32.to_le_bytes());
        put(second, 420, &1u32.to_le_bytes());
        put(second, 428, &(688u32 + 648).to_le_bytes());
        put(second, 432, b"192.0.2.10");
        put(second, 448, b"255.255.255.0");
        put(second, 472, b"192.0.2.1");
        put(second, 512, b"192.0.2.2");
        put(second, 652, b"198.51.100.10");
        put(second, 668, b"255.255.0.0");
        data
    }

    #[test]
    fn decodes_adapters() {
        let adapters = AdsNetworkAdapter::parse_all(&sample()).unwrap();
        assert_eq!(adapters.len(), 2);

        assert_eq!(adapters[0].description(), "Unplugged");
        assert!(adapters[0].ip_addresses().is_empty());
        assert!(adapters[0].gateways().is_empty());
        assert_eq!(adapters[0].dhcp_server(), None);

        let adapter = &adapters[1];
        assert_eq!(adapter.name(), "{GUID}");
        assert_eq!(adapter.description(), "Ethernet");
        assert_eq!(adapter.mac_address(), [2, 0, 0, 0, 0, 1]);
        assert_eq!(adapter.index(), 7);
        assert_eq!(adapter.interface_type(), 6);
        assert!(adapter.is_dhcp_enabled());
        assert_eq!(
            adapter.ip_addresses(),
            [
                (
                    Ipv4Addr::new(192, 0, 2, 10),
                    Ipv4Addr::new(255, 255, 255, 0)
                ),
                (
                    Ipv4Addr::new(198, 51, 100, 10),
                    Ipv4Addr::new(255, 255, 0, 0)
                ),
            ]
        );
        assert_eq!(adapter.gateways(), [Ipv4Addr::new(192, 0, 2, 1)]);
        assert_eq!(adapter.dhcp_server(), Some(Ipv4Addr::new(192, 0, 2, 2)));
    }

    #[test]
    fn no_adapters() {
        assert!(AdsNetworkAdapter::parse_all(&[]).unwrap().is_empty());
    }

    #[test]
    fn rejects_lists_that_lead_back_or_outside() {
        let mut data = sample();
        put(&mut data, 688, &688u32.to_le_bytes());
        assert_eq!(
            AdsNetworkAdapter::parse_all(&data),
            Err(AdsNetworkInfoError::InvalidPosition(688))
        );

        let mut data = sample();
        put(&mut data, 0, &u32::MAX.to_le_bytes());
        assert!(matches!(
            AdsNetworkAdapter::parse_all(&data),
            Err(AdsNetworkInfoError::TooShort { .. })
        ));

        let data = sample();
        assert!(AdsNetworkAdapter::parse_all(&data[..data.len() - 1]).is_err());
    }

    #[test]
    fn rejects_text_that_is_no_address() {
        let mut data = sample();
        put(&mut data, 432, b"nonsense");
        assert_eq!(
            AdsNetworkAdapter::parse_all(&data),
            Err(AdsNetworkInfoError::InvalidAddress("nonsense".into()))
        );
    }

    #[test]
    fn decodes_ip_address() {
        let mut data = [0u8; AdsIpAddressInfo::LENGTH];
        put(&mut data, 0, &[192, 0, 2, 10]);
        put(&mut data, 4, &7u32.to_le_bytes());
        put(&mut data, 8, &[255, 255, 255, 0]);

        let info = AdsIpAddressInfo::try_from_slice(&data).unwrap();

        assert_eq!(info.address(), Ipv4Addr::new(192, 0, 2, 10));
        assert_eq!(info.interface_index(), 7);
        assert_eq!(info.mask(), Ipv4Addr::new(255, 255, 255, 0));
        assert!(AdsIpAddressInfo::try_from_slice(&data[1..]).is_err());
    }
}
