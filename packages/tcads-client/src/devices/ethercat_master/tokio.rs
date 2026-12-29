use super::shared;
use crate::devices::tokio::{AdsDevice, AdsDeviceExt};
use std::time::Duration;
use tcads_core::{
    AdsError, AdsEtherCatFrameCounters, AdsEtherCatIdentity, AdsEtherCatSlaveState,
    AdsEtherCatState, AmsAddr, AmsNetId, AmsPort, IndexGroup, IndexOffset,
};

/// Reads the state of an EtherCAT master and its slaves (Port 65535), and requests new states.
///
/// Every EtherCAT master has a Net ID of its own, different from the one of the target. Use
/// [`AdsIo::get_devices`](crate::devices::tokio::AdsIo::get_devices) to find it.
///
/// **Only tested in simulation**, without real EtherCAT hardware. There, the master and its slaves
/// never leave [`Init`](AdsEtherCatState::Init), so state changes, slave errors, and lost frames
/// follow Beckhoff's documentation but have not been seen working.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsEtherCatMaster {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsEtherCatMaster {
    /// Connects to the EtherCAT master (Port 65535) of an ADS device with the specified `net_id` using the
    /// local AMS router.
    ///
    /// `net_id` is the Net ID of the I/O device, not of the target it belongs to.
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
        let _ = device.get_state().await?;
        Ok(device)
    }

    /// Connects to the EtherCAT master (Port 65535) of an ADS device on a remote AMS router.
    ///
    /// The `source` address must be pre-configured as a static route on the remote router.
    /// The `net_id` is the Net ID of the I/O device, not of the remote target.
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
        let _ = device.get_state().await?;
        Ok(device)
    }

    /// Shuts down the underlying connection.
    ///
    /// See [`AdsDevice::shutdown`] for more details.
    pub async fn shutdown(&self) {
        self.device.shutdown().await
    }

    /// Creates a client for the EtherCAT master (Port 65535) given a Net ID.
    ///
    /// Use this when sharing an existing connection with other device clients.
    pub fn new(device: AdsDevice, net_id: AmsNetId) -> Self {
        Self {
            device,
            target: AmsAddr::new(net_id, AmsPort::ETHERCAT_MASTER),
        }
    }

    /// Reads the current state of the master.
    pub async fn get_state(&self) -> crate::Result<AdsEtherCatState> {
        let data = self
            .read_group(
                IndexGroup::ETHERCAT_MASTER_STATE,
                IndexOffset::ETHERCAT_MASTER_CURRENT_STATE,
                AdsEtherCatState::LENGTH as u32,
            )
            .await?;

        Ok(AdsEtherCatState::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Requests a new state from the master. This affects every slave.
    ///
    /// Success only means that the master accepted the request. Check
    /// [`get_state`](Self::get_state) to find out if it reached the state.
    ///
    /// **Not tested on real hardware.** In simulation the request is accepted but nothing happens.
    ///
    /// # Safety of the machine
    ///
    /// Leaving [`Op`](AdsEtherCatState::Op) stops the outputs from being updated. Make sure the
    /// machine can handle that.
    pub async fn request_state(&self, state: AdsEtherCatState) -> crate::Result<()> {
        // The master takes the state as the index offset, not as data.
        self.device
            .write(
                self.target,
                IndexGroup::ETHERCAT_MASTER_STATE,
                IndexOffset::new(u16::from(state).into()),
                [],
            )
            .await
    }

    /// Reads the number of configured slaves.
    pub async fn get_slave_count(&self) -> crate::Result<u16> {
        let data = self
            .read_group(IndexGroup::ETHERCAT_SLAVE_COUNT, IndexOffset::ZERO, 2)
            .await?;
        shared::decode_u16_le(&data)
    }

    /// Reads the addresses of all configured slaves.
    ///
    /// Two round trips: one to read the number of slaves, one to read the addresses.
    pub async fn get_slave_addresses(&self) -> crate::Result<Vec<u16>> {
        let data = self
            .read_slaves(IndexGroup::ETHERCAT_SLAVE_ADDRESSES)
            .await?;
        shared::parse_pairs(&data, |pair| Ok(u16::from_le_bytes(pair)))
    }

    /// Reads the states of all configured slaves, in the order of
    /// [`get_slave_addresses`](Self::get_slave_addresses).
    ///
    /// Two round trips: one to read the number of slaves, one to read the states.
    pub async fn get_slave_states(&self) -> crate::Result<Vec<AdsEtherCatSlaveState>> {
        let data = self.read_slaves(IndexGroup::ETHERCAT_SLAVE_STATE).await?;
        shared::parse_pairs(&data, |pair| AdsEtherCatSlaveState::try_from_slice(&pair))
    }

    /// Reads the state of the slave with the given address.
    pub async fn get_slave_state(&self, address: u16) -> crate::Result<AdsEtherCatSlaveState> {
        let data = self
            .read_group(
                IndexGroup::ETHERCAT_SLAVE_STATE,
                IndexOffset::new(address.into()),
                AdsEtherCatSlaveState::LENGTH as u32,
            )
            .await?;

        Ok(AdsEtherCatSlaveState::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Requests a new state from the slave with the given address.
    ///
    /// Success only means that the request was accepted. Check
    /// [`get_slave_state`](Self::get_slave_state) to find out if the slave reached the state.
    ///
    /// **Not tested on real hardware.** In simulation only
    /// [`Init`](AdsEtherCatState::Init), the state the slave is already in, is accepted.
    pub async fn request_slave_state(
        &self,
        address: u16,
        state: AdsEtherCatState,
    ) -> crate::Result<()> {
        self.device
            .write(
                self.target,
                IndexGroup::ETHERCAT_SLAVE_STATE,
                IndexOffset::new(address.into()),
                state.to_bytes(),
            )
            .await
    }

    /// Reads the vendor, product code, revision, and serial number of the slave with the given
    /// address.
    pub async fn get_slave_identity(&self, address: u16) -> crate::Result<AdsEtherCatIdentity> {
        let data = self
            .read_group(
                IndexGroup::ETHERCAT_SLAVE_IDENTITY,
                IndexOffset::new(address.into()),
                AdsEtherCatIdentity::LENGTH as u32,
            )
            .await?;

        Ok(AdsEtherCatIdentity::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads how many frames the master sent and lost.
    ///
    /// **Not tested on real hardware.** In simulation the frame counts stay at `0`.
    pub async fn get_frame_counters(&self) -> crate::Result<AdsEtherCatFrameCounters> {
        let data = self
            .read_group(
                IndexGroup::ETHERCAT_FRAME_COUNTERS,
                IndexOffset::ZERO,
                AdsEtherCatFrameCounters::LENGTH as u32,
            )
            .await?;

        Ok(AdsEtherCatFrameCounters::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads two bytes for each configured slave.
    async fn read_slaves(&self, group: IndexGroup) -> crate::Result<Vec<u8>> {
        let count = self.get_slave_count().await?;
        if count == 0 {
            return Ok(Vec::new());
        }

        self.read_group(group, IndexOffset::ZERO, u32::from(count) * 2)
            .await
    }

    async fn read_group(
        &self,
        group: IndexGroup,
        offset: IndexOffset,
        len: u32,
    ) -> crate::Result<Vec<u8>> {
        self.device.read(self.target, group, offset, len).await
    }
}

impl AdsDeviceExt for AdsEtherCatMaster {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
