use super::shared;
use crate::devices::tokio::{AdsDevice, AdsDeviceExt};
use std::time::Duration;
use tcads_core::{AmsAddr, AmsLoggerMode, AmsNetId, AmsPort, IndexGroup, IndexOffset};

/// Starts and stops captures of ADS traffic with the AMS logger (Port 10502).
///
/// The logger is `TcAmsLog.exe`, part of the TwinCAT 3 ADS Monitor (TF6010). It only registers its
/// port while it runs, so start it on the target first. The console version `TcAmsLogCmd.exe` does
/// not register the port. Not to be confused with
/// [`AdsLogger`](crate::devices::tokio::AdsLogger), the TwinCAT system log on port 100.
///
/// The logger does not answer
/// [`read_state`](crate::devices::tokio::AdsDeviceExt::read_state) and
/// [`read_device_info`](crate::devices::tokio::AdsDeviceExt::read_device_info).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsAmsLogger {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsAmsLogger {
    /// Connects to the AMS logger (Port 10502) of an ADS device with the specified `net_id` using the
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
        let _ = device.get_mode().await?;
        Ok(device)
    }

    /// Connects to the AMS logger (Port 10502) of an ADS device using the local AMS router at
    /// `127.0.0.1:48898` and the Net ID obtained using [`AdsDevice::get_local_net_id`].
    ///
    /// See [`AdsDevice::connect`] for more details.
    pub async fn connect_local(timeout: impl Into<Option<Duration>>) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout).await?;
        let net_id = device.get_local_net_id().await?;
        let device = Self::new(device, net_id);
        let _ = device.get_mode().await?;
        Ok(device)
    }

    /// Connects to the AMS logger (Port 10502) of an ADS device on a remote AMS router.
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
        let _ = device.get_mode().await?;
        Ok(device)
    }

    /// Shuts down the underlying connection.
    ///
    /// See [`AdsDevice::shutdown`] for more details.
    pub async fn shutdown(&self) {
        self.device.shutdown().await
    }

    /// Creates a client for the AMS logger (Port 10502) given a Net ID.
    ///
    /// Use this when sharing an existing connection with other device clients.
    pub fn new(device: AdsDevice, net_id: AmsNetId) -> Self {
        Self {
            device,
            target: AmsAddr::new(net_id, AmsPort::AMS_LOGGER),
        }
    }

    /// Starts a capture with the settings the logger already has.
    ///
    /// The logger also accepts the command when it then fails to start, for example because it
    /// can't create the file. Check [`get_mode`](Self::get_mode) to be sure that it is capturing.
    ///
    /// The capture overwrites the file named by
    /// [`get_auto_save_file`](Self::get_auto_save_file).
    ///
    /// # Errors
    ///
    /// Fails with [`AdsErrDeviceInvalidState`](tcads_core::AdsReturnCode::AdsErrDeviceInvalidState)
    /// if the logger is already capturing.
    pub async fn start(&self) -> crate::Result<()> {
        self.write_mode(AmsLoggerMode::Run, "").await
    }

    /// Loads settings from a configuration file and starts a capture.
    ///
    /// `config_path` is an XML file on the target, in the format of the `TcAmsLogger.xml` next to
    /// `TcAmsLog.exe`. A file that does not exist is ignored without an error.
    /// See [`start`](Self::start) for more details.
    pub async fn start_with_config(&self, config_path: impl AsRef<str>) -> crate::Result<()> {
        self.write_mode(AmsLoggerMode::Run, config_path.as_ref())
            .await
    }

    /// Stops the capture.
    ///
    /// # Errors
    ///
    /// Fails with [`AdsErrDeviceInvalidState`](tcads_core::AdsReturnCode::AdsErrDeviceInvalidState)
    /// if the logger is not capturing.
    pub async fn stop(&self) -> crate::Result<()> {
        self.write_mode(AmsLoggerMode::Stop, "").await
    }

    /// Reads whether the logger is capturing.
    pub async fn get_mode(&self) -> crate::Result<AmsLoggerMode> {
        Ok(self.read_u32(IndexOffset::AMS_LOGGER_MODE).await?.into())
    }

    /// Reads the maximum size of a capture file in bytes.
    pub async fn get_file_size(&self) -> crate::Result<u32> {
        self.read_u32(IndexOffset::AMS_LOGGER_FILE_SIZE).await
    }

    /// Reads the size of the capture buffer in bytes.
    pub async fn get_buffer_size(&self) -> crate::Result<u32> {
        self.read_u32(IndexOffset::AMS_LOGGER_BUFFER_SIZE).await
    }

    /// Reads whether captures are saved under the
    /// [auto save name](Self::get_auto_save_file).
    pub async fn is_auto_save(&self) -> crate::Result<bool> {
        Ok(self.read_u32(IndexOffset::AMS_LOGGER_AUTO_SAVE).await? != 0)
    }

    /// Reads the name of the file captures are saved under.
    pub async fn get_auto_save_file(&self) -> crate::Result<String> {
        self.read_string(IndexOffset::AMS_LOGGER_AUTO_SAVE_FILE)
            .await
    }

    /// Reads the name of the last capture file.
    ///
    /// Fails if nothing was captured since the logger was started.
    pub async fn get_capture_file(&self) -> crate::Result<String> {
        self.read_string(IndexOffset::AMS_LOGGER_CAPTURE_FILE).await
    }

    async fn write_mode(&self, mode: AmsLoggerMode, config_path: &str) -> crate::Result<()> {
        self.device
            .write(
                self.target,
                IndexGroup::AMS_LOGGER,
                IndexOffset::AMS_LOGGER_MODE,
                shared::build_mode_request(mode, config_path),
            )
            .await
    }

    async fn read_u32(&self, offset: IndexOffset) -> crate::Result<u32> {
        let data = self
            .device
            .read(self.target, IndexGroup::AMS_LOGGER, offset, 4)
            .await?;
        shared::decode_u32_le(&data)
    }

    async fn read_string(&self, offset: IndexOffset) -> crate::Result<String> {
        let data = self
            .device
            .read(
                self.target,
                IndexGroup::AMS_LOGGER,
                offset,
                shared::MAX_PATH_LEN,
            )
            .await?;
        Ok(String::from_utf8_lossy(&data).trim_matches('\0').into())
    }
}

impl AdsDeviceExt for AdsAmsLogger {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
