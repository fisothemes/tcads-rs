#[cfg(feature = "blocking")]
pub mod blocking;
mod multi;
mod rpc;
pub mod symbol_cache;
#[cfg(feature = "tokio")]
pub mod tokio;

/// The variable in which every TwinCAT 3 PLC program counts its online changes.
const ONLINE_CHANGE_COUNT: &str = "TwinCAT_SystemInfoVarList._AppInfo.OnlineChangeCnt";

#[cfg(test)]
mod test_types;
