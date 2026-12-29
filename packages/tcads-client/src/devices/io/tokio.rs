use super::shared;
use crate::devices::tokio::{AdsDevice, AdsDeviceExt};
use std::time::Duration;
use tcads_core::{AdsIoDevice, AmsAddr, AmsNetId, AmsPort, IndexGroup, IndexOffset};

/// Lists the devices of the TwinCAT I/O configuration (Port 300).
///
/// The Net ID of an EtherCAT device is what
/// [`AdsEtherCatMaster`](crate::devices::tokio::AdsEtherCatMaster) needs to connect.
///
/// **Only tested in simulation**, with a single EtherCAT device and no real I/O hardware.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsIo {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsIo {
    /// Connects to the TwinCAT I/O driver (Port 300) of an ADS device with the specified `net_id` using the
    /// local AMS router.
    ///
    /// Use this when targeting a specific device on the same router that has a different AMS Net ID
    /// (e.g. a UMRT or specific PLC/IPC instance connected to the local AMS router).
    ///
    /// Performs a [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// to obtain a dynamically assigned source address from the local router.
    /// See [`AdsDevice::connect`] for more details.
    pub async fn connect(
        net_id: impl Into<AmsNetId>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout).await?;
        let device = Self::new(device, net_id.into());
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Connects to the TwinCAT I/O driver (Port 300) of an ADS device using the local AMS router at
    /// `127.0.0.1:48898` and the Net ID obtained using [`AdsDevice::get_local_net_id`].
    ///
    /// See [`AdsDevice::connect`] for more details.
    pub async fn connect_local(timeout: impl Into<Option<Duration>>) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout).await?;
        let net_id = device.get_local_net_id().await?;
        let device = Self::new(device, net_id);
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Connects to the TwinCAT I/O driver (Port 300) of an ADS device on a remote AMS router.
    ///
    /// The `source` address must be pre-configured as a static route on the remote router.
    /// The `net_id` is the Net ID of the remote target.
    ///
    /// The [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// is **not** performed. See [`AdsDevice::connect_remote`] for details.
    pub async fn connect_remote(
        addr: impl std::net::ToSocketAddrs,
        source: impl Into<AmsAddr>,
        net_id: impl Into<AmsNetId>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect_remote(addr, source, timeout).await?;
        let device = Self::new(device, net_id.into());
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Shuts down the underlying connection.
    ///
    /// See [`AdsDevice::shutdown`] for more details.
    pub async fn shutdown(&self) {
        self.device.shutdown().await
    }

    /// Creates a client for the TwinCAT I/O driver (Port 300) given a Net ID.
    ///
    /// Use this when sharing an existing connection with other device clients.
    pub fn new(device: AdsDevice, net_id: AmsNetId) -> Self {
        Self {
            device,
            target: AmsAddr::new(net_id, AmsPort::IO),
        }
    }

    /// Reads every device of the active I/O configuration.
    ///
    /// Two round trips for the IDs, and three for each device.
    /// Returns an empty `Vec` if there are no devices.
    pub async fn get_devices(&self) -> crate::Result<Vec<AdsIoDevice>> {
        let mut devices = Vec::new();
        for id in self.get_device_ids().await? {
            devices.push(self.get_device(id).await?);
        }
        Ok(devices)
    }

    /// Reads the IDs of every device of the active I/O configuration.
    pub async fn get_device_ids(&self) -> crate::Result<Vec<u16>> {
        let count = self
            .device
            .read(
                self.target,
                IndexGroup::IO_DEVICES,
                IndexOffset::IO_DEVICE_COUNT,
                4,
            )
            .await?;
        let count = shared::decode_u32_le(&count)?;

        if count == 0 {
            return Ok(Vec::new());
        }

        let data = self
            .device
            .read(
                self.target,
                IndexGroup::IO_DEVICES,
                IndexOffset::IO_DEVICE_IDS,
                shared::ids_len(count)?,
            )
            .await?;

        shared::parse_device_ids(&data)
    }

    /// Reads the name, Net ID, and type of a device.
    ///
    /// # Errors
    ///
    /// Fails with [`AdsErrDeviceInvalidGrp`](tcads_core::AdsReturnCode::AdsErrDeviceInvalidGrp)
    /// if there is no device with this ID.
    pub async fn get_device(&self, id: u16) -> crate::Result<AdsIoDevice> {
        let name = self
            .read_device(id, IndexOffset::IO_DEVICE_NAME, shared::MAX_NAME_LEN)
            .await?;
        let net_id = self
            .read_device(id, IndexOffset::IO_DEVICE_NET_ID, AmsNetId::LENGTH as u32)
            .await?;
        let device_type = self.read_device(id, IndexOffset::IO_DEVICE_TYPE, 2).await?;

        Ok(AdsIoDevice::new(
            id,
            shared::c_string(&name),
            AmsNetId::try_from_slice(&net_id)?,
            shared::decode_u16_le(&device_type)?,
        ))
    }

    async fn read_device(&self, id: u16, offset: IndexOffset, len: u32) -> crate::Result<Vec<u8>> {
        let group = IndexGroup::new(IndexGroup::IO_DEVICES.as_u32() + u32::from(id));
        self.device.read(self.target, group, offset, len).await
    }
}

impl AdsDeviceExt for AdsIo {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
