#![doc = include_str!("../README.md")]

/// ADS protocol primitives and wire-format types.
///
/// This module contains the fundamental enums and constants defined by the Beckhoff
/// specification, including [`AdsState`], [`AdsReturnCode`], and [`AdsTransMode`].
/// It also provides helper types for ADS-specific data like [`AdsString`](ads::AdsString) and
/// [`WindowsFileTime`].
pub mod ads;

/// AMS layer addressing and router management.
///
/// Handles the outer layer of the protocol: network addressing via [`AmsNetId`]
/// and [`AmsAddr`], as well as the specialized commands used to communicate
/// with the AMS Router itself (e.g. [`PortConnect`](AmsCommand::PortConnect)).
pub mod ams;

/// The [`AmsFrame`], which carries everything that goes through an AMS router.
pub mod frame;

/// High-level, type-safe Request and Response definitions.
///
/// This is the primary entry point for building clients or servers. Every ADS
/// command has a corresponding pair of structs here that handle the byte-level
/// math of the protocol. Most types here follow the "Borrowed vs Owned" pattern
/// to allow for zero-copy parsing directly from the wire.
pub mod protocol;

pub use ads::{
    AdsArrayInfo, AdsAttribute, AdsCoeAccess, AdsCoeEntryInfo, AdsCoeObjectInfo, AdsCoeObjectKind,
    AdsCoeObjectList, AdsCommand, AdsDeviceVersion, AdsEnumInfo, AdsError,
    AdsEtherCatFrameCounters, AdsEtherCatIdentity, AdsEtherCatLinkFlags, AdsEtherCatSlaveState,
    AdsEtherCatState, AdsEvent, AdsEventArgument, AdsEventChange, AdsEventChangeKind,
    AdsEventConfirmation, AdsEventSeverity, AdsEventType, AdsFieldInfo, AdsFileAttributes,
    AdsFileEntry, AdsFileFlags, AdsFileHandle, AdsFilePathType, AdsFileSeekOrigin, AdsFileStatus,
    AdsHeader, AdsIoDevice, AdsIpAddressInfo, AdsLicenseCheck, AdsLicenseOnlineInfo,
    AdsLicenseStatus, AdsMethodFlags, AdsMethodInfo, AdsMethodParamFlags, AdsMethodParamInfo,
    AdsMethodReturnTypeInfo, AdsNetworkAdapter, AdsNotificationAttrib, AdsNotificationHandle,
    AdsOsType, AdsOsVersion, AdsPlatform, AdsPortFlags, AdsPortInfo, AdsPortType,
    AdsProductVersion, AdsR0CpuLatency, AdsR0CpuSettings, AdsRefactorInfo, AdsRemoteInfo,
    AdsReturnCode, AdsRouteFlags, AdsRouteInfo, AdsRouterInfo, AdsState, AdsStringEncoding,
    AdsSymbol2Flags, AdsSymbolFlags, AdsSymbolInfo, AdsSymbolInfoIterator,
    AdsSymbolInfoIteratorOwned, AdsSymbolUploadFlags, AdsSymbolUploadInfo, AdsSymbolUploadInfoV1,
    AdsSymbolUploadInfoV2, AdsSymbolUploadInfoV3, AdsSystemState, AdsSystemStateFlags,
    AdsTargetType, AdsTaskAccount, AdsTimeZoneChange, AdsTimeZoneInfo, AdsTimeZonePeriod,
    AdsTransMode, AdsTransportType, AdsTypeCategory, AdsTypeFlags, AdsTypeId, AdsTypeInfo,
    AdsTypeInfoIterator, AdsTypeInfoIteratorOwned, AmsLoggerMode, DeviceState, Guid, IndexGroup,
    IndexOffset, InvokeId, LogEntry, LogMessageType, StateFlag, SumAddNotificationIter,
    SumAddNotificationRequest, SumAddNotificationResponse, SumDeleteNotificationIter,
    SumDeleteNotificationResponse, SumReadRequest, SumReadResponse, SumReadResponseIter,
    SumReadResponseOwned, SumReadWriteRequest, SumReadWriteRequestOwned, SumReadWriteResponse,
    SumReadWriteResponseIter, SumReadWriteResponseOwned, SumWriteIter, SumWriteRequest,
    SumWriteRequestOwned, SumWriteResponse, SymbolHandle, WinRegistryHive, WinRegistryValue,
    WinRegistryValueType, WindowsFileTime,
};
pub use ams::{
    AmsAddr, AmsCommand, AmsError, AmsNetId, AmsPort, AmsTcpHeader, RouterState, RuntimeType,
};
pub use frame::{AMS_FRAME_MAX_LEN, AmsFrame};
pub use protocol::{AdsNotificationSampleOwned, ProtocolError};
