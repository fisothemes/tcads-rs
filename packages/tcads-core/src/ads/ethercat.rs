use super::error::AdsEtherCatError;
use bitflags::bitflags;
use std::fmt;

/// A state of the EtherCAT state machine.
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum AdsEtherCatState {
    /// Init. (`1`)
    Init,
    /// Pre-operational: mailbox communication only. (`2`)
    PreOp,
    /// Bootstrap: firmware updates only. (`3`)
    Bootstrap,
    /// Safe-operational: inputs are updated, outputs stay in their safe state. (`4`)
    SafeOp,
    /// Operational: inputs and outputs are updated. (`8`)
    Op,
    /// A state not defined in the library.
    Unknown(u16),
}

impl AdsEtherCatState {
    /// Wire size in bytes.
    pub const LENGTH: usize = 2;

    /// Converts the state to a 2-byte little-endian array.
    pub fn to_bytes(self) -> [u8; Self::LENGTH] {
        u16::from(self).to_le_bytes()
    }

    /// Tries to parse an [`AdsEtherCatState`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsEtherCatError> {
        Ok(u16::from_le_bytes(exact(data)?).into())
    }
}

impl From<u16> for AdsEtherCatState {
    fn from(value: u16) -> Self {
        match value {
            1 => Self::Init,
            2 => Self::PreOp,
            3 => Self::Bootstrap,
            4 => Self::SafeOp,
            8 => Self::Op,
            n => Self::Unknown(n),
        }
    }
}

impl From<AdsEtherCatState> for u16 {
    fn from(value: AdsEtherCatState) -> Self {
        match value {
            AdsEtherCatState::Init => 1,
            AdsEtherCatState::PreOp => 2,
            AdsEtherCatState::Bootstrap => 3,
            AdsEtherCatState::SafeOp => 4,
            AdsEtherCatState::Op => 8,
            AdsEtherCatState::Unknown(n) => n,
        }
    }
}

/// State of an EtherCAT slave and its link, returned by an
/// [`ETHERCAT_SLAVE_STATE`](super::IndexGroup::ETHERCAT_SLAVE_STATE) read.
///
/// # Wire Format
///
/// | Offset | Size | Field   | Description                                              |
/// |--------|------|---------|----------------------------------------------------------|
/// | 0      | 1    | `state` | [`AdsEtherCatState`] in the lower half, errors in the upper |
/// | 1      | 1    | `link`  | [`AdsEtherCatLinkFlags`]                                 |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsEtherCatSlaveState {
    raw_state: u8,
    link: AdsEtherCatLinkFlags,
}

impl AdsEtherCatSlaveState {
    /// Wire length of an [`AdsEtherCatSlaveState`] in bytes.
    pub const LENGTH: usize = 2;

    /// Returns the state of the slave without the error bits.
    pub fn state(&self) -> AdsEtherCatState {
        u16::from(self.raw_state & 0x0F).into()
    }

    /// Returns the state byte as it was sent, with the error bits.
    pub fn raw_state(&self) -> u8 {
        self.raw_state
    }

    /// Returns `true` if the slave signals an error.
    pub fn has_error(&self) -> bool {
        self.raw_state & 0x10 != 0
    }

    /// Returns `true` if the slave is not the one that was configured: its vendor, product code,
    /// revision, or serial number is different.
    pub fn has_invalid_identity(&self) -> bool {
        self.raw_state & 0x20 != 0
    }

    /// Returns `true` if one of the slave's initialization commands failed.
    pub fn has_init_command_error(&self) -> bool {
        self.raw_state & 0x40 != 0
    }

    /// Returns the state of the slave's link. It is empty if the link is fine.
    pub fn link(&self) -> AdsEtherCatLinkFlags {
        self.link
    }

    /// Tries to parse an [`AdsEtherCatSlaveState`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsEtherCatError> {
        let [raw_state, link] = exact(data)?;
        Ok(Self {
            raw_state,
            link: AdsEtherCatLinkFlags::from_bits_retain(link),
        })
    }
}

