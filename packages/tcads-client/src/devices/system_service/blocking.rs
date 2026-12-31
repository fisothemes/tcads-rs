use super::shared;
use crate::devices::blocking::{AdsDevice, AdsDeviceExt};
use chrono::{DateTime, NaiveDateTime, Utc};
use std::net::Ipv4Addr;
use std::time::Duration;
use tcads_core::{
    AdsError, AdsFileEntry, AdsFileFlags, AdsFileHandle, AdsFilePathType, AdsFileSeekOrigin,
    AdsFileStatus, AdsIpAddressInfo, AdsNetworkAdapter, AdsOsType, AdsOsVersion, AdsProductVersion,
    AdsReturnCode, AdsRouteFlags, AdsRouteInfo, AdsState, AdsSystemState, AdsTargetType,
    AdsTimeZoneInfo, AmsAddr, AmsNetId, AmsPort, Guid, IndexGroup, IndexOffset, WinRegistryHive,
    WinRegistryValue, WinRegistryValueType, WindowsFileTime,
};

/// Interacts with the TwinCAT System Service (Port 10000).
///
/// Provides host OS control, CPU core isolation, remote file access,
/// process execution, and Windows Registry management.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsSystemService {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsSystemService {
    /// Connects to the TwinCAT System Service (Port 10000) of an ADS device with the specified
    /// `net_id` using the local AMS router.
    ///
    /// Use this when targeting a specific device on the same router that has a different AMS Net ID
    /// (e.g. a UMRT or specific PLC/IPC instance connected to the local AMS router).
    ///
    /// Performs a [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// to obtain a dynamically assigned source address from the local router.
    /// See [`AdsDevice::connect`] for more details.
    pub fn connect(
        net_id: impl Into<AmsNetId>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout)?;
        let device = Self::new(device, net_id.into());
        let _ = device.read_state()?;
        Ok(device)
    }

    /// Connects to the TwinCAT System Service (Port 10000) of an ADS device using the local
    /// AMS router at `127.0.0.1:48898` and the Net ID obtained using [`AdsDevice::get_local_net_id`].
    ///
    /// See [`AdsDevice::connect`] for more details.
    pub fn connect_local(timeout: impl Into<Option<Duration>>) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout)?;
        let net_id = device.get_local_net_id()?;
        let device = Self::new(device, net_id);
        let _ = device.read_state()?;
        Ok(device)
    }

    /// Connects to the TwinCAT System Service (Port 10000) of an ADS device on a remote AMS router.
    ///
    /// The `source` address must be pre-configured as a static route on the remote router.
    /// The `net_id` is the Net ID of the remote target.
    ///
    /// The [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// is **not** performed. See [`AdsDevice::connect_remote`] for details.
    pub fn connect_remote(
        addr: impl std::net::ToSocketAddrs,
        source: impl Into<AmsAddr>,
        net_id: impl Into<AmsNetId>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect_remote(addr, source, timeout)?;
        let device = Self::new(device, net_id.into());
        let _ = device.read_state()?;
        Ok(device)
    }

    /// Shuts down the underlying connection.
    ///
    /// See [`AdsDevice::shutdown`] for more details.
    pub fn shutdown(&self) -> crate::Result<()> {
        self.device.shutdown()
    }

    /// Creates a TwinCAT System Service (Port 10000) ADS device given a Net ID.
    ///
    /// Use this when sharing an existing connection with other device clients.
    pub fn new(device: AdsDevice, net_id: AmsNetId) -> Self {
        Self {
            device,
            target: AmsAddr::new(net_id, AmsPort::SYSTEM_SERVICE),
        }
    }

    /// Sets the TwinCAT system to Config Mode.
    pub fn set_config_mode(&self) -> crate::Result<()> {
        self.write_control(AdsState::Reconfig, 0)
    }

    /// Sets the TwinCAT system to Run Mode.
    pub fn set_run_mode(&self) -> crate::Result<()> {
        self.write_control(AdsState::Reset, 0)
    }

    /// Instructs the ADS device's host operating system to shut down.
    pub fn shutdown_host_os(&self, timeout: Duration) -> crate::Result<()> {
        let timeout: u32 = timeout.as_secs() as u32;
        self.device
            .write_control(self.target, AdsState::Shutdown, 0, timeout.to_le_bytes())
    }

    /// Instructs the ADS device's host operating system to restart.
    pub fn restart_host_os(&self, timeout: Duration) -> crate::Result<()> {
        let timeout: u32 = timeout.as_secs() as u32;
        self.device
            .write_control(self.target, AdsState::Shutdown, 1, timeout.to_le_bytes())
    }

    /// Instructs the ADS device's host operating system to abort the shutdown process.
    pub fn abort_host_os_shutdown(&self) -> crate::Result<()> {
        self.device
            .write_control(self.target, AdsState::PowerGood, 0, [])
    }

    /// Configures the number of shared CPU cores on the target device's host machine.
    pub fn set_host_shared_cores(&self, shared_cores: u32) -> crate::Result<()> {
        self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_SET_NUM_PROC,
            IndexOffset::ZERO,
            0,
            shared_cores.to_le_bytes(),
        )?;
        Ok(())
    }

    /// Starts a new process on the host machine of the ADS device.
    ///
    /// `dir` is the working directory of the process. `args` are the command-line arguments passed
    /// to it. `is_hidden` indicates whether the process starts without a user interface.
    ///
    /// Fails with [`ProgramNotFound`](crate::Error::ProgramNotFound) if `app` does not exist.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use tcads_client::devices::blocking::AdsSystemService;
    /// # fn main() -> tcads_client::Result<()> {
    /// # let device = AdsSystemService::connect_local(None)?;
    /// device.start_process_on_host(
    ///     "C:/Windows/Notepad.exe",
    ///     "C:/TwinCAT/3.1/Target",
    ///     "StaticRoutes.xml",
    ///     false
    /// )?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn start_process_on_host(
        &self,

        app: impl AsRef<str>,
        dir: impl AsRef<str>,
        args: impl AsRef<str>,
        is_hidden: bool,
    ) -> crate::Result<()> {
        let app = app.as_ref();
        let dir = dir.as_ref();
        let args = args.as_ref();

        let data = shared::build_start_host_process_request(app, dir, args)?;

        let offset = if is_hidden {
            IndexOffset::SYSTEM_SERVICE_START_PROCESS_HIDDEN
        } else {
            IndexOffset::ZERO
        };

        self.device
            .write(
                self.target,
                IndexGroup::SYSTEM_SERVICE_START_PROCESS,
                offset,
                data,
            )
            .map_err(|err| shared::start_process_error(err, app))
    }

    /// Reads the System Service's product version.
    pub fn get_product_version(&self) -> crate::Result<AdsProductVersion> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_PRODUCT_VERSION,
            IndexOffset::ZERO,
            AdsProductVersion::MIN_LENGTH as u32,
        )?;

        Ok(AdsProductVersion::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads the ADS device's current UTC system time.
    pub fn get_time_utc(&self) -> crate::Result<DateTime<Utc>> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TIME_SERVICES,
            IndexOffset::SYSTEM_SERVICE_TIME_UTC,
            WindowsFileTime::LENGTH as u32,
        )?;

        let ft = WindowsFileTime::try_from_slice(&data).map_err(AdsError::from)?;
        Ok(ft.to_datetime())
    }

    /// Sets the ADS device's UTC system time.
    pub fn set_time_utc(&self, time: DateTime<Utc>) -> crate::Result<()> {
        let ft = WindowsFileTime::from_datetime(time);
        self.device.write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TIME_SERVICES,
            IndexOffset::SYSTEM_SERVICE_TIME_UTC,
            ft.to_bytes(),
        )
    }

    /// Reads the ADS device's current local system time.
    pub fn get_time_local(&self) -> crate::Result<NaiveDateTime> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TIME_SERVICES,
            IndexOffset::SYSTEM_SERVICE_TIME_LOCAL,
            WindowsFileTime::LENGTH as u32,
        )?;

        let ft = WindowsFileTime::try_from_slice(&data).map_err(AdsError::from)?;
        Ok(ft.to_naive_datetime())
    }

    /// Sets the ADS device's local system time.
    pub fn set_time_local(&self, time: NaiveDateTime) -> crate::Result<()> {
        let ft = WindowsFileTime::from_naive_datetime(time);
        self.device.write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TIME_SERVICES,
            IndexOffset::SYSTEM_SERVICE_TIME_LOCAL,
            ft.to_bytes(),
        )
    }

    /// Reads the System Service's overall runtime status (ADS state, device state,
    /// restart count, version, platform, OS type, flags, and timeout).
    pub fn get_system_state(&self) -> crate::Result<AdsSystemState> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_STATE,
            IndexOffset::ZERO,
            AdsSystemState::LENGTH as u32,
        )?;

        Ok(AdsSystemState::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Retrieves information about the target device's host hardware, operating system, and
    /// TwinCAT installation as an XML string.
    pub fn get_target_info(&self) -> crate::Result<String> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_XML,
            4,
        )?;

        let len = shared::decode_u32_le(&data)?;

        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_XML,
            len,
        )?;

        Ok(String::from_utf8_lossy(&data).trim_matches('\0').into())
    }

    /// Reads the target device category (PC, CX, BC, or BX).
    pub fn get_target_type(&self) -> crate::Result<AdsTargetType> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_TYPE,
            AdsTargetType::LENGTH as u32,
        )?;

        Ok(AdsTargetType::from(shared::decode_u32_le(&data)?))
    }

    /// Reads the target platform name.
    pub fn get_target_platform(&self) -> crate::Result<String> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_PLATFORM,
            64,
        )?;

        Ok(String::from_utf8_lossy(&data).trim_matches('\0').into())
    }

    /// Reads the currently loaded project's GUID.
    pub fn get_target_project_guid(&self) -> crate::Result<Guid> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_PROJECT_GUID,
            Guid::LENGTH as u32,
        )?;

        Ok(Guid::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads the currently loaded project's version GUID.
    pub fn get_target_project_version_guid(&self) -> crate::Result<Guid> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_PROJECT_VERSION_GUID,
            Guid::LENGTH as u32,
        )?;

        Ok(Guid::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads the currently loaded project's name.
    pub fn get_target_project_name(&self) -> crate::Result<String> {
        let data = &self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_PROJECT_NAME,
            4,
        )?;

        let len = shared::decode_u32_le(data)?;

        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_PROJECT_NAME,
            len,
        )?;

        Ok(String::from_utf8_lossy(&data).trim_matches('\0').into())
    }

    /// Reads the target's self-signed certificate fingerprint.
    pub fn get_target_fingerprint(&self) -> crate::Result<String> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_CERT_FINGERPRINT,
            129,
        )?;

        Ok(String::from_utf8_lossy(&data).trim_matches('\0').into())
    }

    /// Opens a file on the ADS device's host machine and returns a file handle.
    pub fn open_file(
        &self,
        path: impl AsRef<str>,
        path_type: AdsFilePathType,
        flags: AdsFileFlags,
    ) -> crate::Result<AdsFileHandle> {
        let offset = shared::open_offset(&[path.as_ref()], path_type, flags);

        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FOPEN,
            offset,
            AdsFileHandle::LENGTH as u32,
            path.as_ref().as_bytes(),
        )?;

        Ok(AdsFileHandle::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Closes a file handle created a [`open_file`](Self::open_file) call.
    pub fn close_file(&self, handle: AdsFileHandle) -> crate::Result<()> {
        self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FCLOSE,
            IndexOffset::new(handle.into()),
            0,
            [],
        )?;

        Ok(())
    }

    /// Reads the contents of a file on the ADS device's host machine into a buffer and returns the
    /// number of bytes read.
    pub fn read_file(&self, handle: AdsFileHandle, buf: &mut [u8]) -> crate::Result<usize> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FREAD,
            IndexOffset::new(handle.as_u32()),
            buf.len() as u32,
            [],
        )?;

        let n = data.len().min(buf.len());
        buf[..n].copy_from_slice(&data[..n]);
        Ok(n)
    }

    /// Writes data to a file on the ADS device's host machine. Returns the number of bytes written.
    pub fn write_file(&self, handle: AdsFileHandle, data: &[u8]) -> crate::Result<usize> {
        let resp = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FWRITE,
            IndexOffset::new(handle.as_u32()),
            4,
            data,
        )?;

        Ok(shared::decode_u32_le(&resp)? as usize)
    }

    /// Sets an open file's position, relative to `origin`.
    pub fn seek_file(
        &self,
        handle: AdsFileHandle,
        pos: i32,
        origin: AdsFileSeekOrigin,
    ) -> crate::Result<()> {
        let mut data = Vec::with_capacity(8);
        data.extend_from_slice(&pos.to_le_bytes());
        data.extend_from_slice(&origin.as_u32().to_le_bytes());

        self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FSEEK,
            IndexOffset::new(handle.as_u32()),
            0,
            data,
        )?;
        Ok(())
    }

    /// Reads an open file's current position.
    pub fn tell_file(&self, handle: AdsFileHandle) -> crate::Result<u32> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FTELL,
            IndexOffset::new(handle.as_u32()),
            4,
            [],
        )?;

        shared::decode_u32_le(&data)
    }

    /// Returns `true` if an open file's position is at end-of-file.
    pub fn is_file_eof(&self, handle: AdsFileHandle) -> crate::Result<bool> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FEOF,
            IndexOffset::new(handle.as_u32()),
            4,
            [],
        )?;

        Ok(shared::decode_u32_le(&data)? != 0)
    }

    /// Deletes a file on the ADS device's host machine.
    pub fn delete_file(
        &self,
        path: impl AsRef<str>,
        path_type: AdsFilePathType,
    ) -> crate::Result<()> {
        let offset = shared::open_offset(&[path.as_ref()], path_type, AdsFileFlags::empty());

        self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FDELETE,
            offset,
            0,
            path.as_ref().as_bytes(),
        )?;
        Ok(())
    }

    /// Renames or moves a file on the ADS device's host machine.
    pub fn rename_file(
        &self,
        from: impl AsRef<str>,
        to: impl AsRef<str>,
        path_type: AdsFilePathType,
    ) -> crate::Result<()> {
        let (from, to) = (from.as_ref(), to.as_ref());
        let offset = shared::open_offset(&[from, to], path_type, AdsFileFlags::empty());
        let data = shared::build_rename_or_copy_request(from, to)?;

        self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FRENAME,
            offset,
            0,
            data,
        )?;
        Ok(())
    }

    /// Copies a file on the ADS device's host machine.
    pub fn copy_file(
        &self,
        from: impl AsRef<str>,
        to: impl AsRef<str>,
        path_type: AdsFilePathType,
    ) -> crate::Result<()> {
        let (from, to) = (from.as_ref(), to.as_ref());
        let offset = shared::open_offset(&[from, to], path_type, AdsFileFlags::empty());
        let data = shared::build_rename_or_copy_request(from, to)?;

        self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FCOPY,
            offset,
            0,
            data,
        )?;
        Ok(())
    }

    /// Reads a file's status (size, timestamps, attributes).
    pub fn get_file_status(
        &self,
        path: impl AsRef<str>,
        path_type: AdsFilePathType,
    ) -> crate::Result<AdsFileStatus> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FGETSTATUS,
            shared::path_offset(path.as_ref(), path_type),
            AdsFileStatus::LENGTH as u32,
            path.as_ref().as_bytes(),
        )?;

        Ok(AdsFileStatus::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Creates a directory on the ADS device's host machine.
    pub fn create_dir(
        &self,
        path: impl AsRef<str>,
        path_type: AdsFilePathType,
    ) -> crate::Result<()> {
        self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_MKDIR,
            shared::path_offset(path.as_ref(), path_type),
            0,
            path.as_ref().as_bytes(),
        )?;
        Ok(())
    }

    /// Removes a directory on the ADS device's host machine.
    pub fn remove_dir(
        &self,
        path: impl AsRef<str>,
        path_type: AdsFilePathType,
    ) -> crate::Result<()> {
        self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_RMDIR,
            shared::path_offset(path.as_ref(), path_type),
            0,
            path.as_ref().as_bytes(),
        )?;
        Ok(())
    }

    /// Reads the network adapters of the target with their IPv4 settings.
    ///
    /// Adapters that are not connected are included, without an address.
    ///
    /// Only tested on a Windows target. An adapter with several addresses has not been seen yet.
    /// [`get_ip_addresses`](Self::get_ip_addresses) is the better choice if that matters.
    pub fn get_network_adapters(&self) -> crate::Result<Vec<AdsNetworkAdapter>> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_IP_HELPER,
            IndexOffset::SYSTEM_SERVICE_IP_HELPER_ADAPTERS,
            shared::MAX_NETWORK_LEN,
        )?;

        Ok(AdsNetworkAdapter::parse_all(&data).map_err(AdsError::from)?)
    }

    /// Reads the IPv4 addresses in use on the target, including the loopback address.
    ///
    /// Only tested on a Windows target.
    pub fn get_ip_addresses(&self) -> crate::Result<Vec<AdsIpAddressInfo>> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_IP_HELPER,
            IndexOffset::SYSTEM_SERVICE_IP_HELPER_ADDRESSES,
            shared::MAX_NETWORK_LEN,
        )?;

        shared::parse_ip_addresses(&data)
    }

    /// Looks up the IPv4 address of a host name from the target.
    ///
    /// The target asks its own DNS server, so the answer can differ from a lookup on this machine.
    /// It returns a single address even if the name has several.
    ///
    /// # Errors
    ///
    /// Fails with [`AdsErrDeviceNotFound`](tcads_core::AdsReturnCode::AdsErrDeviceNotFound) if the
    /// name is not known.
    pub fn resolve_host_name(&self, name: impl AsRef<str>) -> crate::Result<Ipv4Addr> {
        let mut request = name.as_ref().as_bytes().to_vec();
        request.push(0);

        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_IP_HELPER,
            IndexOffset::SYSTEM_SERVICE_IP_HELPER_RESOLVE_HOST_NAME,
            4,
            request,
        )?;

        shared::decode_ipv4(&data)
    }

    /// Reads the size of an open file in bytes.
    pub fn get_file_size(&self, handle: AdsFileHandle) -> crate::Result<u32> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FGETSIZE_BY_HANDLE,
            IndexOffset::new(handle.as_u32()),
            4,
            [],
        )?;

        shared::decode_u32_le(&data)
    }

    /// Reads the next line of an open file, including its line break.
    ///
    /// Text that is not valid UTF-8 is not kept as it is. Use [`read_file`](Self::read_file) for files
    /// in another encoding.
    ///
    /// A line that does not fit in `max_len` bytes, counting a null terminator, is returned in
    /// parts. Returns `None` at the end of the file.
    pub fn read_file_line(
        &self,
        handle: AdsFileHandle,
        max_len: u32,
    ) -> crate::Result<Option<String>> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FGETS,
            IndexOffset::new(handle.as_u32()),
            max_len,
            [],
        )?;

        Ok((!data.is_empty()).then(|| shared::c_string(&data)))
    }

    /// Writes everything still buffered for an open file to disk.
    pub fn flush_file(&self, handle: AdsFileHandle) -> crate::Result<()> {
        self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FFLUSH,
            IndexOffset::new(handle.as_u32()),
            0,
            [],
        )?;
        Ok(())
    }

    /// Reads the MD5 hash of a file on the ADS device's host machine.
    pub fn get_file_md5(
        &self,
        path: impl AsRef<str>,
        path_type: AdsFilePathType,
    ) -> crate::Result<[u8; 16]> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FGETMD5HASH,
            shared::path_offset(path.as_ref(), path_type),
            16,
            path.as_ref().as_bytes(),
        )?;

        data.as_slice().try_into().map_err(|_| {
            AdsError::UnexpectedDataLength {
                expected: 16,
                got: data.len(),
            }
            .into()
        })
    }

    /// Reads the CRC-32 (as used by ZIP and PNG) of a file on the ADS device's host machine.
    pub fn get_file_crc32(
        &self,
        path: impl AsRef<str>,
        path_type: AdsFilePathType,
    ) -> crate::Result<u32> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FGENERATE_CRC,
            shared::path_offset(path.as_ref(), path_type),
            4,
            path.as_ref().as_bytes(),
        )?;

        shared::decode_u32_le(&data)
    }

    /// Lists the files and directories that match `pattern`, e.g. `C:/Logs/*.txt`.
    ///
    /// Wildcards only work in the last part of the path. One round trip for each entry.
    /// Returns an empty `Vec` if nothing matches or the directory does not exist.
    ///
    /// On Windows CE, only [`AdsFilePathType::Generic`] finds names with characters other than ASCII.
    pub fn find_files(
        &self,
        pattern: impl AsRef<str>,
        path_type: AdsFilePathType,
    ) -> crate::Result<Vec<AdsFileEntry>> {
        // Windows CE ignores the base location if the UTF-8 flag is set.
        let is_windows_ce = path_type != AdsFilePathType::Generic
            && self
                .get_system_state()
                .is_ok_and(|state| state.os_type() == AdsOsType::WindowsCe);
        let offset = shared::find_offset(path_type, is_windows_ce);
        let Some(first) = self.find_file(offset, pattern.as_ref().as_bytes())? else {
            return Ok(Vec::new());
        };

        let handle = first.handle();
        let mut entries = vec![first];

        let result = loop {
            match self.find_file(IndexOffset::new(handle.as_u32()), &[]) {
                Ok(Some(entry)) => entries.push(entry),
                Ok(None) => break Ok(entries),
                Err(err) => break Err(err),
            }
        };

        // The search stays open on the target until its handle is closed.
        let closed = self.close_file(handle);
        let entries = result?;
        closed?;
        Ok(entries)
    }

    fn find_file(
        &self,
        offset: IndexOffset,
        pattern: &[u8],
    ) -> crate::Result<Option<AdsFileEntry>> {
        let result = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_FFILEFIND,
            offset,
            AdsFileEntry::LENGTH as u32,
            pattern,
        );

        match shared::end_of_list(result, AdsReturnCode::AdsErrDeviceNotFound)? {
            Some(data) => Ok(Some(
                AdsFileEntry::try_from_slice(&data).map_err(AdsError::from)?,
            )),
            None => Ok(None),
        }
    }

    /// Reads the routes configured on the target.
    ///
    /// One round trip for each route. See
    /// [`AdsRouter::get_remotes`](crate::devices::blocking::AdsRouter::get_remotes) for the
    /// connections the router has.
    pub fn get_routes(&self) -> crate::Result<Vec<AdsRouteInfo>> {
        let mut routes = Vec::new();

        loop {
            let result = self.device.read(
                self.target,
                IndexGroup::SYSTEM_SERVICE_ENUM_REMOTE,
                IndexOffset::new(routes.len() as u32),
                shared::MAX_ENTRY_LEN,
            );

            match shared::end_of_list(result, AdsReturnCode::AdsErrDeviceNoMoreHdls)? {
                Some(data) => {
                    routes.push(AdsRouteInfo::try_from_slice(&data).map_err(AdsError::from)?)
                }
                None => return Ok(routes),
            }
        }
    }

    /// Adds a route to the target, so that `net_id` can be reached at `address` through ADS over TCP.
    ///
    /// An existing route with the same `name` is replaced, unless `flags` has
    /// [`NO_OVERRIDE`](AdsRouteFlags::NO_OVERRIDE). Then the request fails with
    /// [`AdsErrDeviceExists`](AdsReturnCode::AdsErrDeviceExists).
    ///
    /// The route is stored on the target and still there after a restart, unless `flags` has
    /// [`TEMPORARY`](AdsRouteFlags::TEMPORARY). Set [`DYNAMIC`](AdsRouteFlags::DYNAMIC) if `address`
    /// is a host name.
    ///
    /// This adds only one direction. The other device needs a route back to the target.
    ///
    /// # Security
    ///
    /// The other device gets full ADS access to the target, which includes its files and
    /// processes. The connection is not encrypted.
    ///
    /// # Errors
    ///
    /// Fails with [`AdsErrClientInvalidParm`](AdsReturnCode::AdsErrClientInvalidParm) without
    /// sending anything if a text is empty or has a null character, or if `flags` has
    /// [`TLS`](AdsRouteFlags::TLS), [`MQTT`](AdsRouteFlags::MQTT) or
    /// [`REMOTE_NET_ID`](AdsRouteFlags::REMOTE_NET_ID). Such routes are not supported yet.
    pub fn add_route(
        &self,
        name: impl AsRef<str>,
        net_id: impl Into<AmsNetId>,
        address: impl AsRef<str>,
        flags: AdsRouteFlags,
    ) -> crate::Result<()> {
        let request =
            shared::build_add_route_request(name.as_ref(), net_id.into(), address.as_ref(), flags)?;

        self.device.write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_ADD_REMOTE,
            IndexOffset::ZERO,
            request,
        )
    }

    /// Removes the route with the given `name` from the target.
    ///
    /// Removing the route to the computer this runs on cuts off the connection. If there is no such
    /// route, the request fails with [`AdsErrDeviceError`](AdsReturnCode::AdsErrDeviceError).
    pub fn remove_route(&self, name: impl AsRef<str>) -> crate::Result<()> {
        self.device.write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_DEL_REMOTE,
            IndexOffset::ZERO,
            shared::build_remove_route_request(name.as_ref())?,
        )
    }

    /// Reads the host name of the target.
    pub fn get_host_name(&self) -> crate::Result<String> {
        self.read_string(IndexGroup::SYSTEM_SERVICE_IP_HOSTNAME, IndexOffset::ZERO)
    }

    /// Reads the host name of the target with its domain, if it has one.
    pub fn get_host_name_fqdn(&self) -> crate::Result<String> {
        self.read_string(
            IndexGroup::SYSTEM_SERVICE_IP_HOSTNAME,
            IndexOffset::SYSTEM_SERVICE_IP_HOSTNAME_FQDN,
        )
    }

    /// Reads the address programs on the target use to reach its AMS router,
    /// e.g. `127.0.0.1:48898`.
    pub fn get_router_socket_address(&self) -> crate::Result<String> {
        self.read_string(
            IndexGroup::SYSTEM_SERVICE_LOCAL_ADS_SOCKET_ADDRESS,
            IndexOffset::ZERO,
        )
    }

    fn read_string(&self, group: IndexGroup, offset: IndexOffset) -> crate::Result<String> {
        let data = self
            .device
            .read(self.target, group, offset, shared::MAX_STRING_LEN)?;
        Ok(shared::c_string(&data))
    }

    /// Returns `true` if the target is a user-mode runtime (UmRT).
    pub fn is_user_mode_runtime(&self) -> crate::Result<bool> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TARGET_INFO,
            IndexOffset::SYSTEM_SERVICE_TARGET_INFO_IS_USER_MODE,
            1,
        )?;

        match data.as_slice() {
            [value] => Ok(*value != 0),
            _ => Err(AdsError::UnexpectedDataLength {
                expected: 1,
                got: data.len(),
            }
            .into()),
        }
    }

    /// Reads the state TwinCAT goes into when the target starts, usually
    /// [`Config`](AdsState::Config) or [`Run`](AdsState::Run).
    pub fn get_startup_state(&self) -> crate::Result<AdsState> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_SYS_CONTROL,
            IndexOffset::SYSTEM_SERVICE_STARTUP_STATE,
            4,
        )?;

        shared::decode_startup_state(&data)
    }

    /// Reads the version of the target's operating system.
    ///
    /// Only tested on Windows.
    pub fn get_os_version(&self) -> crate::Result<AdsOsVersion> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_SYS_CONTROL,
            IndexOffset::SYSTEM_SERVICE_OS_VERSION,
            AdsOsVersion::LENGTH as u32,
        )?;

        Ok(AdsOsVersion::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads the time zone set on the target.
    pub fn get_time_zone(&self) -> crate::Result<AdsTimeZoneInfo> {
        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_TIME_SERVICES,
            IndexOffset::SYSTEM_SERVICE_TIME_ZONE_INFO,
            AdsTimeZoneInfo::LENGTH as u32,
        )?;

        Ok(AdsTimeZoneInfo::try_from_slice(&data).map_err(AdsError::from)?)
    }

    /// Reads the environment variables of the target as name and value pairs.
    ///
    /// These are the variables the System Service sees, not those of the user who is logged in. It is a
    /// 32-bit program on Windows, so `ProgramFiles` for example leads to `Program Files (x86)`.
    ///
    /// They can hold secrets such as access tokens, so be careful with logging them.
    pub fn get_env_vars(&self) -> crate::Result<Vec<(String, String)>> {
        self.read_env_vars(IndexOffset::ZERO)
    }

    /// Reads the environment variables TwinCAT adds, e.g. `TC_INSTALLPATH`, as name and value
    /// pairs.
    pub fn get_twincat_env_vars(&self) -> crate::Result<Vec<(String, String)>> {
        self.read_env_vars(IndexOffset::SYSTEM_SERVICE_ENV_VARS_TWINCAT)
    }

    fn read_env_vars(&self, offset: IndexOffset) -> crate::Result<Vec<(String, String)>> {
        let len = self
            .device
            .read(self.target, IndexGroup::SYSTEM_SERVICE_ENV_VARS, offset, 4)?;
        let len = shared::decode_u32_le(&len)?;

        let data = self.device.read(
            self.target,
            IndexGroup::SYSTEM_SERVICE_ENV_VARS,
            offset,
            len,
        )?;

        shared::parse_env_vars(&data)
    }

    /// Replaces variables such as `%TEMP%` in `text` with their values on the target.
    ///
    /// Unknown variables are left as they are.
    pub fn expand_env_vars(&self, text: impl AsRef<str>) -> crate::Result<String> {
        let request = shared::build_expand_request(text.as_ref())?;

        let data = self.device.read_write(
            self.target,
            IndexGroup::SYSTEM_SERVICE_ENV_VARS,
            IndexOffset::SYSTEM_SERVICE_ENV_VARS_EXPAND,
            shared::MAX_ENTRY_LEN,
            request,
        )?;

        shared::parse_expanded(&data)
    }

    /// Reads the raw data of a Windows Registry value.
    ///
    /// An empty `name` reads the default value of the key.
    ///
    /// On 64-bit Windows, paths below `SOFTWARE` lead to the 32-bit view (`WOW6432Node`), which is
    /// where TwinCAT keeps its settings. Use [`get_registry_values`](Self::get_registry_values)
    /// if the type of the value is needed too.
    ///
    /// # Errors
    ///
    /// Fails with [`RegistryKeyNotFound`](crate::Error::RegistryKeyNotFound) or
    /// [`RegistryValueNotFound`](crate::Error::RegistryValueNotFound) if there is no such key or value.
    /// The second one is also the answer for a value that is larger than 64 KiB.
    pub fn get_registry_value(
        &self,
        hive: WinRegistryHive,
        key: impl AsRef<str>,
        name: impl AsRef<str>,
    ) -> crate::Result<Vec<u8>> {
        let (key, name) = (key.as_ref(), name.as_ref());

        // Without a name, the System Service would list the subkeys instead.
        if name.is_empty() {
            return self
                .get_registry_values(hive, key)?
                .into_iter()
                .find(|value| value.name().is_empty())
                .map(|value| value.data().to_vec())
                .ok_or_else(|| {
                    shared::registry_error(AdsReturnCode::ErrNoRtime.into(), key, name)
                });
        }

        self.device
            .read_write(
                self.target,
                hive.index_group(),
                IndexOffset::ZERO,
                shared::MAX_ENTRY_LEN,
                shared::build_registry_request(&[key, name]),
            )
            .map_err(|err| shared::registry_error(err, key, name))
    }

    /// Lists the names of the subkeys of a Windows Registry key.
    ///
    /// One round trip for each subkey. See [`get_registry_value`](Self::get_registry_value) for
    /// how paths and errors work.
    pub fn get_registry_keys(
        &self,
        hive: WinRegistryHive,
        key: impl AsRef<str>,
    ) -> crate::Result<Vec<String>> {
        let entries = self.enum_registry(
            hive,
            key.as_ref(),
            IndexOffset::SYSTEM_SERVICE_REG_ENUM_KEYS,
            shared::MAX_STRING_LEN,
        )?;
        Ok(entries.iter().map(|data| shared::c_string(data)).collect())
    }

    /// Lists the values of a Windows Registry key with their types and data.
    ///
    /// One round trip for each value. See [`get_registry_value`](Self::get_registry_value) for
    /// how paths and errors work.
    pub fn get_registry_values(
        &self,
        hive: WinRegistryHive,
        key: impl AsRef<str>,
    ) -> crate::Result<Vec<WinRegistryValue>> {
        self.enum_registry(
            hive,
            key.as_ref(),
            IndexOffset::SYSTEM_SERVICE_REG_ENUM_VALUE_VTD,
            shared::MAX_ENTRY_LEN,
        )?
        .iter()
        .map(|data| Ok(WinRegistryValue::try_from_slice(data).map_err(AdsError::from)?))
        .collect()
    }

    /// Writes a Windows Registry value. Creates the key and the value if they do not exist, and
    /// replaces the data and type if they do.
    ///
    /// An empty `name` writes the default value of the key. `data` is written as it is, so text needs
    /// its null terminator. Windows reads it, and `name`, in its ANSI code page, so characters
    /// other than ASCII come out wrong in both.
    ///
    /// See [`get_registry_value`](Self::get_registry_value) for how paths work. An empty `key`, or a
    /// null character in `key` or `name`, fails with
    /// [`AdsErrClientInvalidParm`](AdsReturnCode::AdsErrClientInvalidParm) without sending
    /// anything.
    pub fn set_registry_value(
        &self,
        hive: WinRegistryHive,
        key: impl AsRef<str>,
        name: impl AsRef<str>,
        value_type: WinRegistryValueType,
        data: impl AsRef<[u8]>,
    ) -> crate::Result<()> {
        let request = shared::build_set_registry_value_request(
            key.as_ref(),
            name.as_ref(),
            value_type,
            data.as_ref(),
        )?;

        self.device
            .write(self.target, hive.index_group(), IndexOffset::ZERO, request)
    }

    /// Deletes a Windows Registry value.
    ///
    /// Fails like [`get_registry_value`](Self::get_registry_value) if the value or key does not exist.
    /// An empty `name` deletes the default value of the key. See
    /// [`set_registry_value`](Self::set_registry_value) for the texts that are rejected.
    pub fn delete_registry_value(
        &self,
        hive: WinRegistryHive,
        key: impl AsRef<str>,
        name: impl AsRef<str>,
    ) -> crate::Result<()> {
        self.device
            .write(
                self.target,
                hive.index_group(),
                IndexOffset::ZERO,
                shared::build_registry_write_request(&[key.as_ref(), name.as_ref()])?,
            )
            .map_err(|err| shared::registry_error(err, key.as_ref(), name.as_ref()))
    }

    /// Deletes a Windows Registry key **with all its values and subkeys**.
    ///
    /// This cannot be undone. Check `key` well, since a short one such as `SOFTWARE` deletes the
    /// settings of every program. See [`set_registry_value`](Self::set_registry_value) for the
    /// texts that are rejected.
    pub fn delete_registry_key(
        &self,
        hive: WinRegistryHive,
        key: impl AsRef<str>,
    ) -> crate::Result<()> {
        self.device
            .write(
                self.target,
                hive.delete_index_group(),
                IndexOffset::ZERO,
                shared::build_registry_write_request(&[key.as_ref()])?,
            )
            .map_err(|err| shared::registry_error(err, key.as_ref(), ""))
    }

    fn enum_registry(
        &self,
        hive: WinRegistryHive,
        key: &str,
        what: IndexOffset,
        max_len: u32,
    ) -> crate::Result<Vec<Vec<u8>>> {
        let request = shared::build_registry_request(&[key]);
        let mut entries = Vec::new();

        loop {
            let result = self.device.read_write(
                self.target,
                hive.index_group(),
                what | entries.len() as u32,
                max_len,
                request.as_slice(),
            );

            let result = result.map_err(|err| shared::registry_error(err, key, ""));
            match shared::end_of_list(result, AdsReturnCode::AdsErrDeviceNotFound)? {
                Some(data) => entries.push(data),
                None => return Ok(entries),
            }
        }
    }
}

impl AdsDeviceExt for AdsSystemService {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
