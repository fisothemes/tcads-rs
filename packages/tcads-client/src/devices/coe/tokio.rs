use super::shared;
use crate::devices::tokio::{AdsDevice, AdsDeviceExt};
use std::net::ToSocketAddrs;
use std::time::Duration;
use tcads_core::{
    AdsCoeEntryInfo, AdsCoeObjectInfo, AdsCoeObjectList, AdsError, AmsAddr, AmsNetId, IndexGroup,
    IndexOffset,
};

/// Reads and writes the parameters of an EtherCAT device through CoE (CANopen over EtherCAT).
///
/// The parameters are kept in an object dictionary. Each object has an index and one or more entries
/// with a subindex, usually written as `0x1018:01`. The manual of the device lists them.
///
/// One client is for one device. It is reached through its EtherCAT master, with its EtherCAT address
/// as the port. Find both with [`AdsIo`](crate::devices::tokio::AdsIo) and
/// [`AdsEtherCatMaster`](crate::devices::tokio::AdsEtherCatMaster).
///
/// **Not tested with an EtherCAT slave.** It was tested with the object dictionary of TwinCAT's EAP
/// device, which answers the same requests. Slaves can be slower, support less, and answer with other
/// errors. Please report what does not work.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsCoe {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsCoe {
    /// Connects to the device with the EtherCAT `address` using the local AMS router.
    ///
    /// `net_id` is the Net ID of the EtherCAT master, not of the target it belongs to. This does not
    /// check if the device exists.
    ///
    /// Performs a [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// to obtain a dynamically assigned source address from the local router.
    /// See [`AdsDevice::connect`] for more details.
    pub async fn connect(
        net_id: impl Into<AmsNetId>,
        address: u16,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout).await?;
        Ok(Self::new(device, net_id.into(), address))
    }

    /// Connects to the device with the EtherCAT `address` using a remote AMS router.
    ///
    /// The `source` address must be pre-configured as a static route on the remote router.
    /// `net_id` is the Net ID of the EtherCAT master, not of the remote target. This does not check if
    /// the device exists.
    ///
    /// The [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// is **not** performed. See [`AdsDevice::connect_remote`] for details.
    pub async fn connect_remote(
        addr: impl ToSocketAddrs,
        source: impl Into<AmsAddr>,
        net_id: impl Into<AmsNetId>,
        address: u16,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect_remote(addr, source, timeout).await?;
        Ok(Self::new(device, net_id.into(), address))
    }

    /// Shuts down the underlying connection.
    ///
    /// See [`AdsDevice::shutdown`] for more details.
    pub async fn shutdown(&self) {
        self.device.shutdown().await
    }

    /// Creates a client for the device with the EtherCAT `address`, given the Net ID of its master.
    ///
    /// Use this when sharing an existing connection with other device clients.
    pub fn new(device: AdsDevice, net_id: AmsNetId, address: u16) -> Self {
        Self {
            device,
            target: AmsAddr::new(net_id, address),
        }
    }

    /// Reads an entry, up to `max_len` bytes.
    ///
    /// Numbers are in little-endian. The entry with subindex `0` of an array or a record is a `u8` with
    /// the highest subindex.
    ///
    /// The EAP device fails with
    /// [`AdsErrDeviceInvalidSize`](tcads_core::AdsReturnCode::AdsErrDeviceInvalidSize) if `max_len` is
    /// too small.
    pub async fn read_entry(
        &self,
        index: u16,
        subindex: u8,
        max_len: u32,
    ) -> crate::Result<Vec<u8>> {
        self.device
            .read(
                self.target,
                IndexGroup::COE_SDO,
                shared::entry_offset(index, subindex),
                max_len,
            )
            .await
    }

    /// Reads all entries of an object at once, up to `max_len` bytes (complete access).
    ///
    /// The entries follow each other, starting with subindex `0`, which takes 2 bytes here. Not every
    /// device supports this.
    pub async fn read_object(&self, index: u16, max_len: u32) -> crate::Result<Vec<u8>> {
        self.device
            .read(
                self.target,
                IndexGroup::COE_SDO,
                shared::entry_offset(index, 0) | IndexOffset::COE_COMPLETE_ACCESS,
                max_len,
            )
            .await
    }

    /// Writes an entry. `data` must have the length of the entry, and numbers are in little-endian.
    ///
    /// **Know what the entry does before you write to it.** It can change how a machine behaves, and
    /// some devices store it permanently. [`get_entry_info`](Self::get_entry_info) says in which
    /// EtherCAT states it can be written.
    pub async fn write_entry(
        &self,
        index: u16,
        subindex: u8,
        data: impl AsRef<[u8]>,
    ) -> crate::Result<()> {
        self.device
            .write(
                self.target,
                IndexGroup::COE_SDO,
                shared::entry_offset(index, subindex),
                data.as_ref(),
            )
            .await
    }

    /// Writes all entries of an object at once (complete access), in the layout that
    /// [`read_object`](Self::read_object) returns.
    ///
    /// The warning of [`write_entry`](Self::write_entry) applies here as well. Not every device supports
    /// this.
    pub async fn write_object(&self, index: u16, data: impl AsRef<[u8]>) -> crate::Result<()> {
        self.device
            .write(
                self.target,
                IndexGroup::COE_SDO,
                shared::entry_offset(index, 0) | IndexOffset::COE_COMPLETE_ACCESS,
                data.as_ref(),
            )
            .await
    }

    /// Lists the indexes of the objects the device has.
    pub async fn get_objects(&self, list: AdsCoeObjectList) -> crate::Result<Vec<u16>> {
        let data = self
            .device
            .read(
                self.target,
                IndexGroup::COE_SDO_INFO_LIST,
                shared::entry_offset(list.into(), 0),
                shared::MAX_LIST_LEN,
            )
            .await?;

        Ok(shared::parse_object_list(&data))
    }

    /// Reads the name and type of an object.
    pub async fn get_object_info(&self, index: u16) -> crate::Result<AdsCoeObjectInfo> {
        let data = self
            .device
            .read(
                self.target,
                IndexGroup::COE_SDO_INFO_OBJECT,
                shared::entry_offset(index, 0),
                shared::MAX_INFO_LEN,
            )
            .await?;

        Ok(AdsCoeObjectInfo::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads the name, type and access rights of an entry.
    pub async fn get_entry_info(&self, index: u16, subindex: u8) -> crate::Result<AdsCoeEntryInfo> {
        let data = self
            .device
            .read(
                self.target,
                IndexGroup::COE_SDO_INFO_ENTRY,
                shared::entry_offset(index, subindex),
                shared::MAX_INFO_LEN,
            )
            .await?;

        Ok(AdsCoeEntryInfo::try_from_slice(&data).map_err(AdsError::from)?)
    }
}

impl AdsDeviceExt for AdsCoe {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
