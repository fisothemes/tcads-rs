/// Address space within an ADS device that is usually combined with an
/// [`IndexOffset`](crate::IndexOffset) to forms a complete address used in every ADS read, write,
/// and notification request.
///
/// The well-known reserved groups are provided as associated constants.
#[derive(
    serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct IndexGroup(u32);

impl IndexGroup {
    /// Wire length of an index group in bytes.
    pub const LENGTH: usize = 4;

    /// System logger notifications.
    pub const SYSTEM_LOGGER: Self = Self(0x0001);

    /// Read/write PLC input image bytes (`%I` field) via the PLC interface. (`0x4000`)
    pub const PLC_IO_INPUT_BYTES: Self = Self(0x4000);
    /// Read/write PLC output image bytes (`%Q` field) via the PLC interface. (`0x4010`)
    pub const PLC_IO_OUTPUT_BYTES: Self = Self(0x4010);

    /// Read/write PLC memory byte(s) (`%M` field).
    /// Index offset is a byte offset in the range `0x0000`–`0xFFFF`. (`0x4020`)
    pub const PLC_MEMORY_BYTES: Self = Self(0x4020);
    /// Read/write a single PLC memory bit (`%MX` field).
    /// Index offset encodes the bit address: `byte_offset * 8 + bit_number`. (`0x4021`)
    pub const PLC_MEMORY_BITS: Self = Self(0x4021);
    /// Read the byte length of the PLC memory range (`%M`). Index offset: `0`. (`0x4025`)
    pub const PLC_MEMORY_SIZE: Self = Self(0x4025);

    /// Read/write PLC retain data byte(s). Index offset is a byte offset. (`0x4030`)
    pub const PLC_RETAIN_BYTES: Self = Self(0x4030);
    /// Read the byte length of the PLC retain range. Index offset: `0`. (`0x4035`)
    pub const PLC_RETAIN_SIZE: Self = Self(0x4035);

    /// Read/write PLC data byte(s). Index offset is a byte offset. (`0x4040`)
    pub const PLC_DATA_BYTES: Self = Self(0x4040);
    /// Read/write a single PLC data bit, such as a field of the type `BIT`.
    /// Index offset encodes the bit address: `byte_offset * 8 + bit_number`. (`0x4041`)
    pub const PLC_DATA_BITS: Self = Self(0x4041);
    /// Read the byte length of the PLC data range. Index offset: `0`. (`0x4045`)
    pub const PLC_DATA_SIZE: Self = Self(0x4045);

    /// Access the symbol table directly. (`0xF000`)
    pub const SYMBOL_TABLE: Self = Self(0xF000);
    /// Read a symbol name by its index offset. (`0xF001`)
    pub const SYMBOL_NAME: Self = Self(0xF001);
    /// Read/write a symbol's value by its index offset. (`0xF002`)
    pub const SYMBOL_VALUE: Self = Self(0xF002);
    /// Resolve a symbol's 32-bit handle from its instance path. (`0xF003`)
    pub const SYMBOL_HANDLE_BY_NAME: Self = Self(0xF003);
    /// Read/write a symbol's value directly by its instance path. (`0xF004`)
    pub const SYMBOL_VALUE_BY_NAME: Self = Self(0xF004);
    /// Read/write a symbol's value using a handle obtained from
    /// [`SYMBOL_HANDLE_BY_NAME`](Self::SYMBOL_HANDLE_BY_NAME). (`0xF005`)
    pub const SYMBOL_VALUE_BY_HANDLE: Self = Self(0xF005);
    /// Release a previously obtained symbol handle. (`0xF006`)
    pub const SYMBOL_RELEASE_HANDLE: Self = Self(0xF006);
    /// Fetch compact symbol metadata by instance path. (`0xF007`)
    pub const SYMBOL_INFO_BY_NAME: Self = Self(0xF007);
    /// Read the current symbol-table version counter. Usually changes during an online download. (`0xF008`)
    pub const SYMBOL_VERSION: Self = Self(0xF008);
    /// Fetch extended symbol metadata by instance path. (`0xF009`)
    pub const SYMBOL_INFO_BY_NAME_EX: Self = Self(0xF009);
    /// Download a symbol table to the PLC. (`0xF00A`)
    pub const SYMBOL_DOWNLOAD: Self = Self(0xF00A);
    /// Upload (read) the full symbol table blob from the PLC. (`0xF00B`)
    pub const SYMBOL_UPLOAD: Self = Self(0xF00B);
    /// Read the symbol/data-type upload info (original 12-byte [`AdsSymbolUploadInfoV1`](super::AdsSymbolUploadInfoV1)). (`0xF00C`)
    pub const SYMBOL_UPLOAD_INFO: Self = Self(0xF00C);
    /// Download a symbol table using the alternate command. (`0xF00D`)
    pub const SYMBOL_DOWNLOAD2: Self = Self(0xF00D);
    /// Upload (read) the full data-type blob from the PLC. (`0xF00E`)
    pub const DATA_TYPE_UPLOAD: Self = Self(0xF00E);
    /// Read extended symbol/data-type upload info (up to 64-byte [`AdsSymbolUploadInfoV3`](super::AdsSymbolUploadInfoV3)). (`0xF00F`)
    pub const SYMBOL_UPLOAD_INFO2: Self = Self(0xF00F);
    /// Subscribe to change notifications for a named symbol. (`0xF010`)
    pub const SYMBOL_NOTIFICATION: Self = Self(0xF010);
    /// Fetch full extended data-type metadata by type name. (`0xF011`)
    pub const DATA_TYPE_INFO_BY_NAME_EX: Self = Self(0xF011);

