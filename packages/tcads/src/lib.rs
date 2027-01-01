#![doc = include_str!("../README.md")]

pub use tcads_client as client;
pub use tcads_core as core;
pub use tcads_io as io;
pub use tcads_serde as serde;
pub use tcads_server as server;

/// Macros that describe PLC types and methods, with the feature `derive`.
#[cfg(feature = "derive")]
pub mod derive {
    #[doc(inline)]
    pub use tcads_derive::__TcadsAdsType as AdsType;
    #[doc(inline)]
    pub use tcads_derive::__tcads_ads_methods as ads_methods;
}
