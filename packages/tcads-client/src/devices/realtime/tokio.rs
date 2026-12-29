use crate::devices::tokio::{AdsDevice, AdsDeviceExt};
use std::time::Duration;
use tcads_core::{
    AdsError, AdsR0CpuLatency, AdsR0CpuSettings, AmsAddr, AmsNetId, AmsPort, IndexGroup,
    IndexOffset,
};

/// Reads CPU settings, load and latency from the TwinCAT Ring 0 real-time core (Port 200).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsRealtime {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsRealtime {
    /// Connects to the real-time core (Port 200) of an ADS device with the specified `net_id` using the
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

    /// Connects to the real-time core (Port 200) of an ADS device using the local AMS router at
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

    /// Connects to the real-time core (Port 200) of an ADS device on a remote AMS router.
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

    /// Creates a client for the real-time core (Port 200) given a Net ID.
    ///
    /// Use this when sharing an existing connection with other device clients.
    pub fn new(device: AdsDevice, net_id: AmsNetId) -> Self {
        Self {
            device,
            target: AmsAddr::new(net_id, AmsPort::R0_REALTIME),
        }
    }

    /// Reads how the target's CPU cores are shared between Windows and TwinCAT.
    pub async fn get_cpu_settings(&self) -> crate::Result<AdsR0CpuSettings> {
        let data = self
            .device
            .read(
                self.target,
                IndexGroup::R0_REALTIME_DEVICE_INFO,
                IndexOffset::R0_REALTIME_CPU_SETTINGS,
                AdsR0CpuSettings::LENGTH as u32,
            )
            .await?;

        Ok(AdsR0CpuSettings::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads the current real-time load in percent, the value TwinCAT XAE shows under
    /// SYSTEM > Real-Time > Online.
    ///
    /// Beckhoff does not document this request. It was found by comparing it with XAE under
    /// different loads on one TwinCAT 3.1.4026 system with a single real-time core. What it returns
    /// with several is unknown.
    pub async fn get_load(&self) -> crate::Result<u32> {
        let data = self
            .device
            .read(
                self.target,
                IndexGroup::R0_REALTIME_DEVICE_INFO,
                IndexOffset::R0_REALTIME_LOAD,
                4,
            )
            .await?;

        let bytes = data
            .as_slice()
            .try_into()
            .map_err(|_| AdsError::UnexpectedDataLength {
                expected: 4,
                got: data.len(),
            })?;

        Ok(u32::from_le_bytes(bytes))
    }

    /// Reads the current and highest real-time latency.
    ///
    /// The highest latency counts from the last reset, which any ADS client can trigger.
    pub async fn get_latency(&self) -> crate::Result<AdsR0CpuLatency> {
        self.read_latency(IndexOffset::R0_REALTIME_READ_LATENCY)
            .await
    }

    /// Resets the highest real-time latency and returns the values from before the reset.
    ///
    /// **Not tested yet**, neither the reset nor what it returns.
    pub async fn reset_latency(&self) -> crate::Result<AdsR0CpuLatency> {
        self.read_latency(IndexOffset::R0_REALTIME_RESET_LATENCY)
            .await
    }

    async fn read_latency(&self, offset: IndexOffset) -> crate::Result<AdsR0CpuLatency> {
        let data = self
            .device
            .read(
                self.target,
                IndexGroup::R0_REALTIME_DEVICE_INFO,
                offset,
                AdsR0CpuLatency::LENGTH as u32,
            )
            .await?;

        Ok(AdsR0CpuLatency::try_from_slice(&data).map_err(AdsError::from)?)
    }
}

impl AdsDeviceExt for AdsRealtime {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