    /// Read/write physical input byte(s) (`%I` field). Index offset is a byte offset;
    /// a valid range starts at [`IndexOffset::IO_IMAGE_INPUT_BASE`](super::IndexOffset::IO_IMAGE_INPUT_BASE) (`0x0001F400`). (`0xF020`)
    pub const IO_IMAGE_INPUT_BYTES: Self = Self(0xF020);
    /// Read/write a single physical input bit (`%IX` field). Index offset encodes the
    /// bit address: `base + byte_offset * 8 + bit_number`, where the base is
    /// [`IndexOffset::IO_IMAGE_INPUT_BIT_BASE`](super::IndexOffset::IO_IMAGE_INPUT_BIT_BASE) (`0x000FA000`). (`0xF021`)
    pub const IO_IMAGE_INPUT_BITS: Self = Self(0xF021);
    /// Read the byte length of the physical input process image. Index offset: `0`. (`0xF025`)
    pub const IO_IMAGE_INPUT_SIZE: Self = Self(0xF025);
    /// Read/write physical output byte(s) (`%Q` field). Index offset is a byte offset;
    /// a valid range starts at [`IndexOffset::IO_IMAGE_OUTPUT_BASE`](super::IndexOffset::IO_IMAGE_OUTPUT_BASE) (`0x0003E800`). (`0xF030`)
    pub const IO_IMAGE_OUTPUT_BYTES: Self = Self(0xF030);
    /// Read/write a single physical output bit (`%QX` field). Index offset encodes the
    /// bit address: `base + byte_offset * 8 + bit_number`, where the base is
    /// [`IndexOffset::IO_IMAGE_OUTPUT_BIT_BASE`](super::IndexOffset::IO_IMAGE_OUTPUT_BIT_BASE) (`0x001F4000`). (`0xF031`)
    pub const IO_IMAGE_OUTPUT_BITS: Self = Self(0xF031);
    /// Read the byte length of the physical output process image. Index offset: `0`. (`0xF035`)
    pub const IO_IMAGE_OUTPUT_SIZE: Self = Self(0xF035);

    /// Batch read (up to 500 items). Index offset = n.
    /// Write: `n * [IG, IO, Len]`. Read: `n * Result` + `n * Data`. (`0xF080`)
    pub const SUM_READ: Self = Self(0xF080);
    /// Batch write (up to 500 items). Index offset = n.
    /// Write: `n * [IG, IO, Len]` + `n * Data`. Read: `n * Result`. (`0xF081`)
    pub const SUM_WRITE: Self = Self(0xF081);
    /// Batch read/write (up to 500 items). Index offset = n.
    /// Write: `n * [IG, IO, ReadLen, WriteLen]` + `n * WriteData`.
    /// Read: `n * [Result, ReturnLen]` + `n * ReadData`. (`0xF082`)
    pub const SUM_READ_WRITE: Self = Self(0xF082);
    /// Batch read-ex (up to 500 items). Response contains expected (requested) lengths.
    /// Index offset = n. Same wire format as [`SUM_READ`](Self::SUM_READ). (`0xF083`)
    pub const SUM_READ_EX: Self = Self(0xF083);
    /// Batch read-ex2 (up to 500 items). Response contains actual returned lengths,
    /// prefer this over [`SUM_READ_EX`](Self::SUM_READ_EX) for variable-length data.
    /// Index offset = n. Same wire format as [`SUM_READ`](Self::SUM_READ). (`0xF084`)
    pub const SUM_READ_EX2: Self = Self(0xF084);
    /// Batch add-device-notification (up to 500 items). Index offset = n.
    /// Write: `n * [IG, IO, Attrib]`. Read: `n * Result` + `n * Handle`. (`0xF085`)
    pub const SUM_ADD_NOTIFICATION: Self = Self(0xF085);
    /// Batch delete-device-notification (up to 500 items). Index offset = n.
    /// Write: `n * Handle`. Read: `n * Result`. (`0xF086`)
    pub const SUM_DELETE_NOTIFICATION: Self = Self(0xF086);