bitflags! {
    /// State of an EtherCAT slave's link. See [`AdsEtherCatSlaveState`].
    #[derive(
        serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default,
    )]
    #[repr(transparent)]
    pub struct AdsEtherCatLinkFlags: u8 {
        /// The slave is not present.
        const NOT_PRESENT = 1 << 0;
        /// There is no communication with the slave.
        const NO_COMMUNICATION = 1 << 1;
        /// A configured link is missing. The port flags say where.
        const MISSING_LINK = 1 << 2;
        /// There is a link that is not configured. The port flags say where.
        const ADDITIONAL_LINK = 1 << 3;
        const PORT_A = 1 << 4;
        const PORT_B = 1 << 5;
        const PORT_C = 1 << 6;
        const PORT_D = 1 << 7;
    }
}

impl fmt::Display for AdsEtherCatLinkFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            f.write_str("Ok")
        } else {
            bitflags::parser::to_writer(self, f)
        }
    }
}

impl fmt::Debug for AdsEtherCatLinkFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple(stringify!(AdsEtherCatLinkFlags))
            .field(&format_args!("{:#04X}", self.bits()))
            .field(&format_args!("{}", self))
            .finish()
    }
}

/// Identity of an EtherCAT slave, returned by an
/// [`ETHERCAT_SLAVE_IDENTITY`](super::IndexGroup::ETHERCAT_SLAVE_IDENTITY) read.
///
/// # Wire Format
///
/// | Offset | Size | Field           |
/// |--------|------|-----------------|
/// | 0      | 4    | `vendor_id`     |
/// | 4      | 4    | `product_code`  |
/// | 8      | 4    | `revision`      |
/// | 12     | 4    | `serial_number` |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsEtherCatIdentity {
    vendor_id: u32,
    product_code: u32,
    revision: u32,
    serial_number: u32,
}

impl AdsEtherCatIdentity {
    /// Wire length of an [`AdsEtherCatIdentity`] in bytes.
    pub const LENGTH: usize = 16;

    /// Returns the vendor ID. Beckhoff is `2`.
    pub fn vendor_id(&self) -> u32 {
        self.vendor_id
    }

    /// Returns the product code.
    pub fn product_code(&self) -> u32 {
        self.product_code
    }

    /// Returns the revision number.
    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// Returns the serial number, `0` if the slave has none.
    pub fn serial_number(&self) -> u32 {
        self.serial_number
    }

    /// Tries to parse an [`AdsEtherCatIdentity`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsEtherCatError> {
        let data: [u8; Self::LENGTH] = exact(data)?;
        Ok(Self {
            vendor_id: u32_at(&data, 0),
            product_code: u32_at(&data, 4),
            revision: u32_at(&data, 8),
            serial_number: u32_at(&data, 12),
        })
    }
}

/// Frames sent and lost by an EtherCAT master, returned by an
/// [`ETHERCAT_FRAME_COUNTERS`](super::IndexGroup::ETHERCAT_FRAME_COUNTERS) read.
///
/// # Wire Format
///
/// | Offset | Size | Field           |
/// |--------|------|-----------------|
/// | 0      | 4    | `system_time`   |
/// | 4      | 4    | `cyclic_sent`   |
/// | 8      | 4    | `cyclic_lost`   |
/// | 12     | 4    | `acyclic_sent`  |
/// | 16     | 4    | `acyclic_lost`  |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsEtherCatFrameCounters {
    system_time: u32,
    cyclic_sent: u32,
    cyclic_lost: u32,
    acyclic_sent: u32,
    acyclic_lost: u32,
}

impl AdsEtherCatFrameCounters {
    /// Wire length of [`AdsEtherCatFrameCounters`] in bytes.
    pub const LENGTH: usize = 20;

    /// Returns the raw system time of the read. Its unit is not documented by Beckhoff.
    pub fn system_time(&self) -> u32 {
        self.system_time
    }

    /// Returns the number of cyclic frames sent.
    pub fn cyclic_sent(&self) -> u32 {
        self.cyclic_sent
    }

