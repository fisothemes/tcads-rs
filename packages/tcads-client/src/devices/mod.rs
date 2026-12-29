pub mod ads_device;
pub mod ams_logger;
pub mod coe;
pub mod ethercat_master;
pub mod event_logger;
pub mod io;
pub mod license;
pub mod logger;
pub mod realtime;
pub mod router;
pub mod runtime;
pub mod system_service;
pub mod task;

#[cfg(feature = "blocking")]
pub mod blocking {
    pub use super::ads_device::blocking::{AdsDevice, AdsDeviceExt, StateReceiver};
    pub use super::ams_logger::blocking::AdsAmsLogger;
    pub use super::coe::blocking::AdsCoe;
    pub use super::ethercat_master::blocking::AdsEtherCatMaster;
    pub use super::event_logger::blocking::{AdsEventLogger, AdsEventReceiver};
    pub use super::io::blocking::AdsIo;
    pub use super::license::blocking::AdsLicense;
    pub use super::logger::blocking::{AdsLogger, LogEntryReceiver};
    pub use super::realtime::blocking::AdsRealtime;
    pub use super::router::blocking::AdsRouter;
    pub use super::runtime::blocking::{
        AdsRuntime, ReadMultiValues, ReadMultiValuesIter, SymbolVersionReceiver, ValueReceiver,
        WriteMultiValues,
    };
    pub use super::system_service::blocking::AdsSystemService;
    pub use super::task::blocking::AdsTask;
    pub use crate::AdsNotification;
    pub use crate::notification::channel::blocking::NotificationReceiver;
}

#[cfg(feature = "tokio")]
pub mod tokio {
    pub use super::ads_device::tokio::{AdsDevice, AdsDeviceExt, StateReceiver};
    pub use super::ams_logger::tokio::AdsAmsLogger;
    pub use super::coe::tokio::AdsCoe;
    pub use super::ethercat_master::tokio::AdsEtherCatMaster;
    pub use super::event_logger::tokio::{AdsEventLogger, AdsEventReceiver};
    pub use super::io::tokio::AdsIo;
    pub use super::license::tokio::AdsLicense;
    pub use super::logger::tokio::{AdsLogger, LogEntryReceiver};
    pub use super::realtime::tokio::AdsRealtime;
    pub use super::router::tokio::AdsRouter;
    pub use super::runtime::tokio::{
        AdsRuntime, ReadMultiValues, ReadMultiValuesIter, SymbolVersionReceiver, ValueReceiver,
        WriteMultiValues,
    };
    pub use super::system_service::tokio::AdsSystemService;
    pub use super::task::tokio::AdsTask;
    pub use crate::AdsNotification;
    pub use crate::notification::channel::tokio::NotificationReceiver;
}