    /// Read device-specific data. (`0xF100`)
    pub const DEVICE_DATA: Self = Self(0xF100);

    /// Open/create a file via the System Service. (`120`)
    pub const SYSTEM_SERVICE_FOPEN: Self = Self(120);
    /// Close a file via the System Service. (`121`)
    pub const SYSTEM_SERVICE_FCLOSE: Self = Self(121);
    /// Read a file via the System Service. (`122`)
    pub const SYSTEM_SERVICE_FREAD: Self = Self(122);
    /// Write a file via the System Service. (`123`)
    pub const SYSTEM_SERVICE_FWRITE: Self = Self(123);
    /// Set a file's position via the System Service. (`124`)
    pub const SYSTEM_SERVICE_FSEEK: Self = Self(124);
    /// Read a file's position via the System Service. (`125`)
    pub const SYSTEM_SERVICE_FTELL: Self = Self(125);
    /// Check whether a file's position is at end-of-file via the System Service. (`130`)
    pub const SYSTEM_SERVICE_FEOF: Self = Self(130);
    /// Delete a file via the System Service. (`131`)
    pub const SYSTEM_SERVICE_FDELETE: Self = Self(131);
    /// Rename or move a file via the System Service. (`132`)
    pub const SYSTEM_SERVICE_FRENAME: Self = Self(132);
    /// Browse a directory via the System Service. (`133`)
    pub const SYSTEM_SERVICE_FFILEFIND: Self = Self(133);
    /// Read a file's status (size/timestamps/attributes) via the System Service. (`134`)
    pub const SYSTEM_SERVICE_FGETSTATUS: Self = Self(134);
    /// Copy a file via the System Service.
    pub const SYSTEM_SERVICE_FCOPY: Self = Self(136);
    /// Create a directory via the System Service. (`138`)
    pub const SYSTEM_SERVICE_MKDIR: Self = Self(138);
    /// Remove a directory via the System Service. (`139`)
    pub const SYSTEM_SERVICE_RMDIR: Self = Self(139);
    /// Access `HKEY_LOCAL_MACHINE`. (`200`)
    pub const SYSTEM_SERVICE_REG_HKEY_LOCAL_MACHINE: Self = Self(200);
    /// Access `HKEY_CURRENT_USER`. (`201`)
    pub const SYSTEM_SERVICE_REG_HKEY_CURRENT_USER: Self = Self(201);
    /// Access `HKEY_CLASSES_ROOT`. (`202`)
    pub const SYSTEM_SERVICE_REG_HKEY_CLASSES_ROOT: Self = Self(202);
    /// Delete from `HKEY_LOCAL_MACHINE`. (`206`)
    pub const SYSTEM_SERVICE_REG_DELETE_HKEY_LOCAL_MACHINE: Self = Self(206);
    /// Delete from `HKEY_CURRENT_USER`. (`207`)
    pub const SYSTEM_SERVICE_REG_DELETE_HKEY_CURRENT_USER: Self = Self(207);
    /// Delete from `HKEY_CLASSES_ROOT`. (`208`)
    pub const SYSTEM_SERVICE_REG_DELETE_HKEY_CLASSES_ROOT: Self = Self(208);
    /// Start a process via the System Service. (`500`)
    pub const SYSTEM_SERVICE_START_PROCESS: Self = Self(500);
    /// Set the number of shared CPU cores via the System Service. (`1200`)
    pub const SYSTEM_SERVICE_SET_NUM_PROC: Self = Self(1200);
    /// Read the System Service product version (4x `u16` fields). (`160`)
    pub const SYSTEM_SERVICE_PRODUCT_VERSION: Self = Self(160);
    /// Read/write the System Service's date and time. (`400`)
    pub const SYSTEM_SERVICE_TIME_SERVICES: Self = Self(400);
    /// Read the System Service's overall runtime status. (`240` / `0xF0`)
    pub const SYSTEM_SERVICE_STATE: Self = Self(240);
    /// Read System Service target info (XML info, target type, platform, project GUIDs/name,
    /// certificate fingerprint). (`700`)
    pub const SYSTEM_SERVICE_TARGET_INFO: Self = Self(700);