    /// Returns the number of cyclic frames lost.
    pub fn cyclic_lost(&self) -> u32 {
        self.cyclic_lost
    }

    /// Returns the number of acyclic frames sent.
    pub fn acyclic_sent(&self) -> u32 {
        self.acyclic_sent
    }

    /// Returns the number of acyclic frames lost.
    pub fn acyclic_lost(&self) -> u32 {
        self.acyclic_lost
    }

    /// Tries to parse [`AdsEtherCatFrameCounters`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsEtherCatError> {
        let data: [u8; Self::LENGTH] = exact(data)?;
        Ok(Self {
            system_time: u32_at(&data, 0),
            cyclic_sent: u32_at(&data, 4),
            cyclic_lost: u32_at(&data, 8),
            acyclic_sent: u32_at(&data, 12),
            acyclic_lost: u32_at(&data, 16),
        })
    }
}

fn exact<const N: usize>(data: &[u8]) -> Result<[u8; N], AdsEtherCatError> {
    data.try_into()
        .map_err(|_| AdsEtherCatError::UnexpectedLength {
            expected: N,
            got: data.len(),
        })
}

fn u32_at(data: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    #[test]
    fn state_roundtrips() {
        for raw in 0..=16 {
            let state = AdsEtherCatState::from(raw);
            assert_eq!(u16::from(state), raw);
            assert_eq!(
                AdsEtherCatState::try_from_slice(&state.to_bytes()),
                Ok(state)
            );
        }
        assert_eq!(AdsEtherCatState::from(8), AdsEtherCatState::Op);
        assert_eq!(AdsEtherCatState::from(5), AdsEtherCatState::Unknown(5));
    }

    #[test]
    fn splits_slave_state_and_errors() {
        // Beckhoff's own example for the link byte: missing link at port B.
        let state = AdsEtherCatSlaveState::try_from_slice(&[0x12, 0x24]).unwrap();

        assert_eq!(state.state(), AdsEtherCatState::PreOp);
        assert_eq!(state.raw_state(), 0x12);
        assert!(state.has_error());
        assert!(!state.has_invalid_identity());
        assert!(!state.has_init_command_error());
        assert_eq!(
            state.link(),
            AdsEtherCatLinkFlags::MISSING_LINK | AdsEtherCatLinkFlags::PORT_B
        );
    }

    #[test]
    fn good_link_displays_ok() {
        let state = AdsEtherCatSlaveState::try_from_slice(&[0x08, 0x00]).unwrap();
        assert_eq!(state.state(), AdsEtherCatState::Op);
        assert!(!state.has_error());
        assert_eq!(state.link().to_string(), "Ok");
    }

    #[test]
    fn decodes_identity() {
        let identity = AdsEtherCatIdentity::try_from_slice(&words(&[2, 20, 3, 4])).unwrap();
        assert_eq!(identity.vendor_id(), 2);
        assert_eq!(identity.product_code(), 20);
        assert_eq!(identity.revision(), 3);
        assert_eq!(identity.serial_number(), 4);
    }

    #[test]
    fn decodes_frame_counters() {
        let counters = AdsEtherCatFrameCounters::try_from_slice(&words(&[1, 2, 3, 4, 5])).unwrap();
        assert_eq!(counters.system_time(), 1);
        assert_eq!(counters.cyclic_sent(), 2);
        assert_eq!(counters.cyclic_lost(), 3);
        assert_eq!(counters.acyclic_sent(), 4);
        assert_eq!(counters.acyclic_lost(), 5);
    }

    #[test]
    fn rejects_wrong_lengths() {
        assert!(AdsEtherCatState::try_from_slice(&[1]).is_err());
        assert!(AdsEtherCatSlaveState::try_from_slice(&[1]).is_err());
        assert!(AdsEtherCatIdentity::try_from_slice(&[0; 15]).is_err());
        assert_eq!(
            AdsEtherCatFrameCounters::try_from_slice(&[]),
            Err(AdsEtherCatError::UnexpectedLength {
                expected: 20,
                got: 0
            })
        );
    }
}
