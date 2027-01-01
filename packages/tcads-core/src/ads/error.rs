use crate::ads::StateFlag;

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsError {
    /// Invalid ADS header format or content
    #[error("Invalid ADS header: {0}")]
    InvalidAdsHeader(#[from] AdsHeaderError),
    /// Invalid ADS return code format or content.
    /// This is not the [AdsReturnCode](super::AdsReturnCode).
    /// Just errors to do with formatting into a valid return code.
    #[error("Invalid ADS return code: {0}")]
    InvalidAdsReturnCode(#[from] AdsReturnCodeError),
    /// Invalid AMS state flag format or content
    #[error("Invalid AMS state flag: {0}")]
    InvalidStateFlag(#[from] StateFlagError),
    /// Invalid ADS state format or content.
    #[error("Invalid ADS state: {0}")]
    InvalidAdsState(#[from] AdsStateError),
    /// Invalid ADS notification transmission mode format or content.
    #[error("Invalid ADS notification transmission mode: {0}")]
    InvalidAdsTransMode(#[from] AdsTransModeError),
    #[error("Invalid ADS notification attribute: {0}")]
    InvalidAdsNotificationAttrib(#[from] AdsNotificationAttribError),
    /// Invalid command format or content
    #[error("Invalid ADS command: {0}")]
    InvalidCommand(#[from] AdsCommandError),
    /// Invalid ADS device version format or content.
    #[error("Invalid ADS device version: {0}")]
    InvalidAdsDeviceVersion(#[from] AdsDeviceVersionError),
    /// Invalid ADS string format or content.
    #[error("Invalid ADS string: {0}")]
    InvalidAdsString(#[from] AdsStringError),
    /// Invalid ADS notification handle format or content.
    #[error("Invalid ADS notification handle: {0}")]
    InvalidAdsNotificationHandle(#[from] AdsNotificationHandleError),
    /// Invalid Windows file time format or content.
    #[error("Invalid Windows file time: {0}")]
    InvalidWindowsFileTime(#[from] WindowsFileTimeError),
    /// Invalid ADS log message type format or content.
    #[error("Invalid ADS log message type: {0}")]
    InvalidLogMessageType(#[from] LogMessageTypeError),
    #[error("Invalid ADS log entry: {0}")]
    InvalidLogEntry(#[from] LogEntryError),
    /// Invalid ADS symbol upload info format or content.
    #[error("Invalid ADS symbol upload info: {0}")]
    InvalidAdsSymbolUploadInfo(#[from] AdsSymbolUploadInfoError),
    /// Invalid ADS type info format or content.
    #[error("Invalid ADS type info: {0}")]
    InvalidAdsTypeInfo(#[from] AdsTypeInfoError),
    /// Invalid ADS symbol info format or content.
    #[error("Invalid ADS symbol info: {0}")]
    InvalidAdsSymbolInfo(#[from] AdsSymbolInfoError),
    /// Invalid ADS file handle format or content.
    #[error("Invalid ADS file handle: {0}")]
    InvalidateAdsFileHandle(#[from] AdsFileHandleError),
    /// Invalid ADS file status format or content.
    #[error("Invalid ADS file status: {0}")]
    InvalidAdsFileStatus(#[from] AdsFileStatusError),
    /// Invalid ADS system state format or content.
    #[error("Invalid ADS system state: {0}")]
    InvalidAdsSystemState(#[from] AdsSystemStateError),
    /// Invalid ADS product version format or content.
    #[error("Invalid ADS product version: {0}")]
    InvalidAdsProductVersion(#[from] AdsProductVersionError),
    /// Invalid ADS data type format or content.
    #[error("Invalid GUID: {0}")]
    InvalidGuid(#[from] GuidParseError),
    #[error("Invalid SumUp command: {0}")]
    InvalidSumUpCommand(#[from] SumError),
    /// Invalid license online info format or content.
    #[error("Invalid license online info: {0}")]
    InvalidAdsLicenseOnlineInfo(#[from] AdsLicenseOnlineInfoError),
    /// Invalid Ring 0 real-time CPU settings format or content.
    #[error("Invalid Ring 0 real-time CPU settings: {0}")]
    InvalidAdsR0CpuSettings(#[from] AdsR0CpuSettingsError),
    /// Invalid Ring 0 real-time CPU latency format or content.
    #[error("Invalid Ring 0 real-time CPU latency: {0}")]
    InvalidAdsR0CpuLatency(#[from] AdsR0CpuLatencyError),
    /// Invalid router info format or content.
    #[error("Invalid router info: {0}")]
    InvalidAdsRouterInfo(#[from] AdsRouterInfoError),
    /// Invalid port info format or content.
    #[error("Invalid port info: {0}")]
    InvalidAdsPortInfo(#[from] AdsPortInfoError),
    /// Invalid remote info format or content.
    #[error("Invalid remote info: {0}")]
    InvalidAdsRemoteInfo(#[from] AdsRemoteInfoError),
    /// Invalid EtherCAT master data format or content.
    #[error("Invalid EtherCAT data: {0}")]
    InvalidAdsEtherCat(#[from] AdsEtherCatError),
    /// Invalid network adapter or IP address format or content.
    #[error("Invalid network information: {0}")]
    InvalidAdsNetworkInfo(#[from] AdsNetworkInfoError),
    /// Invalid file entry format or content.
    #[error("Invalid file entry: {0}")]
    InvalidAdsFileEntry(#[from] AdsFileEntryError),
    /// Invalid route info format or content.
    #[error("Invalid route info: {0}")]
    InvalidAdsRouteInfo(#[from] AdsRouteInfoError),
    /// Invalid registry value format or content.
    #[error("Invalid registry value: {0}")]
    InvalidWinRegistryValue(#[from] WinRegistryValueError),
    /// Invalid license check format or content.
    #[error("Invalid license check: {0}")]
    InvalidAdsLicenseCheck(#[from] AdsLicenseCheckError),
    /// Invalid task account format or content.
    #[error("Invalid task account: {0}")]
    InvalidAdsTaskAccount(#[from] AdsTaskAccountError),
    /// Invalid operating system version format or content.
    #[error("Invalid operating system version: {0}")]
    InvalidAdsOsVersion(#[from] AdsOsVersionError),
    /// Invalid time zone info format or content.
    #[error("Invalid time zone info: {0}")]
    InvalidAdsTimeZoneInfo(#[from] AdsTimeZoneInfoError),
    /// Invalid event format or content.
    #[error("Invalid event: {0}")]
    InvalidAdsEvent(#[from] AdsEventError),
    /// Invalid CoE description format or content.
    #[error("Invalid CoE description: {0}")]
    InvalidAdsCoe(#[from] AdsCoeError),
    /// Invalid ADS data length format or content (not header or return code).
    #[error("Unexpected data length: expected {expected} bytes, got {got} bytes")]
    UnexpectedDataLength { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsHeaderError {
    #[error("Unexpected length: expected {expected} bytes, got {got} bytes")]
    UnexpectedLength { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsReturnCodeError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum StateFlagError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
    #[error("Unexpected state flag: expected one of {expected:?}, got {got:?}")]
    UnexpectedStateFlag {
        expected: Vec<StateFlag>,
        got: StateFlag,
    },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsStateError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsDeviceVersionError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsTransModeError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsNotificationAttribError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsCommandError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an AdsString fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsStringError {
    #[error("Invalid length: expected {expected} bytes, got {got}")]
    TooLong { expected: usize, got: usize },
    #[error("String contains characters not supported by Windows-1252 encoding")]
    EncodingError,
    #[error("Invalid UTF-8: {0}")]
    InvalidUtf8(#[from] std::str::Utf8Error),
    #[error("Invalid ADS string: {0}")]
    Other(String),
}

/// Error returned when parsing an [NotificationHandle](super::AdsNotificationHandle) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsNotificationHandleError {
    #[error("unexpected length: expected {expected}, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing a Windows file time fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum WindowsFileTimeError {
    #[error("unexpected length: expected {expected}, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing a [LogMessageType](super::LogMessageType) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum LogMessageTypeError {
    #[error("unexpected length: expected {expected}, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing a [LogEntry](super::LogEntry) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum LogEntryError {
    #[error("Payload too short: expected at least {expected} bytes, got {got}")]
    PayloadTooShort { expected: usize, got: usize },
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing [`AdsSymbolUploadInfo`](super::AdsSymbolUploadInfo) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsSymbolUploadInfoError {
    #[error("Payload too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsTypeInfo`](super::AdsTypeInfo) entry fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsTypeInfoError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
    #[error("Payload too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
    #[error("Entry length mismatch: entry claims {expected} bytes but only {got} available")]
    EntryLengthMismatch { expected: usize, got: usize },
    #[error("Invalid UTF-8 in field '{field}'")]
    InvalidUtf8 { field: &'static str },
    #[error("Invalid GUID: {0}")]
    InvalidGuid(#[from] GuidParseError),
}

/// Error returned when parsing an [`AdsSymbolInfo`](super::AdsSymbolInfo) entry fails.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdsSymbolInfoError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
    #[error("Buffer too short. Expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
    #[error(
        "Entry length mismatch. Header specified {expected} bytes, but only {got} were available"
    )]
    EntryLengthMismatch { expected: usize, got: usize },
    #[error("Invalid GUID: {0}")]
    InvalidGuid(#[from] GuidParseError),
}

/// Error returned when parsing a [`Guid`](super::Guid) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum GuidParseError {
    #[error("Invalid GUID length: expected 32 hex characters (16 bytes), got {0}")]
    InvalidLength(usize),
    #[error("Invalid hexadecimal characters in GUID")]
    InvalidHex,
}

/// Error returned when parsing a SumUp command fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum SumError {
    #[error("Payload too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
    #[error("Invalid header: expected {expected} bytes, got {got}")]
    HeaderTooShort { expected: usize, got: usize },
    #[error("Invalid payload: expected at least {expected} bytes, got {got}")]
    PayloadTooShort { expected: usize, got: usize },
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsFileHandle`](super::AdsFileHandle) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsFileHandleError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsFileStatus`](super::AdsFileStatus) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsFileStatusError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsSystemState`](super::AdsSystemState) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsSystemStateError {
    #[error("Payload too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsProductVersion`](super::AdsProductVersion) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsProductVersionError {
    #[error("Payload too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsLicenseOnlineInfoError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsR0CpuSettingsError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsR0CpuLatencyError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsRouterInfo`](super::AdsRouterInfo) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsRouterInfoError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsPortInfo`](super::AdsPortInfo) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsPortInfoError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsRemoteInfo`](super::AdsRemoteInfo) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsRemoteInfoError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
    #[error("Invalid port: {0}")]
    InvalidPort(#[from] AdsPortInfoError),
}

/// Error returned when parsing data of an EtherCAT master, such as
/// [`AdsEtherCatSlaveState`](super::AdsEtherCatSlaveState), fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsEtherCatError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsNetworkAdapter`](super::AdsNetworkAdapter) or an
/// [`AdsIpAddressInfo`](super::AdsIpAddressInfo) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsNetworkInfoError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
    #[error("Payload too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
    #[error("A list continues at position {0}, which was already read")]
    InvalidPosition(usize),
    #[error("Invalid IPv4 address: '{0}'")]
    InvalidAddress(String),
}

/// Error returned when parsing an [`AdsFileEntry`](super::AdsFileEntry) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsFileEntryError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsRouteInfo`](super::AdsRouteInfo) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsRouteInfoError {
    #[error("Payload too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
}

/// Error returned when parsing a [`WinRegistryValue`](super::WinRegistryValue) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum WinRegistryValueError {
    #[error("Payload too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
    #[error("The name has no null terminator")]
    MissingNull,
}

/// Error returned when parsing an [`AdsLicenseCheck`](super::AdsLicenseCheck) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsLicenseCheckError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsTaskAccount`](super::AdsTaskAccount) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsTaskAccountError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsOsVersion`](super::AdsOsVersion) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsOsVersionError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsTimeZoneInfo`](super::AdsTimeZoneInfo) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsTimeZoneInfoError {
    #[error("Unexpected length: expected {expected} bytes, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}

/// Error returned when parsing an [`AdsEvent`](super::AdsEvent) or an answer of the event logger
/// fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsEventError {
    #[error("Too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
    #[error("Invalid source information")]
    InvalidSource,
    #[error("Unexpected answer: expected type {expected}, got {got}")]
    UnexpectedAnswer { expected: u16, got: u16 },
}

/// Error returned when parsing an [`AdsCoeObjectInfo`](super::AdsCoeObjectInfo) or an
/// [`AdsCoeEntryInfo`](super::AdsCoeEntryInfo) fails.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AdsCoeError {
    #[error("Too short: expected at least {expected} bytes, got {got}")]
    TooShort { expected: usize, got: usize },
}

/// Error returned when a type or variable cannot be described, for example by an
/// [`AdsTypeSet`](super::AdsTypeSet).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AdsDescribeError {
    /// There is no type with this name.
    #[error("There is no type called '{name}'")]
    TypeNotFound { name: String },
    /// There is already a type, variable, field or method with this name.
    #[error("The name '{name}' is already used")]
    NameAlreadyUsed { name: String },
    /// Two different types have the same PLC name.
    #[error("There are two different types called '{name}'")]
    DifferentTypes { name: String },
    /// A type has a field of its own type. Only a pointer or reference to itself is possible.
    #[error("The type '{name}' contains itself")]
    ContainsItself { name: String },
    /// A description ended without saying what the type is.
    #[error("The description of '{name}' is not finished")]
    NotFinished { name: String },
    /// The type cannot exist in a PLC.
    #[error("The type '{name}' is not possible: {reason}")]
    InvalidType { name: String, reason: String },
    /// The variable cannot exist in a PLC.
    #[error("The variable '{name}' is not possible: {reason}")]
    InvalidVariable { name: String, reason: String },
    /// The text has a character that the encoding of the PLC does not have.
    #[error("The text '{text}' cannot be stored in the encoding of the PLC")]
    InvalidText { text: String },
    /// A text or list is longer than its length field can say.
    #[error("Too long: {got}, but at most {max} are possible")]
    TooLong { max: usize, got: usize },
    /// The entry of a type cannot be read.
    #[error("Invalid type info: {0}")]
    InvalidTypeInfo(#[from] AdsTypeInfoError),
}

/// Error returned when a `.tmc` file cannot be loaded by an [`AdsTmcFile`](super::AdsTmcFile).
#[cfg(feature = "tmc")]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AdsTmcError {
    /// The text is not XML.
    #[error("Invalid XML: {reason}")]
    InvalidXml { reason: String },
    /// Something is missing or has an unexpected value.
    #[error("Invalid entry in line {line}: {reason}")]
    InvalidEntry { line: u32, reason: String },
    /// The file is for a PLC with another pointer size than the types.
    #[error("The file is for '{platform}', but the types are for pointers of {pointer_size} bytes")]
    WrongPlatform { platform: String, pointer_size: u8 },
    /// The variables cannot be loaded, because the file is not from one PLC project.
    #[error("The file is not from one PLC project: {reason}")]
    NotOnePlc { reason: String },
    /// The variables have fixed addresses, so they can only go into an empty set.
    #[error("There are already variables in the set")]
    NotEmpty,
    /// A type or variable cannot be described.
    #[error(transparent)]
    Describe(#[from] AdsDescribeError),
}