    /// Read the License Server's system info block: system ID, platform ID, and volume
    /// number. (`0x01010004`)
    pub const LICENSE_SYSTEM_INFO: Self = Self(0x0101_0004);
    /// Read the number of installed licenses as well as their info. (`0x01010006`)
    pub const LICENSE_ONLINE_INFO: Self = Self(0x0101_0006);
    /// Check whether a license is installed and valid, by its ID. (`0x01010007`)
    pub const LICENSE_CHECK: Self = Self(0x0101_0007);
    /// Read/write a license's display name. (`0x0101000C`)
    pub const LICENSE_NAME: Self = Self(0x0101_000C);
    /// Read a license's order number. (`0x0101000D`)
    pub const LICENSE_ORDER_NUMBER: Self = Self(0x0101_000D);

    /// Read the Ring 0 real-time core's device info block: CPU settings and per-core
    /// latency. (`0x1`)
    pub const R0_REALTIME_DEVICE_INFO: Self = Self(0x1);

    /// Read the contexts of a port, one for each task that calls it. (`0xF0B0`)
    pub const DEVICE_CONTEXT_DATA: Self = Self(0xF0B0);
    /// Read the cycle count and CPU time of a real-time task from its own port. (`0xF200`)
    pub const TASK_DATA: Self = Self(0xF200);

    /// Read the AMS router's status. (`1`)
    pub const ROUTER_SYSTEM_INFO: Self = Self(1);
    /// Read the ports registered on the AMS router. (`2`)
    pub const ROUTER_PORTS: Self = Self(2);
    /// Read the other Net IDs the AMS router delivers to. (`3`)
    pub const ROUTER_REMOTES: Self = Self(3);

    /// Read which devices are in the I/O configuration. Add the ID of a device to read its details. (`0x5000`)
    pub const IO_DEVICES: Self = Self(0x5000);

    /// Read the EtherCAT master's state, or request a new one. The index offset of a request is the
    /// requested state. (`0x0003`)
    pub const ETHERCAT_MASTER_STATE: Self = Self(0x0003);
    /// Read the number of configured EtherCAT slaves. (`0x0006`)
    pub const ETHERCAT_SLAVE_COUNT: Self = Self(0x0006);
    /// Read the addresses of all configured EtherCAT slaves. (`0x0007`)
    pub const ETHERCAT_SLAVE_ADDRESSES: Self = Self(0x0007);
    /// Read the state of the EtherCAT slave whose address is the index offset, or of all slaves with
    /// offset `0`. Write to request a new state. (`0x0009`)
    pub const ETHERCAT_SLAVE_STATE: Self = Self(0x0009);
    /// Read how many frames the EtherCAT master sent and lost. (`0x000C`)
    pub const ETHERCAT_FRAME_COUNTERS: Self = Self(0x000C);
    /// Read the identity of the EtherCAT slave whose address is the index offset. (`0x0011`)
    pub const ETHERCAT_SLAVE_IDENTITY: Self = Self(0x0011);

    /// Read and write the entries of a CoE object dictionary. (`0xF302`)
    pub const COE_SDO: Self = Self(0xF302);
    /// List the objects of a CoE object dictionary. (`0xF3FC`)
    pub const COE_SDO_INFO_LIST: Self = Self(0xF3FC);
    /// Read the description of an object in a CoE object dictionary. (`0xF3FD`)
    pub const COE_SDO_INFO_OBJECT: Self = Self(0xF3FD);
    /// Read the description of an entry in a CoE object dictionary. (`0xF3FE`)
    pub const COE_SDO_INFO_ENTRY: Self = Self(0xF3FE);

    /// Control the AMS logger and read its settings. (`0x1000`)
    pub const AMS_LOGGER: Self = Self(0x1000);

