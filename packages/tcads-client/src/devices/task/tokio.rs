use super::shared;
use crate::devices::tokio::{AdsDevice, AdsDeviceExt};
use std::net::ToSocketAddrs;
use std::time::Duration;
use tcads_core::{AdsError, AdsTaskAccount, AmsAddr, AmsPort, IndexGroup, IndexOffset};

/// Reads the CPU time and cycle time of a TwinCAT real-time task.
///
/// Every task has its own port, such as `350` for the first PLC task. Find them with
/// [`AdsRouter::get_ports`](crate::devices::tokio::AdsRouter::get_ports): their type is
/// [`R0Task`](tcads_core::AdsPortType::R0Task) or
/// [`R0TaskInterface`](tcads_core::AdsPortType::R0TaskInterface).
///
/// Task ports do not report a useful ADS state, so
/// [`read_state`](AdsDeviceExt::read_state) returns [`Invalid`](tcads_core::AdsState::Invalid) even
/// while the task runs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsTask {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsTask {
    /// Connects to a task using its AMS address via the local AMS router.
    ///
    /// See [`AdsDevice::connect`] for more details.
    pub async fn connect(
        target: impl Into<AmsAddr>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout).await?;
        let device = Self::new(device, target.into());
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Connects to a task on the local system using its port. The Net ID is obtained using
    /// [`AdsDevice::get_local_net_id`].
    ///
    /// See [`AdsDevice::connect`] for more details.
    pub async fn connect_local(
        port: impl Into<AmsPort>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout).await?;
        let target = AmsAddr::new(device.get_local_net_id().await?, port);
        let device = Self::new(device, target);
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Connects to a task using a remote AMS router.
    ///
    /// The `source` address must be pre-configured as a static route on the remote router.
    ///
    /// The [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// is **not** performed. See [`AdsDevice::connect_remote`] for details.
    pub async fn connect_remote(
        addr: impl ToSocketAddrs,
        source: impl Into<AmsAddr>,
        target: impl Into<AmsAddr>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect_remote(addr, source, timeout).await?;
        let device = Self::new(device, target.into());
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Shuts down the underlying connection.
    ///
    /// See [`AdsDevice::shutdown`] for more details.
    pub async fn shutdown(&self) {
        self.device.shutdown().await
    }

    /// Creates a client for the task with the given AMS address.
    ///
    /// Use this when sharing an existing connection with other device clients.
    pub fn new(device: AdsDevice, target: AmsAddr) -> Self {
        Self { device, target }
    }

    /// Reads how often the task ran and how much CPU time it used.
    ///
    /// The values count up. To get the load of the task, read twice and divide the CPU time
    /// [`since`](AdsTaskAccount::since) the first read by the time that passed.
    ///
    /// Fails on a PLC runtime port such as `851`. Use the port of its task instead.
    pub async fn get_account(&self) -> crate::Result<AdsTaskAccount> {
        let data = self
            .device
            .read(
                self.target,
                IndexGroup::TASK_DATA,
                IndexOffset::ZERO,
                AdsTaskAccount::LENGTH as u32,
            )
            .await?;

        Ok(AdsTaskAccount::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads the configured cycle times.
    ///
    /// A task port returns one, which is `0` for a task without a fixed cycle. A port of a module with
    /// several contexts, such as a PLC runtime (`851`), should return one for each. Only ports with one
    /// context were tested.
    pub async fn get_cycle_times(&self) -> crate::Result<Vec<Duration>> {
        let data = self
            .device
            .read(
                self.target,
                IndexGroup::DEVICE_CONTEXT_DATA,
                IndexOffset::DEVICE_CONTEXT_CYCLE_TIMES,
                shared::CYCLE_TIMES_LEN,
            )
            .await?;

        shared::parse_cycle_times(&data)
    }
}

impl AdsDeviceExt for AdsTask {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
