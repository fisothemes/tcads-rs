use super::shared;
use crate::devices::tokio::{AdsDevice, AdsDeviceExt};
use std::time::Duration;
use tcads_core::{
    AdsError, AdsPortInfo, AdsRemoteInfo, AdsReturnCode, AdsRouterInfo, AmsAddr, AmsNetId, AmsPort,
    IndexGroup, IndexOffset,
};

/// Reads the state of an AMS router (Port 1).
///
/// Reports the router's memory use, the ports registered on it, and the remotes it delivers to. Use
/// [`AdsSystemService::get_routes`](crate::devices::tokio::AdsSystemService::get_routes)
/// for the routes as they are configured.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsRouter {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsRouter {
    /// Connects to the AMS router (Port 1) of an ADS device with the specified `net_id` using the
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

    /// Connects to the AMS router (Port 1) of an ADS device using the local AMS router at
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

    /// Connects to the AMS router (Port 1) of an ADS device on a remote AMS router.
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

    /// Creates a client for the AMS router (Port 1) given a Net ID.
    ///
    /// Use this when sharing an existing connection with other device clients.
    pub fn new(device: AdsDevice, net_id: AmsNetId) -> Self {
        Self {
            device,
            target: AmsAddr::new(net_id, AmsPort::ADS_ROUTER),
        }
    }

    /// Reads the router's memory use and the number of ports, drivers, and transports.
    ///
    /// Routers that can't report 64-bit memory sizes are asked again for 32-bit ones.
    pub async fn get_info(&self) -> crate::Result<AdsRouterInfo> {
        let data = match self.read_info(AdsRouterInfo::LENGTH as u32).await {
            Err(crate::Error::AdsReturnCode(AdsReturnCode::AdsErrDeviceInvalidSize)) => {
                self.read_info(AdsRouterInfo::LENGTH_32 as u32).await?
            }
            result => result?,
        };

        Ok(AdsRouterInfo::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads every port registered on the router, sorted by port number.
    ///
    /// Two round trips: one to read the number of ports, one to read the ports.
    pub async fn get_ports(&self) -> crate::Result<Vec<AdsPortInfo>> {
        let mut capacity = shared::with_spare(self.get_info().await?.ports());

        loop {
            let data = self
                .device
                .read(
                    self.target,
                    IndexGroup::ROUTER_PORTS,
                    IndexOffset::ROUTER_PORTS_ALL,
                    shared::read_len(capacity, AdsPortInfo::LENGTH)?,
                )
                .await?;

            let mut ports = shared::parse_entries(&data, AdsPortInfo::LENGTH, |entry| {
                AdsPortInfo::try_from_slice(entry).map_err(AdsError::from)
            })?;

            // The router leaves out what doesn't fit without an error.
            if ports.len() >= capacity as usize {
                capacity = capacity.saturating_mul(2);
                continue;
            }

            ports.sort_unstable_by_key(AdsPortInfo::port);
            return Ok(ports);
        }
    }

    /// Reads every other Net ID this router delivers to: the routers of other targets, and I/O devices
    /// with a Net ID of their own, such as an EtherCAT master.
    ///
    /// Two round trips: one to read the number of remotes, one to read the remotes.
    /// Returns an empty `Vec` if there are none.
    pub async fn get_remotes(&self) -> crate::Result<Vec<AdsRemoteInfo>> {
        let count = self
            .device
            .read(
                self.target,
                IndexGroup::ROUTER_REMOTES,
                IndexOffset::ROUTER_REMOTES_COUNT,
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
                IndexGroup::ROUTER_REMOTES,
                IndexOffset::ROUTER_REMOTES_ALL,
                shared::read_len(shared::with_spare(count), AdsRemoteInfo::LENGTH)?,
            )
            .await?;

        shared::parse_entries(&data, AdsRemoteInfo::LENGTH, |entry| {
            AdsRemoteInfo::try_from_slice(entry).map_err(AdsError::from)
        })
    }

    async fn read_info(&self, len: u32) -> crate::Result<Vec<u8>> {
        self.device
            .read(
                self.target,
                IndexGroup::ROUTER_SYSTEM_INFO,
                IndexOffset::ROUTER_STATUS,
                len,
            )
            .await
    }
}

impl AdsDeviceExt for AdsRouter {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