    /// Send messages to the TwinCAT 3 event logger, and confirm or clear alarms. (`100`)
    pub const EVENT_LOGGER_CONTROL: Self = Self(100);
    /// Read events of the TwinCAT 3 event logger. (`200`)
    pub const EVENT_LOGGER_EVENTS: Self = Self(200);
    /// Read the text of an event of the TwinCAT 3 event logger. (`500`)
    pub const EVENT_LOGGER_TEXT: Self = Self(500);
    /// Notifications of the TwinCAT 3 event logger about its events. (`0x0309`)
    pub const EVENT_LOGGER_NOTIFICATIONS: Self = Self(0x0309);

    /// Read the target's network adapters and IP addresses via the System Service. (`701`)
    pub const SYSTEM_SERVICE_IP_HELPER: Self = Self(701);

    /// Write buffered file data to disk via the System Service. (`112`)
    pub const SYSTEM_SERVICE_FFLUSH: Self = Self(112);
    /// Read a file's CRC-32 via the System Service. (`115`)
    pub const SYSTEM_SERVICE_FGENERATE_CRC: Self = Self(115);
    /// Read a line of a file via the System Service. (`126`)
    pub const SYSTEM_SERVICE_FGETS: Self = Self(126);
    /// Read an open file's size via the System Service. (`135`)
    pub const SYSTEM_SERVICE_FGETSIZE_BY_HANDLE: Self = Self(135);
    /// Read a file's MD5 hash via the System Service. (`137`)
    pub const SYSTEM_SERVICE_FGETMD5HASH: Self = Self(137);

    /// Read the target's host name via the System Service. (`702`)
    pub const SYSTEM_SERVICE_IP_HOSTNAME: Self = Self(702);
    /// Read the IP address and port the AMS router listens on via the System Service. (`710`)
    pub const SYSTEM_SERVICE_LOCAL_ADS_SOCKET_ADDRESS: Self = Self(710);
    /// Add a route via the System Service. (`801`)
    pub const SYSTEM_SERVICE_ADD_REMOTE: Self = Self(801);
    /// Remove a route by its name via the System Service. (`802`)
    pub const SYSTEM_SERVICE_DEL_REMOTE: Self = Self(802);
    /// List the configured routes via the System Service. The index offset counts up from `0`. (`803`)
    pub const SYSTEM_SERVICE_ENUM_REMOTE: Self = Self(803);

    /// Read general settings of the target via the System Service. (`220`)
    pub const SYSTEM_SERVICE_SYS_CONTROL: Self = Self(220);

    /// Read the target's environment variables via the System Service. (`1400`)
    pub const SYSTEM_SERVICE_ENV_VARS: Self = Self(1400);

    /// Creates a new index group instance.
    pub const fn new(index_group: u32) -> Self {
        Self(index_group)
    }

    /// Returns the index group as an u32.
    pub const fn as_u32(&self) -> u32 {
        self.0
    }

    /// Converts the index group to a byte array.
    pub const fn to_bytes(&self) -> [u8; IndexGroup::LENGTH] {
        self.0.to_le_bytes()
    }

    /// Converts a byte array to an index group.
    pub const fn from_bytes(bytes: [u8; IndexGroup::LENGTH]) -> Self {
        Self(u32::from_le_bytes(bytes))
    }
}

impl From<u32> for IndexGroup {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

impl From<IndexGroup> for u32 {
    fn from(value: IndexGroup) -> Self {
        value.0
    }
}

impl From<[u8; IndexGroup::LENGTH]> for IndexGroup {
    fn from(bytes: [u8; IndexGroup::LENGTH]) -> Self {
        Self::from_bytes(bytes)
    }
}

impl From<&[u8; IndexGroup::LENGTH]> for IndexGroup {
    fn from(bytes: &[u8; IndexGroup::LENGTH]) -> Self {
        Self::from_bytes(*bytes)
    }
}

impl From<IndexGroup> for [u8; IndexGroup::LENGTH] {
    fn from(value: IndexGroup) -> Self {
        value.to_bytes()
    }
}

impl std::fmt::Display for IndexGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "0x{:04X}", self.0)
    }
}

impl std::fmt::Debug for IndexGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "IndexGroup(0x{:04X})", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let ig = IndexGroup::new(0xF005);
        assert_eq!(ig.as_u32(), 0xF005);
        assert_eq!(IndexGroup::from_bytes(ig.to_bytes()), ig);
    }

    #[test]
    fn display_is_hex() {
        assert_eq!(IndexGroup::SYMBOL_VALUE_BY_HANDLE.to_string(), "0xF005");
    }
}
