use super::symbol_cache::{SharedSymbolCache, SymbolCache, SymbolEntry};
use super::{ONLINE_CHANGE_COUNT, multi, rpc};
use crate::devices::tokio::{AdsDevice, AdsDeviceExt};
use crate::notification::AdsNotification;
use crate::notification::channel::tokio::NotificationReceiver;
use crate::notification::guard::tokio::NotificationGuard;
use futures_core::Stream;
use indexmap::IndexSet;
use std::collections::{HashMap, VecDeque};
use std::marker::PhantomData;
use std::net::ToSocketAddrs;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};
use std::time::Duration;
use tcads_core::{
    AdsError, AdsNotificationAttrib, AdsNotificationHandle, AdsReturnCode, AdsStringEncoding,
    AdsSymbolInfo, AdsSymbolInfoIteratorOwned, AdsSymbolUploadInfo, AdsSymbolUploadInfoV3,
    AdsTransMode, AdsTypeInfo, AdsTypeInfoIteratorOwned, AmsAddr, AmsPort, IndexGroup, IndexOffset,
    SumReadRequest, SumReadWriteRequest, SumWriteRequest, SymbolHandle,
};
use tokio::sync::mpsc::error::TryRecvError;

/// A high-level client for interacting with a specific TwinCAT runtime.
///
/// [`AdsRuntime`] provides specialized methods for querying a target runtime device's memory
/// layout, including Symbol (variable) metadata, values, and Data Type definitions.
///
/// It is bound to a single target address ([`AmsAddr`]). Common target ports include:
/// - **851** (and **801–899**): PLC runtimes (851 is the default first TC3 PLC task).
/// - **301–399**: FreeTasks.
///
/// Clones share the connection and the symbol cache.
#[derive(Debug, Clone)]
pub struct AdsRuntime {
    device: AdsDevice,
    target: AmsAddr,
    symbols: SharedSymbolCache,
}

impl AdsRuntime {
    /// Connects to the target run-time ADS device using its AMS address via the local AMS router.
    ///
    /// See [`AdsDevice::connect`] for further details.
    pub async fn connect(
        target: impl Into<AmsAddr>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout).await?;
        let device = Self::new(device, target.into());
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Connects to a target ADS device whose runtime [`AmsNetId`](tcads_core::AmsNetId) is the
    /// same as the local Net ID via the local AMS router.
    ///
    /// This is usually the case when you have configured the Target System on TwinCAT to be
    /// `<Local>`. This will not work for UmRT (User-Mode Runtime) or other target systems. Use
    /// [`AdsRuntime::connect`] for those.
    ///
    /// See [`AdsDevice::connect`] and [`AdsDevice::get_local_net_id`] for more details.
    pub async fn connect_local(
        port: impl Into<AmsPort>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout.into()).await?;
        let target = AmsAddr::new(device.get_local_net_id().await?, port);
        let device = Self::new(device, target);
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Connects to a target ADS device using a remote AMS router.
    ///
    /// Use this if the system doesn't have a local router. The `source` address must be
    /// pre-configured as a static route on the remote router. This is usually found in the
    /// `StaticRoutes.xml` file on the device's disk.
    ///
    /// See [`AdsDevice::connect_remote`] for details.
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

    /// Creates an instance of the [`AdsRuntime`] by wrapping an existing [`AdsDevice`] and
    /// target address.
    ///
    /// Useful if you are sharing a connection with other ADS devices
    /// i.e. the [`Logger`](crate::devices::blocking::AdsLogger) ADS device.
    pub fn new(device: AdsDevice, target: AmsAddr) -> Self {
        Self {
            device,
            target,
            symbols: SharedSymbolCache::default(),
        }
    }

    /// Shuts down the underlying connection.
    ///
    /// See [`AdsDevice::shutdown`] for more details.
    pub async fn shutdown(self) {
        self.device.shutdown().await
    }

    /// Fetches and caches the symbol upload metadata from the PLC.
    ///
    /// This is metadata describing the symbols and data types available on a PLC runtime.
    pub async fn get_upload_info(&self) -> crate::Result<AdsSymbolUploadInfo> {
        let bytes = self
            .device
            .read(
                self.target,
                IndexGroup::SYMBOL_UPLOAD_INFO2,
                IndexOffset::ZERO,
                AdsSymbolUploadInfoV3::LENGTH as u32,
            )
            .await?;
        Ok(AdsSymbolUploadInfo::try_from(bytes.as_ref()).map_err(AdsError::from)?)
    }

    /// Fetches the current Symbol Version of the PLC runtime.
    ///
    /// The Symbol Version changes whenever the PLC's symbol configuration is
    /// updated (e.g. during a Login with download or a complete program reactivation).
    pub async fn get_symbol_version(&self) -> crate::Result<u8> {
        let bytes = self
            .device
            .read(
                self.target,
                IndexGroup::SYMBOL_VERSION,
                IndexOffset::ZERO,
                1,
            )
            .await?;

        if bytes.len() != 1 {
            return Err(AdsError::UnexpectedDataLength {
                expected: 1,
                got: bytes.len(),
            }
            .into());
        }

        Ok(bytes[0])
    }

    /// Subscribes to Symbol Version change notifications.
    ///
    /// The Symbol Version increments on a Login with download. An Online Change does not
    /// change it, confirmed by reading [`get_symbol_version`](Self::get_symbol_version)
    /// before and after an Online Change: the value was unchanged and no notification
    /// fired. An Online Change can still change the type of a symbol, so do not rely on this
    /// subscription to notice one. See [`read_value`](Self::read_value).
    ///
    /// A restart of the TwinCAT system you are connected to ends this subscription, even if the
    /// connection to the router survives:
    /// the receiver's next call returns [`Err(Error::Disconnected)`](crate::Error::Disconnected)
    /// rather than a version byte. Treat that error as a stronger signal than any
    /// individual notification. It means you must subscribe again and unconditionally re-fetch
    /// the symbol version (and any [`AdsSymbolInfo`]/[`AdsTypeInfo`]/[`SymbolHandle`] you
    /// were relying on) rather than assume nothing changed just because you didn't see a
    /// notification for it.
    ///
    /// Returns a [`SymbolVersionReceiver`] that decodes each notification into an
    /// [`AdsNotification`] holding the new version byte and when the PLC reported it. The subscription is cancelled automatically when the receiver is
    /// dropped, or explicitly via [`SymbolVersionReceiver::unsubscribe`].
    pub async fn subscribe_symbol_version(
        &self,
    ) -> crate::Result<(SymbolVersionReceiver, AdsNotificationHandle)> {
        let (rx, notif_handle) = self
            .device
            .add_notification(
                self.target,
                IndexGroup::SYMBOL_VERSION,
                IndexOffset::ZERO,
                AdsNotificationAttrib::new(
                    1,
                    AdsTransMode::ServerOnChange,
                    Duration::ZERO,
                    Duration::ZERO,
                ),
            )
            .await?;

        let guard = NotificationGuard::new(notif_handle, self.target, self.device.clone());
        let rx = SymbolVersionReceiver::new(rx, guard);
        Ok((rx, notif_handle))
    }

    /// Reads how many online changes were made since the last download.
    ///
    /// Every online change raises the count by one, and a download sets it back to `0`. To notice a
    /// download as well, compare the [symbol version](Self::get_symbol_version) too.
    ///
    /// The count is read by name, so the call does not use the symbol cache.
    ///
    /// # Errors
    ///
    /// Fails with [`AdsErrDeviceSymbolNotFound`](AdsReturnCode::AdsErrDeviceSymbolNotFound) if the
    /// target does not have the variable
    /// `TwinCAT_SystemInfoVarList._AppInfo.OnlineChangeCnt`. Every TwinCAT 3 PLC program has it.
    pub async fn get_online_change_count(&self) -> crate::Result<u32> {
        let bytes = self
            .device
            .read_write(
                self.target,
                IndexGroup::SYMBOL_VALUE_BY_NAME,
                IndexOffset::ZERO,
                4,
                ONLINE_CHANGE_COUNT,
            )
            .await?;

        let bytes = bytes
            .as_slice()
            .try_into()
            .map_err(|_| AdsError::UnexpectedDataLength {
                expected: 4,
                got: bytes.len(),
            })?;

        Ok(u32::from_le_bytes(bytes))
    }

    /// Subscribes to the number of online changes since the last download.
    ///
    /// The PLC sends the current count right away, and the new one after every online change. When a
    /// new count arrives, call [`invalidate_symbol_cache`](Self::invalidate_symbol_cache) and
    /// subscribe again to values whose type may be different now. This subscription is not affected
    /// by clearing the cache.
    ///
    /// A download ends the subscription with
    /// [`Error::HandleInvalidated`](crate::Error::HandleInvalidated), like any other from
    /// [`subscribe_value`](Self::subscribe_value). Subscribe again after it.
    ///
    /// There is a short moment before the new count arrives, in which values can still be decoded
    /// with their old type.
    pub async fn subscribe_online_change_count(
        &self,
    ) -> crate::Result<(ValueReceiver<u32>, AdsNotificationHandle)> {
        self.subscribe_value(
            ONLINE_CHANGE_COUNT,
            AdsTransMode::ServerOnChange,
            Duration::ZERO,
            Duration::ZERO,
        )
        .await
    }

    /// Fetches a symbol handle by its instance path (e.g. `"MAIN.nCount"`)
    pub async fn get_handle_by_name(&self, name: impl AsRef<str>) -> crate::Result<SymbolHandle> {
        let resp = self
            .device
            .read_write(
                self.target,
                IndexGroup::SYMBOL_HANDLE_BY_NAME,
                IndexOffset::ZERO,
                4,
                name.as_ref(),
            )
            .await?;

        if resp.len() != 4 {
            return Err(AdsError::UnexpectedDataLength {
                expected: 4,
                got: resp.len(),
            }
            .into());
        }

        Ok(SymbolHandle::from_bytes([
            resp[0], resp[1], resp[2], resp[3],
        ]))
    }

    /// Fetches multiple symbol handles in a single network transaction.
    pub async fn get_multi_handles_by_name<'a, I, S>(
        &self,
        names: I,
    ) -> crate::Result<impl Iterator<Item = crate::Result<SymbolHandle>>>
    where
        I: IntoIterator<Item = &'a S>,
        I::IntoIter: ExactSizeIterator,
        S: AsRef<str> + 'a + ?Sized,
    {
        let reqs: Vec<_> = names
            .into_iter()
            .map(|name| {
                SumReadWriteRequest::new(
                    IndexGroup::SYMBOL_HANDLE_BY_NAME,
                    IndexOffset::ZERO,
                    4,
                    name.as_ref().as_bytes(),
                )
            })
            .collect();

        let resp = self.device.read_write_multi(self.target, reqs).await?;

        let results = resp
            .into_iter()
            .map(|res| match res {
                Ok(chunk) => Ok(SymbolHandle::from_bytes([
                    chunk[0], chunk[1], chunk[2], chunk[3],
                ])),
                Err(err) => Err(crate::Error::from(err)),
            })
            .collect::<Vec<_>>();

        Ok(results.into_iter())
    }

    /// Releases a symbol handle.
    ///
    /// # Note
    ///
    /// TwinCAT 3 gives every client the same handle for a symbol, and the handle was seen to go on
    /// working for all of them however often it was released.
    pub async fn release_handle(&self, handle: SymbolHandle) -> crate::Result<()> {
        self.device
            .write(
                self.target,
                IndexGroup::SYMBOL_RELEASE_HANDLE,
                IndexOffset::ZERO,
                handle.to_bytes(),
            )
            .await
    }

    /// Releases multiple symbol handles.
    pub async fn release_multi_handles<'a, I>(
        &self,
        handles: I,
    ) -> crate::Result<impl Iterator<Item = crate::Result<()>>>
    where
        I: IntoIterator<Item = &'a SymbolHandle>,
        I::IntoIter: ExactSizeIterator,
    {
        // Collected, because holding the closure over the `.await` would keep this future out of
        // `tokio::spawn`.
        let reqs: Vec<_> = handles
            .into_iter()
            .map(|handle| {
                SumWriteRequest::new(
                    IndexGroup::SYMBOL_RELEASE_HANDLE,
                    IndexOffset::ZERO,
                    handle.as_bytes(),
                )
            })
            .collect();

        let resp = self.device.write_multi(self.target, reqs).await?;

        let results = resp
            .into_iter()
            .map(|res| res.map_err(crate::Error::from))
            .collect::<Vec<_>>();

        Ok(results.into_iter())
    }

    /// Reads a value from the symbol as raw bytes using a handle.
    pub async fn read_bytes_by_handle(
        &self,
        handle: SymbolHandle,
        length: usize,
    ) -> crate::Result<Vec<u8>> {
        self.device
            .read(
                self.target,
                IndexGroup::SYMBOL_VALUE_BY_HANDLE,
                handle.as_u32().into(),
                length as u32,
            )
            .await
    }

    /// Reads multiple values as bytes using their handles.
    pub async fn read_multi_as_bytes_by_handle<I>(
        &self,
        items: I,
    ) -> crate::Result<impl Iterator<Item = crate::Result<Vec<u8>>>>
    where
        I: IntoIterator<Item = (SymbolHandle, usize)>,
        I::IntoIter: ExactSizeIterator,
    {
        let reqs: Vec<_> = items
            .into_iter()
            .map(|(handle, len)| {
                SumReadRequest::new(
                    IndexGroup::SYMBOL_VALUE_BY_HANDLE,
                    handle.as_u32().into(),
                    len as u32,
                )
            })
            .collect();

        let resp = self.device.read_multi(self.target, reqs).await?;

        let results = resp
            .into_iter()
            .map(|res| match res {
                Ok(chunk) => Ok(chunk.to_vec()),
                Err(err) => Err(crate::Error::from(err)),
            })
            .collect::<Vec<_>>();

        Ok(results.into_iter())
    }

    /// Reads raw bytes from a symbol directly using its absolute memory location
    /// ([`IndexGroup`] and [`IndexOffset`]) provided by its [`AdsSymbolInfo`].
    pub async fn read_bytes_by_info(&self, info: &AdsSymbolInfo) -> crate::Result<Vec<u8>> {
        self.device
            .read(
                self.target,
                info.index_group(),
                info.index_offset(),
                info.size(),
            )
            .await
    }

    /// Reads raw bytes from multiple symbols directly using their absolute memory locations
    /// ([`IndexGroup`] and [`IndexOffset`]) provided by their [`AdsSymbolInfo`]s in a single
    /// network transaction.
    pub async fn read_multi_as_bytes_by_info<'a, I>(
        &self,
        infos: I,
    ) -> crate::Result<impl Iterator<Item = crate::Result<Vec<u8>>>>
    where
        I: IntoIterator<Item = &'a AdsSymbolInfo>,
        I::IntoIter: ExactSizeIterator,
    {
        let reqs = infos
            .into_iter()
            .map(|info| SumReadRequest::new(info.index_group(), info.index_offset(), info.size()));

        let resp = self.device.read_multi(self.target, reqs).await?;

        let results = resp
            .into_iter()
            .map(|res| match res {
                Ok(chunk) => Ok(chunk.to_vec()),
                Err(err) => Err(crate::Error::from(err)),
            })
            .collect::<Vec<_>>();

        Ok(results.into_iter())
    }

    /// Reads a symbol's value by instance path and deserializes it into `T`.
    ///
    /// Symbol info, type closure, and handle are resolved on first use and cached;
    /// subsequent reads of the same path cost a single ADS read. Paths support
    /// TwinCAT pointer dereference syntax (`"MAIN.pValue^.nValue"`); reference
    /// (`REFERENCE TO`) symbols read as their base type automatically.
    ///
    /// If the PLC has invalidated the handle, on a login with download or because an online change
    /// deleted the variable, this returns
    /// [`Error::HandleInvalidated`](crate::Error::HandleInvalidated) after flushing
    /// the cache, and the caller decides whether to retry.
    ///
    /// See [`subscribe_symbol_version`](Self::subscribe_symbol_version) for more info on version
    /// changes.
    ///
    /// # Online changes
    ///
    /// An online change can change the type of a symbol without invalidating its handle. The PLC
    /// then reports no error, and the value is decoded with the old, cached type. After an online
    /// change that touches the types you use, call
    /// [`invalidate_symbol_cache`](Self::invalidate_symbol_cache).
    pub async fn read_value<T>(&self, path: impl AsRef<str>) -> crate::Result<T>
    where
        T: serde::de::DeserializeOwned,
    {
        let path = path.as_ref();
        let (cache, entry) = self.resolve_symbol(path).await?;

        let (handle, size, type_info, encoding) = {
            let guard = entry.read()?;
            (
                guard
                    .handle()
                    .expect("resolve_symbol always attaches a handle"),
                guard.size(),
                guard.type_info().clone(),
                guard.encoding(),
            )
        };

        let bytes = self
            .read_bytes_by_handle(handle, size as usize)
            .await
            .map_err(|err| self.map_stale(err, &cache, path))?;

        tcads_serde::from_bytes_with(&bytes, &type_info, &*cache.types()?, encoding)
            .map_err(Into::into)
    }

    /// Reads a batch of symbol values.
    ///
    /// See [`read_value`](Self::read_value) for more details.
    pub async fn read_multi_values<S: AsRef<str>>(
        &self,
        paths: impl IntoIterator<Item = S>,
    ) -> crate::Result<ReadMultiValues> {
        ReadMultiValues::read(self, paths).await
    }

    /// Subscribes to value-change notifications for a symbol by instance path.
    ///
    /// Resolves the symbol the same way [`read_value`](Self::read_value) does
    /// (cached after the first call), then subscribes on its handle via
    /// `SYMBOL_VALUE_BY_HANDLE`. `trans_mode`, `max_delay`, and `cycle_time`
    /// are passed straight through to [`AdsNotificationAttrib`]; use
    /// [`AdsTransMode::ServerOnChange`] for push-on-change, or
    /// [`AdsTransMode::ServerCycle`] with a `cycle_time` for polling at a
    /// fixed interval, useful for fast-changing values where on-change would
    /// flood the subscription.
    ///
    /// Returns a [`ValueReceiver<T>`] that decodes each sample into an
    /// [`AdsNotification<T>`]: the value and the PLC time it was sampled at. With a
    /// non-zero `max_delay` the PLC batches samples, so this timestamp, not the time
    /// you receive the item, is when the value was true.
    ///
    /// # Handle invalidation
    ///
    /// Unlike `read_value`/`write_value`, this subscription has no read/write
    /// call of its own that can fail with `AdsErrDeviceSymbolVersionInvalid`
    /// when the PLC invalidates the handle backing it: it's push,
    /// not pull. Instead, the PLC pushes a single zero-length sample on this
    /// subscription to signal exactly that. [`ValueReceiver`] treats a
    /// zero-length sample as [`Error::HandleInvalidated`](crate::Error::HandleInvalidated),
    /// flushing the symbol cache the same as a failed `read_value`/`write_value`
    /// call would. It does **not** auto-resubscribe: the PLC program may have
    /// altered the symbol's type or size, so silently reinterpreting whatever
    /// arrives next under a possibly-changed layout would be worse than
    /// surfacing the problem. Call `subscribe_value` again once you've decided
    /// that's safe.
    ///
    /// # Online changes
    ///
    /// An online change can change the type of a symbol without invalidating its handle. The PLC
    /// then reports no error, and the value is decoded with the old, cached type. After an online
    /// change that touches the types you use, call
    /// [`invalidate_symbol_cache`](Self::invalidate_symbol_cache)
    /// and subscribe again.
    pub async fn subscribe_value<T>(
        &self,
        path: impl AsRef<str>,
        trans_mode: AdsTransMode,
        max_delay: Duration,
        cycle_time: Duration,
    ) -> crate::Result<(ValueReceiver<T>, AdsNotificationHandle)>
    where
        T: serde::de::DeserializeOwned,
    {
        let path = path.as_ref();
        let (cache, entry) = self.resolve_symbol(path).await?;

        let (handle, size, type_info, encoding) = {
            let guard = entry.read()?;
            (
                guard
                    .handle()
                    .expect("resolve_symbol always attaches a handle"),
                guard.size(),
                guard.type_info().clone(),
                guard.encoding(),
            )
        };

        let (rx, notif_handle) = self
            .device
            .add_notification(
                self.target,
                IndexGroup::SYMBOL_VALUE_BY_HANDLE,
                handle.as_u32().into(),
                AdsNotificationAttrib::new(size, trans_mode, max_delay, cycle_time),
            )
            .await?;

        let guard = NotificationGuard::new(notif_handle, self.target, self.device.clone());
        let rx = ValueReceiver::new(rx, guard, cache, Arc::from(path), type_info)
            .with_encoding(encoding);
        Ok((rx, notif_handle))
    }

    /// Writes a value to the symbol as raw bytes using a handle.
    pub async fn write_bytes_by_handle(
        &self,
        handle: SymbolHandle,
        data: impl Into<Vec<u8>>,
    ) -> crate::Result<()> {
        self.device
            .write(
                self.target,
                IndexGroup::SYMBOL_VALUE_BY_HANDLE,
                handle.as_u32().into(),
                data,
            )
            .await
    }

    pub async fn write_multi_as_bytes_by_handle<'a, I>(
        &self,
        items: I,
    ) -> crate::Result<impl Iterator<Item = crate::Result<()>>>
    where
        I: IntoIterator<Item = (SymbolHandle, &'a [u8])>,
        I::IntoIter: ExactSizeIterator,
    {
        let reqs: Vec<_> = items
            .into_iter()
            .map(|(handle, data)| {
                SumWriteRequest::new(
                    IndexGroup::SYMBOL_VALUE_BY_HANDLE,
                    handle.as_u32().into(),
                    data,
                )
            })
            .collect();

        let resp = self.device.write_multi(self.target, reqs).await?;

        let results = resp
            .into_iter()
            .map(|res| res.map_err(crate::Error::from))
            .collect::<Vec<_>>();

        Ok(results.into_iter())
    }

    /// Writes raw bytes to a symbol directly using its absolute memory location
    /// ([`IndexGroup`] and [`IndexOffset`]) provided by its [`AdsSymbolInfo`].
    pub async fn write_bytes_by_info(
        &self,
        info: &AdsSymbolInfo,
        data: impl Into<Vec<u8>>,
    ) -> crate::Result<()> {
        self.device
            .write(self.target, info.index_group(), info.index_offset(), data)
            .await
    }

    /// Writes raw bytes to multiple symbols directly using their absolute memory locations
    /// provided by their [`AdsSymbolInfo`] in a single network transaction.
    pub async fn write_multi_as_bytes_by_info<'a, I, S, D>(
        &self,
        items: I,
    ) -> crate::Result<impl Iterator<Item = crate::Result<()>>>
    where
        I: IntoIterator<Item = &'a (S, D)>,
        I::IntoIter: ExactSizeIterator,
        S: AsRef<AdsSymbolInfo> + 'a,
        D: AsRef<[u8]> + 'a,
    {
        let reqs: Vec<_> = items
            .into_iter()
            .map(|(info, data)| {
                SumWriteRequest::new(
                    info.as_ref().index_group(),
                    info.as_ref().index_offset(),
                    data.as_ref(),
                )
            })
            .collect();

        let resp = self.device.write_multi(self.target, reqs).await?;

        let results = resp
            .into_iter()
            .map(|res| res.map_err(crate::Error::from))
            .collect::<Vec<_>>();

        Ok(results.into_iter())
    }

    /// Serializes `value` and writes it to the symbol at `path`.
    ///
    /// `value` must cover every field of the symbol's type. For types containing
    /// function block instances (directly, in fields, or as array elements) the
    /// write is a read-modify-write cycle: current bytes are read, the value is
    /// serialized over them (preserving vtable headers and any other hidden
    /// bytes), and the result is written back. Plain structs, arrays, strings,
    /// and primitives are written directly with no extra read.
    ///
    /// Pointer-typed fields are written as the opaque integer the value supplies;
    /// preserving their contents is the caller's responsibility.
    ///
    /// See [`read_value`](Self::read_value) for caching and invalidation behavior. If an online
    /// change gave the symbol another type, the PLC accepts a write with the old one, and part of
    /// the variable is overwritten.
    pub async fn write_value(
        &self,
        path: impl AsRef<str>,
        value: impl serde::Serialize,
    ) -> crate::Result<()> {
        let path = path.as_ref();
        let (cache, entry) = self.resolve_symbol(path).await?;

        let (handle, size, requires_rmw, type_info, encoding) = {
            let guard = entry.read()?;
            (
                guard
                    .handle()
                    .expect("resolve_symbol always attaches a handle"),
                guard.size(),
                guard.requires_rmw(),
                guard.type_info().clone(),
                guard.encoding(),
            )
        };

        let mut buf = if requires_rmw {
            self.read_bytes_by_handle(handle, size as usize)
                .await
                .map_err(|err| self.map_stale(err, &cache, path))?
        } else {
            vec![0u8; size as usize]
        };

        tcads_serde::to_bytes_with(value, &mut buf, &type_info, &*cache.types()?, encoding)?;

        self.write_bytes_by_handle(handle, buf)
            .await
            .map_err(|err| self.map_stale(err, &cache, path))
    }

    /// Creates a new instance of [`WriteMultiValues`] for executing a
    /// heterogeneous batch write operation.
    ///
    /// See [`write_value`](Self::write_value) for more details.
    pub fn write_multi_values(&self) -> WriteMultiValues<'_> {
        WriteMultiValues::new(self)
    }

    /// Calls a Remote Procedure Call (RPC) method on a TwinCAT Function Block or Interface.
    ///
    /// The method is looked up case-insensitively against the instance's type. For the RPC
    /// call to succeed, the target method in the PLC must be explicitly decorated with the
    /// `{attribute 'TcRpcEnable'}` pragma.
    ///
    /// # Parameter Mapping
    ///
    /// TwinCAT RPC methods are composed of `VAR_INPUT`, `VAR_OUTPUT`, `VAR_IN_OUT`, and a
    /// `RETURN` value. This function maps them to Rust types based on the number of
    /// parameters on each side.
    ///
    /// ## Inputs (`inputs` argument)
    ///
    /// Provide values for all `VAR_INPUT` and `VAR_IN_OUT` parameters in their declared
    /// order:
    ///
    /// - **Zero Inputs:** pass the unit type `()`.
    /// - **One Input:** pass the value directly (e.g. `100i32`). Do **not** wrap it in a
    ///   one-element tuple or array. The single-field path treats a sequence as the value
    ///   of the parameter itself, so `[100]` would be interpreted as an array-typed
    ///   argument.
    /// - **Multiple Inputs:** pass any type that serializes as a fixed-length sequence such
    ///   as a tuple `(50i32, 25i32)`, tuple struct, named struct, `Vec<T>`, `[T; N]`, or
    ///   a dynamic [`PlcValue::Array`](tcads_serde::Value::Array).
    ///
    /// Inputs are matched to the PLC parameters **by position**, in declaration order.
    /// Field names on a struct are ignored: `#[serde(rename)]` has no effect, and
    /// `#[serde(skip)]` shifts all subsequent fields one position earlier. Each element is
    /// coerced to the PLC parameter at its index, so element types may differ:
    ///
    /// ```rust,no_run
    /// # use tcads_client::devices::tokio::AdsRuntime;
    /// # use tcads_core::AmsAddr;
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let device = AdsRuntime::connect(AmsAddr::from_local(851), None).await?;
    /// // VAR_INPUT fSpeed : LREAL; bEnabled : BOOL; sLabel : STRING(16); END_VAR
    /// device.rpc::<()>("MAIN.fbMotor", "Configure", (12.5f64, true, "MAIN.fbMotor")).await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// ## Outputs (`O` return type)
    ///
    /// Captures the `RETURN` value (if one exists), followed by all `VAR_OUTPUT` and
    /// `VAR_IN_OUT` parameters in their declared order.
    ///
    /// - **Zero Outputs:** use `()` for a typed call, or a dynamic type such as
    ///   [`PlcValue`](tcads_serde::Value), which receives an empty `Value::Array`.
    /// - **One Output:** parse directly into the bare type (e.g. `u32`, `[f64; 3]`,
    ///   `MyStruct`). Dynamic types also work: `PlcValue` receives the bare deserialized
    ///   value.
    /// - **Multiple Outputs:** use a concrete Rust tuple whose arity matches the PLC's
    ///   output count, or any dynamic type. `Vec<T>` and `PlcValue` receive an array of
    ///   length N in declaration order. A named struct also works, with its fields matched
    ///   to the outputs positionally, same rule as the input side.
    ///
    /// The distinction between typed and dynamic outputs is only about what the caller
    /// knows at compile time. Typed tuples give you one variant per arity, so the arity
    /// must be known when you write the call. Dynamic types route through
    /// `deserialize_any` and accept any arity at runtime.
    ///
    /// > [!NOTE]
    /// > On `VAR_IN_OUT`, these parameters appear on *both* sides of the transaction.
    /// > You send their initial value in the `inputs` argument, and receive their updated
    /// > value back in the `O` return type, located at their respective positions.
    ///
    /// ## Pointers
    ///
    /// The PLC does not take an address for a pointer, but the value it points to. With the attribute
    /// `TcRpcLengthIs`, it takes a list of values, and another parameter has their number. You pass
    /// both:
    ///
    /// ```rust,no_run
    /// # use tcads_client::devices::tokio::AdsRuntime;
    /// # use tcads_core::AmsAddr;
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let device = AdsRuntime::connect(AmsAddr::from_local(851), None).await?;
    /// // VAR_INPUT
    /// //     nCount : UDINT;
    /// //     {attribute 'TcRpcLengthIs' := 'nCount'}
    /// //     pData : POINTER TO DINT;
    /// // END_VAR
    /// let sum: i32 = device.rpc("MAIN.fbMath", "Sum", (3u32, vec![1, 2, 30])).await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The number counts values, not bytes. Only for a `PVOID`, a value is one byte. If the pointer is
    /// an output, you get a list back, such as a `Vec<i32>`.
    ///
    /// The length has to be a parameter of its own, before the pointer. Other parameters can be in
    /// between, and several pointers can have the same length. TwinCAT ignores the attribute for a
    /// member such as `stParam.nLen`, an array element, a parameter after the pointer, or a wrong name.
    /// It does not warn you, and the method then takes one value.
    ///
    /// A pointer in `VAR_OUTPUT` has to be set by the method, for example with `ADR`. Otherwise you get
    /// whatever is in memory there.
    ///
    /// For more than one dimension, the array type needs a name. Then you pass a list of arrays, such as
    /// `(2u32, [[1, 2, 3], [4, 5, 6]])`:
    ///
    /// ```text
    /// TYPE T_Row : ARRAY[0..2] OF DINT;
    /// END_TYPE
    ///
    /// {attribute 'TcRpcLengthIs' := 'nRows'}
    /// pRows : POINTER TO T_Row;
    /// ```
    ///
    /// A `POINTER TO ARRAY[0..2] OF DINT` does not work. The PLC wants an address for it, so with a
    /// length it fails with [`AddressExpected`](crate::Error::AddressExpected). The values of a
    /// `POINTER TO POINTER` are addresses in the PLC as well.
    ///
    /// # Arrays
    ///
    /// An array in `VAR_IN_OUT` and a `REFERENCE TO ARRAY` fail with
    /// [`AddressExpected`](crate::Error::AddressExpected) too, and nothing is sent. Give the array type a name,
    /// as above, and the PLC takes the values: `aRow : T_Row`. A normal input or output needs no name.
    ///
    /// # Type Inference
    ///
    /// The input type is inferred from the value you pass. Only the return type `O` needs
    /// to be named with the turbofish when it cannot be inferred from surrounding code.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use tcads_client::devices::tokio::AdsRuntime;
    /// # use tcads_core::AmsAddr;
    /// # use tcads_serde::Value as PlcValue;
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let device = AdsRuntime::connect(AmsAddr::from_local(851), None).await?;
    /// let fb_path = "MAIN.fbMath";
    ///
    /// // 1. Zero Inputs, Zero Outputs
    /// device.rpc::<()>(fb_path, "Reset", ()).await?;
    ///
    /// // 2. One Input, Zero Outputs
    /// device.rpc::<()>(fb_path, "SetValue", 100i32).await?;
    ///
    /// // 3. Zero Inputs, One Output
    /// let value: i32 = device.rpc(fb_path, "GetValue", ()).await?;
    ///
    /// // 4. Multiple Inputs, One Output
    /// let sum: i32 = device.rpc(fb_path, "SumValues", (50i32, 25i32)).await?;
    ///
    /// // 4a. Same call, dynamic inputs
    /// let sum: i32 = device.rpc(fb_path, "SumValues", vec![50i32, 25i32]).await?;
    ///
    /// // 4b. Same call, dynamic output
    /// let sum: PlcValue = device.rpc(fb_path, "SumValues", (50i32, 25i32)).await?;
    ///
    /// // 5. Multiple Inputs, Multiple Outputs
    /// let (quotient, remainder): (i32, i32) =
    ///     device.rpc(fb_path, "DivideValues", (100i32, 3i32)).await?;
    ///
    /// // 5a. Same call, dynamic output
    /// let pair: PlcValue = device.rpc(fb_path, "DivideValues", (100i32, 3i32)).await?;
    ///
    /// // 5b. Named structs work on both sides
    /// #[derive(serde::Serialize)]
    /// struct Args { numerator: i32, denominator: i32 }
    ///
    /// #[derive(serde::Deserialize)]
    /// struct DivideResult { quotient: i32, remainder: i32 }
    ///
    /// let r: DivideResult = device
    ///     .rpc(fb_path, "DivideValues", Args { numerator: 100, denominator: 3 })
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn rpc<O>(
        &self,
        fb_path: impl AsRef<str>,
        method_name: impl AsRef<str>,
        inputs: impl serde::Serialize,
    ) -> crate::Result<O>
    where
        O: serde::de::DeserializeOwned,
    {
        let fb_path = fb_path.as_ref();
        let method_name = method_name.as_ref();

        let (cache, entry) = self.resolve_symbol(fb_path).await?;
        let type_info = { entry.read()?.type_info().clone() };

        let method = rpc::find_method(&type_info, method_name)?;

        let mut frontier = rpc::missing_method_types(&cache, method)?;
        frontier.extend(rpc::missing_pointer_targets(&cache, method)?);
        for _ in 0..=multi::MAX_FETCH_LEVELS {
            if frontier.is_empty() {
                break;
            }
            let fetched: Vec<_> = self
                .get_multi_type_infos(&frontier)
                .await?
                .collect::<crate::Result<_>>()?;
            cache.insert_types(fetched)?;

            let mut next = rpc::missing_nested_types(&cache, frontier.iter().map(String::as_str))?;
            next.extend(rpc::missing_rpc_indirections(
                &cache,
                frontier.iter().map(String::as_str),
            )?);
            next.extend(rpc::missing_pointer_targets(&cache, method)?);
            frontier = next;
        }

        let (input_bytes, output_size, lengths) = {
            let types_guard = cache.types()?;
            let lengths = rpc::list_lengths(method, &inputs, &*types_guard)?;
            let in_fields = rpc::input_fields(method, &*types_guard, cache.encoding(), &lengths)?;
            let out_fields = rpc::output_fields(method, &*types_guard, cache.encoding(), &lengths)?;

            let input_bytes: Vec<u8> = if in_fields.len() == 1 {
                let mut buf = vec![0u8; in_fields[0].size() as usize];
                tcads_serde::to_rpc_field(inputs, &mut buf, &in_fields[0], &*types_guard)?;
                buf
            } else {
                let total: u32 = in_fields.iter().map(|f| f.size()).sum();
                let mut buf = vec![0u8; total as usize];
                tcads_serde::to_rpc_fields(inputs, &mut buf, Rc::from(in_fields), &*types_guard)?;
                buf
            };

            let output_size: u32 = out_fields.iter().map(|f| f.size()).sum();

            (input_bytes, output_size, lengths)
        };

        let cached_handle = { entry.read()?.method_handle(method.name()) };
        let handle = match cached_handle {
            Some(handle) => handle,
            None => {
                let handle = self
                    .get_handle_by_name(format!("{fb_path}#{}", method.name()))
                    .await?;
                entry
                    .write()
                    .map_err(|_| crate::Error::PoisonedLock)?
                    .set_method_handle(method.name(), handle);
                handle
            }
        };

        let response = self
            .device
            .read_write(
                self.target,
                IndexGroup::SYMBOL_VALUE_BY_HANDLE,
                handle.as_u32().into(),
                output_size,
                input_bytes.as_slice(),
            )
            .await
            .map_err(|err| self.map_stale(err, &cache, fb_path))?;

        let types_guard = cache.types()?;
        let out_fields = rpc::output_fields(method, &*types_guard, cache.encoding(), &lengths)?;

        if out_fields.len() == 1 {
            Ok(tcads_serde::from_rpc_field(
                &response,
                &out_fields[0],
                &*types_guard,
            )?)
        } else {
            Ok(tcads_serde::from_rpc_fields(
                &response,
                Rc::from(out_fields),
                &*types_guard,
            )?)
        }
    }

    /// Flushes the symbol cache: every cached handle, symbol entry, and type.
    ///
    /// Call after a symbol-version notification, a reconnect, or an online change that touches the
    /// types you use. Subscriptions keep the type they started with, so subscribe again as well.
    ///
    /// This affects every clone of this runtime. Calls and subscriptions that are already running
    /// are not disturbed.
    pub fn invalidate_symbol_cache(&self) {
        if let Ok(Some(cache)) = self.symbols.get() {
            cache.retire();
        }
    }

    /// Fetches the entire type dictionary and symbol table in two bulk round
    /// trips and populates the cache, so every symbol's metadata (type,
    /// size, whether it needs read-modify-write) is resolved before any
    /// [`read_value`](Self::read_value)/[`write_value`](Self::write_value)
    /// call touches it.
    ///
    /// # Note
    ///
    /// Costs two bulk transfers proportional to project size (hundreds of KB
    /// to a few MB on large projects), paid up front. Call it once after
    /// connecting if you'd rather pay that eagerly than have each symbol's
    /// first access pay its own smaller lazy cost.
    pub async fn preload(&self) -> crate::Result<()> {
        let cache = self.symbol_cache().await?;

        cache.insert_types(
            self.get_all_type_infos()
                .await?
                .collect::<crate::Result<Vec<_>>>()?,
        )?;

        for info in self.get_all_symbol_infos().await? {
            multi::store_preloaded(&cache, &info?)?;
        }

        Ok(())
    }

    /// Fetches the symbol or type entries of `names`, in order.
    ///
    /// Asks for `length` bytes for each entry, and then for more for the ones that did not fit.
    async fn fetch_entries(
        &self,
        index_group: IndexGroup,
        names: &[&str],
        length: u32,
    ) -> crate::Result<Vec<Result<Vec<u8>, AdsReturnCode>>> {
        let mut entries = vec![Ok(Vec::new()); names.len()];
        let mut remaining: Vec<usize> = (0..names.len()).collect();

        for length in [length, multi::MAX_ENTRY_LEN] {
            let mut too_long = Vec::new();

            for batch in remaining.chunks(multi::entries_per_batch(length)) {
                let requests: Vec<_> = batch
                    .iter()
                    .map(|&i| {
                        let name = names[i].as_bytes();
                        SumReadWriteRequest::new(index_group, IndexOffset::ZERO, length, name)
                    })
                    .collect();
                let answers = self.device.read_write_multi(self.target, requests).await?;

                for (&i, answer) in batch.iter().zip(answers.iter()) {
                    if multi::is_cut_short(&answer) {
                        too_long.push(i);
                    }
                    entries[i] = answer.map(<[u8]>::to_vec);
                }
            }

            remaining = too_long;
        }

        Ok(entries)
    }

    /// Fetches one symbol or type entry, like [`fetch_entries`](Self::fetch_entries).
    async fn fetch_entry(
        &self,
        index_group: IndexGroup,
        name: &str,
        length: u32,
    ) -> crate::Result<Vec<u8>> {
        let mut entries = self.fetch_entries(index_group, &[name], length).await?;
        Ok(entries.swap_remove(0)?)
    }

    /// Fetches the metadata for a specific Symbol by its instance path (e.g. `"MAIN.nCount"`).
    pub async fn get_symbol_info(&self, name: impl AsRef<str>) -> crate::Result<AdsSymbolInfo> {
        let entry = self
            .fetch_entry(
                IndexGroup::SYMBOL_INFO_BY_NAME_EX,
                name.as_ref(),
                multi::SYMBOL_INFO_LEN,
            )
            .await?;

        let encoding = self.text_encoding().await?;
        Ok(AdsSymbolInfo::try_from_slice(&entry, encoding)?.0)
    }

    /// Fetches metadata for multiple TwinCAT symbols by their instance paths.
    ///
    /// This takes one network transaction, or a few if there are very many symbols.
    pub async fn get_multi_symbol_infos<'a, I, S>(
        &self,
        names: I,
    ) -> crate::Result<impl Iterator<Item = crate::Result<AdsSymbolInfo>>>
    where
        I: IntoIterator<Item = &'a S>,
        I::IntoIter: ExactSizeIterator,
        S: AsRef<str> + 'a + ?Sized,
    {
        let names: Vec<&str> = names.into_iter().map(AsRef::as_ref).collect();
        let entries = self
            .fetch_entries(
                IndexGroup::SYMBOL_INFO_BY_NAME_EX,
                &names,
                multi::SYMBOL_INFO_LEN,
            )
            .await?;

        let encoding = self.text_encoding().await?;
        Ok(entries.into_iter().map(move |entry| {
            let (info, _) = AdsSymbolInfo::try_from_slice(&entry?, encoding)?;
            Ok(info)
        }))
    }

    /// Downloads the entire Symbol dictionary from the PLC.
    ///
    /// This executes a single bulk transfer. This method returns a lazy iterator that parses each
    /// [`AdsSymbolInfo`] struct from the returned network binary blob sequentially as you
    /// consume it.
    pub async fn get_all_symbol_infos(
        &self,
    ) -> crate::Result<impl Iterator<Item = crate::Result<AdsSymbolInfo>>> {
        let info = self.get_upload_info().await?;

        let blob_size = info.symbol_blob_size();

        let raw_blob = self
            .device
            .read(
                self.target,
                IndexGroup::SYMBOL_UPLOAD,
                IndexOffset::ZERO,
                blob_size,
            )
            .await?;

        Ok(
            AdsSymbolInfoIteratorOwned::new(raw_blob, info.text_encoding())
                .map(|res| res.map_err(crate::Error::from)),
        )
    }

    /// Fetches the Data Type definition of a specific type by name (e.g. `"BOOL"`).
    pub async fn get_type_info(&self, name: impl AsRef<str>) -> crate::Result<AdsTypeInfo> {
        let entry = self
            .fetch_entry(
                IndexGroup::DATA_TYPE_INFO_BY_NAME_EX,
                name.as_ref(),
                multi::TYPE_INFO_LEN,
            )
            .await?;

        let encoding = self.text_encoding().await?;
        Ok(AdsTypeInfo::try_from_slice(&entry, encoding)?.0)
    }

    /// Fetches multiple Data Type definitions.
    ///
    /// This takes one network transaction, or a few if there are very many or very large types.
    pub async fn get_multi_type_infos<'a, I, S>(
        &self,
        names: I,
    ) -> crate::Result<impl Iterator<Item = crate::Result<AdsTypeInfo>>>
    where
        I: IntoIterator<Item = &'a S>,
        I::IntoIter: ExactSizeIterator,
        S: AsRef<str> + 'a + ?Sized,
    {
        let names: Vec<&str> = names.into_iter().map(AsRef::as_ref).collect();
        let entries = self
            .fetch_entries(
                IndexGroup::DATA_TYPE_INFO_BY_NAME_EX,
                &names,
                multi::TYPE_INFO_LEN,
            )
            .await?;

        let encoding = self.text_encoding().await?;
        Ok(entries.into_iter().map(move |entry| {
            let (info, _) = AdsTypeInfo::try_from_slice(&entry?, encoding)?;
            Ok(info)
        }))
    }

    /// Downloads the entire Data Type dictionary from the PLC.
    ///
    /// The network request is made immediately to fetch the entire type blob,
    /// but the parsing happens lazily as you consume the returned iterator.
    pub async fn get_all_type_infos(
        &self,
    ) -> crate::Result<impl Iterator<Item = crate::Result<AdsTypeInfo>>> {
        let info = self.get_upload_info().await?;
        let size = info.data_type_blob_size().unwrap_or(1_048_576);

        let raw_blob = self
            .device
            .read(
                self.target,
                IndexGroup::DATA_TYPE_UPLOAD,
                IndexOffset::ZERO,
                size,
            )
            .await?;

        Ok(
            AdsTypeInfoIteratorOwned::new(raw_blob, info.text_encoding())
                .map(|res| res.map_err(crate::Error::from)),
        )
    }

    /// Explicitly cancels a subscription to any notification created by this device.
    ///
    /// The receiver (i.e. [`ValueReceiver`] or [`SymbolVersionReceiver`]) associated with this
    /// handle will return [`Err(Error::Disconnected)`](crate::Error::Disconnected) on its next call.
    pub async fn unsubscribe_notification(
        &self,
        handle: AdsNotificationHandle,
    ) -> crate::Result<()> {
        self.device.delete_notification(self.target, handle).await
    }

    /// Returns the lazily initialised [`SymbolCache`], creating it on first use.
    ///
    /// Creation needs the target's platform pointer size (one `get_upload_info`
    /// round trip). Falls back to 8 bytes if the target doesn't report one (V1/V2
    /// upload info), matching 64-bit runtimes.
    async fn symbol_cache(&self) -> crate::Result<Arc<SymbolCache>> {
        if let Some(cache) = self.symbols.get()? {
            return Ok(cache);
        }
        let info = self.get_upload_info().await?;
        let encoding = match info.flags() {
            Some(flags) if flags.is_utf8_encoded() => AdsStringEncoding::Utf8,
            _ => AdsStringEncoding::Windows1252,
        };
        self.symbols.get_or_create(
            info.platform_ptr_size().unwrap_or(8),
            encoding,
            info.text_encoding(),
        )
    }

    /// Returns how the PLC stores names, comments and attributes. Asks the PLC only once.
    ///
    /// A device that cannot answer this still has descriptions, so they are read as Windows-1252.
    async fn text_encoding(&self) -> crate::Result<AdsStringEncoding> {
        match self.symbol_cache().await {
            Ok(cache) => Ok(cache.text_encoding()),
            Err(crate::Error::AdsReturnCode(_)) => Ok(AdsStringEncoding::Windows1252),
            Err(e) => Err(e),
        }
    }

    /// Resolves a symbol path to a cached, handle-bearing [`SymbolEntry`],
    /// fetching symbol info, the missing part of its type closure, and a handle
    /// from the PLC on a cache miss.
    async fn resolve_symbol(
        &self,
        path: &str,
    ) -> crate::Result<(Arc<SymbolCache>, Arc<RwLock<SymbolEntry>>)> {
        let cache = self.symbol_cache().await?;

        if let Some(entry) = cache.get(path)? {
            let has_handle = entry
                .read()
                .map_err(|_| crate::Error::PoisonedLock)?
                .handle()
                .is_some();
            if has_handle {
                return Ok((cache, entry));
            }

            let handle = self.get_handle_by_name(path).await?;
            if cache.set_handle(path, handle)? {
                return Ok((cache, entry));
            }
        }

        // One request for both, because a network trip costs far more than anything else here.
        let requests = multi::info_and_handle_requests(path);
        let reply = self.device.read_write_multi(self.target, requests).await?;
        let (info, handle) = multi::parse_info_and_handle(&reply, cache.text_encoding());
        let info = match info {
            Ok(Some(info)) => Ok(info),
            Ok(None) => self.get_symbol_info(path).await,
            Err(e) => Err(e),
        };

        let entry = match info {
            Ok(info) => match self.find_mark(path, &info).await {
                Ok(mark) => self.resolve_types(&cache, &info, mark).await,
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        };
        let (entry, handle) = match (entry, handle) {
            (Ok(entry), Ok(handle)) => (entry, handle),
            (Err(e), Ok(handle)) => {
                let _ = self.release_handle(handle).await;
                return Err(e);
            }
            (Err(e), Err(_)) | (Ok(_), Err(e)) => return Err(e),
        };

        let entry = cache.store(path, entry.with_handle(handle))?;
        Ok((cache, entry))
    }

    /// Returns the encoding that a symbol is marked with. An array element has the mark of its array.
    async fn find_mark(
        &self,
        path: &str,
        info: &AdsSymbolInfo,
    ) -> crate::Result<Option<AdsStringEncoding>> {
        match multi::array_of_unmarked_string(path, info) {
            Some(array) => Ok(self.get_symbol_info(array).await?.string_encoding()),
            None => Ok(info.string_encoding()),
        }
    }

    /// Resolves the metadata of a symbol, fetching the missing part of its type closure from the
    /// PLC.
    async fn resolve_types(
        &self,
        cache: &SymbolCache,
        info: &AdsSymbolInfo,
        mark: Option<AdsStringEncoding>,
    ) -> crate::Result<SymbolEntry> {
        let mut entry = None;
        for _ in 0..=multi::MAX_FETCH_LEVELS {
            let missing = cache.missing_types(info.type_name())?;
            if missing.is_empty() {
                entry = Some(cache.resolve_entry(info.type_name(), info.size(), mark)?);
                break;
            }
            let fetched: Vec<_> = self
                .get_multi_type_infos(&missing)
                .await?
                .collect::<Result<_, _>>()?;
            cache.insert_types(fetched)?;
        }
        entry.ok_or_else(|| {
            crate::Error::Serde(tcads_serde::Error::Custom(format!(
                "type closure of '{}' did not resolve within {} fetch levels",
                info.type_name(),
                multi::MAX_FETCH_LEVELS
            )))
        })
    }

    /// Resolves multiple symbols in a batched manner to prevent O(N) network
    /// round-trips on cold starts.
    ///
    /// See [`resolve_symbol`](Self::resolve_symbol) for more details.
    async fn resolve_multi_symbols<S: AsRef<str>>(
        &self,
        paths: impl AsRef<[S]>,
    ) -> crate::Result<(Arc<SymbolCache>, Vec<Arc<RwLock<SymbolEntry>>>)> {
        let paths = paths.as_ref();
        let cache = self.symbol_cache().await?;

        let (missing_info_paths, missing_handle_paths) = multi::partition_missing(&cache, paths)?;

        let mut fetched_infos = Vec::new();
        if !missing_info_paths.is_empty() {
            for info_res in self.get_multi_symbol_infos(&missing_info_paths).await? {
                fetched_infos.push(info_res?);
            }

            for _ in 0..=multi::MAX_FETCH_LEVELS {
                let missing = multi::batch_missing_types(&cache, &fetched_infos)?;
                if missing.is_empty() {
                    break;
                }
                let fetched_types: Vec<_> = self
                    .get_multi_type_infos(&missing)
                    .await?
                    .collect::<crate::Result<_>>()?;
                cache.insert_types(fetched_types)?;
            }
        }

        // The PLC does not say for an array element that it is UTF-8, only for the array.
        let arrays: IndexSet<&str> = missing_info_paths
            .iter()
            .zip(&fetched_infos)
            .filter_map(|(path, info)| multi::array_of_unmarked_string(path, info))
            .collect();
        let mut array_marks = HashMap::new();
        if !arrays.is_empty() {
            let infos = self.get_multi_symbol_infos(&arrays).await?;
            for (array, info) in arrays.iter().zip(infos) {
                array_marks.extend(info?.string_encoding().map(|mark| (*array, mark)));
            }
        }

        let mut fetched_handles = Vec::new();
        if !missing_handle_paths.is_empty() {
            for handle_res in self
                .get_multi_handles_by_name(&missing_handle_paths)
                .await?
            {
                fetched_handles.push(handle_res?);
            }
        }

        multi::apply_resolved(
            &cache,
            &missing_info_paths,
            &missing_handle_paths,
            fetched_infos,
            array_marks,
            fetched_handles,
        )?;

        let entries = multi::collect_entries(&cache, paths)?;
        Ok((cache, entries))
    }

    /// Maps the error of a request by handle to [`Error::HandleInvalidated`](crate::Error::HandleInvalidated)
    /// if the handle is stale, flushing the cache so the caller's retry re-resolves everything fresh.
    ///
    /// A download makes every handle fail with `AdsErrDeviceSymbolVersionInvalid`. After an online
    /// change that deleted the variable, its handle fails with `AdsErrDeviceInvalidOffset`, because
    /// the handle is the index offset of these requests.
    fn map_stale(&self, err: crate::Error, cache: &SymbolCache, path: &str) -> crate::Error {
        if matches!(
            err,
            crate::Error::AdsReturnCode(
                tcads_core::AdsReturnCode::AdsErrDeviceSymbolVersionInvalid
                    | tcads_core::AdsReturnCode::AdsErrDeviceInvalidOffset
            )
        ) {
            cache.retire();
            crate::Error::HandleInvalidated(Arc::from(path))
        } else {
            err
        }
    }
}

/// A receiver for decoded Symbol Version change notifications.
///
/// Wraps the raw ADS notification channel and decodes each sample into an
/// [`AdsNotification`] holding the new version byte, on demand. The subscription is cancelled automatically when this is dropped.
///
/// Obtain one by calling [`AdsRuntime::subscribe_symbol_version`].
pub struct SymbolVersionReceiver {
    rx: NotificationReceiver,
    guard: NotificationGuard,
}

impl SymbolVersionReceiver {
    /// Creates a new instance of the [`SymbolVersionReceiver`].
    pub fn new(rx: NotificationReceiver, guard: NotificationGuard) -> Self {
        Self { rx, guard }
    }

    /// Returns the notification handle for this subscription.
    pub fn handle(&self) -> AdsNotificationHandle {
        self.guard.handle()
    }

    /// Changes how many unread samples are held, at least 1. See
    /// [`NotificationReceiver::set_limit`].
    pub fn set_limit(&self, limit: usize) {
        self.rx.set_limit(limit);
    }

    fn decode(notification: AdsNotification) -> crate::Result<AdsNotification<u8>> {
        notification.try_map(|data| match data.as_slice() {
            [version] => Ok(*version),
            // The device ended the subscription.
            [] => Err(crate::Error::Disconnected),
            _ => Err(AdsError::UnexpectedDataLength {
                expected: 1,
                got: data.len(),
            }
            .into()),
        })
    }

    /// Asynchronously awaits the next symbol version change.
    ///
    /// Returns [`Err(Error::Disconnected)`](crate::Error::Disconnected) when the
    /// subscription is cancelled or the connection is lost.
    ///
    /// # Note
    ///
    /// Unlike the blocking [`recv`](super::blocking::SymbolVersionReceiver::recv), this
    /// method requires `&mut self`, because only one task can wait for a sample at a time.
    pub async fn recv(&mut self) -> crate::Result<AdsNotification<u8>> {
        let notification = self.rx.recv().await.ok_or(crate::Error::Disconnected)?;
        Self::decode(notification)
    }

    /// Returns the new symbol version if a change is immediately available, without
    /// awaiting.
    ///
    /// Returns `Ok(None)` if no sample is currently available,
    /// or [`Err(Error::Disconnected)`](crate::Error::Disconnected) if the
    /// subscription is cancelled or the connection is lost.
    pub fn try_recv(&mut self) -> crate::Result<Option<AdsNotification<u8>>> {
        match self.rx.try_recv() {
            Ok(notification) => Ok(Some(Self::decode(notification)?)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(crate::Error::Disconnected),
        }
    }

    /// Explicitly cancels the subscription, returning any error from the router.
    ///
    /// Dropping the receiver has the same effect but discards the result; prefer this
    /// when you want to know cancellation actually succeeded.
    pub async fn unsubscribe(self) -> crate::Result<()> {
        self.guard.cancel().await
    }
}

impl Stream for SymbolVersionReceiver {
    type Item = crate::Result<AdsNotification<u8>>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        match this.rx.poll_recv(cx) {
            Poll::Ready(Some(notification)) => Poll::Ready(match Self::decode(notification) {
                Err(crate::Error::Disconnected) => None,
                result => Some(result),
            }),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// A receiver for decoded value-change notifications on a single symbol.
///
/// Wraps the raw ADS notification channel and decodes each sample into an
/// [`AdsNotification<T>`] on demand. The subscription is cancelled automatically when this is
/// dropped, or explicitly via [`unsubscribe`](Self::unsubscribe).
///
/// Obtain one by calling [`AdsRuntime::subscribe_value`].
pub struct ValueReceiver<T> {
    rx: NotificationReceiver,
    guard: NotificationGuard,
    cache: Arc<SymbolCache>,
    path: Arc<str>,
    type_info: Arc<AdsTypeInfo>,
    encoding: AdsStringEncoding,
    _value: PhantomData<fn() -> T>,
}

impl<T> ValueReceiver<T>
where
    T: serde::de::DeserializeOwned,
{
    /// Creates a new instance of the [`ValueReceiver`].
    pub fn new(
        rx: NotificationReceiver,
        guard: NotificationGuard,
        cache: Arc<SymbolCache>,
        path: Arc<str>,
        type_info: Arc<AdsTypeInfo>,
    ) -> Self {
        Self {
            rx,
            guard,
            cache,
            path,
            type_info,
            encoding: AdsStringEncoding::default(),
            _value: PhantomData,
        }
    }

    /// Sets the encoding of every `STRING` that has no mark of its own.
    pub fn with_encoding(self, encoding: AdsStringEncoding) -> Self {
        Self { encoding, ..self }
    }

    /// Returns the notification handle for this subscription.
    pub fn handle(&self) -> AdsNotificationHandle {
        self.guard.handle()
    }

    /// Changes how many unread samples are held, at least 1. See
    /// [`NotificationReceiver::set_limit`].
    pub fn set_limit(&self, limit: usize) {
        self.rx.set_limit(limit);
    }

    /// Returns the symbol path this subscription was created for.
    pub fn path(&self) -> &str {
        &self.path
    }

    fn decode(&self, notification: AdsNotification) -> crate::Result<AdsNotification<T>> {
        notification.try_map(|data| {
            if data.is_empty() {
                self.cache.retire();
                return Err(crate::Error::HandleInvalidated(self.path.clone()));
            }
            tcads_serde::from_bytes_with(
                &data,
                &self.type_info,
                &*self.cache.types()?,
                self.encoding,
            )
            .map_err(Into::into)
        })
    }

    /// Asynchronously awaits the next value change.
    ///
    /// Returns [`Err(Error::Disconnected)`](crate::Error::Disconnected) when the subscription is
    /// cancelled or the connection is lost, or
    /// [`Err(Error::HandleInvalidated)`](crate::Error::HandleInvalidated) if the PLC
    /// invalidated the handle backing this subscription (see
    /// [`subscribe_value`](AdsRuntime::subscribe_value)'s doc comment).
    pub async fn recv(&mut self) -> crate::Result<AdsNotification<T>> {
        let notification = self.rx.recv().await.ok_or(crate::Error::Disconnected)?;
        self.decode(notification)
    }

    /// Returns the next value if a sample is immediately available, without awaiting.
    ///
    /// Returns `Ok(None)` if no sample is currently available,
    /// [`Err(Error::Disconnected)`](crate::Error::Disconnected) if the
    /// subscription is cancelled or the connection is lost, or
    /// [`Err(Error::HandleInvalidated)`](crate::Error::HandleInvalidated) per [`recv`](Self::recv).
    pub fn try_recv(&mut self) -> crate::Result<Option<AdsNotification<T>>> {
        match self.rx.try_recv() {
            Ok(notification) => Ok(Some(self.decode(notification)?)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(crate::Error::Disconnected),
        }
    }

    /// Explicitly cancels the subscription, returning any error from the router.
    ///
    /// Dropping the receiver has the same effect but discards the result; prefer this
    /// when you want to know cancellation actually succeeded.
    pub async fn unsubscribe(self) -> crate::Result<()> {
        self.guard.cancel().await
    }
}

impl<T> Stream for ValueReceiver<T>
where
    T: serde::de::DeserializeOwned,
{
    type Item = crate::Result<AdsNotification<T>>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        match this.rx.poll_recv(cx) {
            Poll::Ready(Some(notification)) => Poll::Ready(Some(this.decode(notification))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// The result of a batch read obtained by calling [`AdsRuntime::read_multi_values`]
/// or [`ReadMultiValues::read`].
#[derive(Clone)]
pub struct ReadMultiValues {
    cache: Arc<SymbolCache>,
    entries: VecDeque<(Vec<u8>, multi::ValueType)>,
}

impl ReadMultiValues {
    /// Resolves and reads every symbol's value in one call.
    pub async fn read<S: AsRef<str>>(
        device: &AdsRuntime,
        paths: impl IntoIterator<Item = S>,
    ) -> crate::Result<Self> {
        let paths_vec: Vec<S> = paths.into_iter().collect();

        if paths_vec.is_empty() {
            return Ok(Self {
                cache: device.symbol_cache().await?,
                entries: VecDeque::new(),
            });
        }

        let (cache, entries) = device.resolve_multi_symbols(&paths_vec).await?;

        let mut handle_requests = Vec::with_capacity(entries.len());
        let mut type_infos = Vec::with_capacity(entries.len());

        for entry_lock in entries {
            let guard = entry_lock.read()?;
            let handle = guard
                .handle()
                .expect("resolve_multi_symbols attaches handles");

            handle_requests.push((handle, guard.size() as usize));
            type_infos.push((guard.type_info().clone(), guard.encoding()));
        }

        let results = device
            .read_multi_as_bytes_by_handle(handle_requests.iter().copied())
            .await?;

        let mut read_entries = VecDeque::with_capacity(handle_requests.len());

        for ((result, type_info), path) in results.zip(type_infos).zip(&paths_vec) {
            match result {
                Ok(bytes) => read_entries.push_back((bytes, type_info)),
                Err(err) => {
                    return Err(device.map_stale(err, &cache, path.as_ref()));
                }
            }
        }

        Ok(Self {
            cache,
            entries: read_entries,
        })
    }

    /// The number of not-yet-popped entries remaining.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if there are no more entries remaining.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Decodes and removes the earliest not-yet-popped entry (declaration
    /// order). `None` once every entry has been popped; `Some(Err(_))` if
    /// decoding this specific entry as `T` fails (e.g. `T` doesn't match the
    /// PLC type), which doesn't affect any other entry.
    pub fn pop_front<T>(&mut self) -> Option<crate::Result<T>>
    where
        T: serde::de::DeserializeOwned,
    {
        let (bytes, type_info) = self.entries.pop_front()?;
        Some(self.decode(&bytes, &type_info))
    }

    /// Same as [`pop_front`](Self::pop_front), but from the latest end instead.
    pub fn pop_back<T>(&mut self) -> Option<crate::Result<T>>
    where
        T: serde::de::DeserializeOwned,
    {
        let (bytes, type_info) = self.entries.pop_back()?;
        Some(self.decode(&bytes, &type_info))
    }

    /// Decodes the entry at `index` (declaration order) without consuming it.
    pub fn get<T: serde::de::DeserializeOwned>(&self, index: usize) -> Option<crate::Result<T>> {
        let (bytes, type_info) = self.entries.get(index)?;
        Some(self.decode(bytes, type_info))
    }

    /// Adapts this into a plain [`Iterator`] for the common case where every
    /// entry is the same type `T`. Backed by repeated [`pop_front`](Self::pop_front).
    pub fn into_iter_as<T: serde::de::DeserializeOwned>(
        self,
    ) -> impl Iterator<Item = crate::Result<T>> {
        ReadMultiValuesIter::new(self)
    }

    fn decode<T: serde::de::DeserializeOwned>(
        &self,
        bytes: &[u8],
        (type_info, encoding): &multi::ValueType,
    ) -> crate::Result<T> {
        multi::decode(&self.cache, bytes, type_info, *encoding)
    }
}

/// Iterator adapter over a [`ReadMultiValues`] where every entry decodes to the same `T`.
/// Obtained via [`ReadMultiValues::into_iter_as`].
pub struct ReadMultiValuesIter<T> {
    inner: ReadMultiValues,
    _marker: PhantomData<T>,
}

impl<T> ReadMultiValuesIter<T> {
    /// Creates a new instance of [`ReadMultiValuesIter`].
    pub fn new(r: ReadMultiValues) -> Self {
        Self {
            inner: r,
            _marker: PhantomData,
        }
    }
}

impl<T: serde::de::DeserializeOwned> Iterator for ReadMultiValuesIter<T> {
    type Item = crate::Result<T>;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.pop_front()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.inner.len();
        (len, Some(len))
    }
}

/// A builder for executing a heterogeneous batch write operation.
pub struct WriteMultiValues<'a> {
    device: &'a AdsRuntime,
    paths: Vec<String>,
    serializers: Vec<multi::SerializerFn<'a>>,
}

impl<'a> WriteMultiValues<'a> {
    /// Creates a new instance of [`WriteMultiValues`].
    pub fn new(device: &'a AdsRuntime) -> Self {
        Self {
            device,
            paths: Vec::new(),
            serializers: Vec::new(),
        }
    }

    /// Adds a symbol path and its value to the batch.
    pub fn push<T: serde::Serialize + Sync + ?Sized>(
        mut self,
        path: impl Into<String>,
        value: &'a T,
    ) -> Self {
        self.paths.push(path.into());
        self.serializers.push(multi::make_serializer(value));
        self
    }

    /// Adds many symbol paths and values of the same type in one call.
    /// Equivalent to calling [`push`](Self::push) in a loop.
    pub fn push_all<S, T>(self, items: impl IntoIterator<Item = (S, &'a T)>) -> Self
    where
        S: Into<String>,
        T: serde::Serialize + Sync + ?Sized + 'a,
    {
        items
            .into_iter()
            .fold(self, |acc, (path, value)| acc.push(path, value))
    }

    /// Executes the batch write operation.
    ///
    /// Returns `Ok(())` only if all variables were successfully read (for RMW),
    /// serialized, and written.
    pub async fn execute(self) -> crate::Result<()> {
        if self.paths.is_empty() {
            return Ok(());
        }

        let (cache, entries) = self.device.resolve_multi_symbols(&self.paths).await?;
        let (resolved, mut failures) = multi::gather_resolved(&entries);
        let (mut buf, slots) = multi::plan_write_buffer(&resolved, &failures);

        let (rmw_requests, rmw_indices) = multi::collect_rmw_requests(&resolved, &failures);
        if !rmw_requests.is_empty() {
            let rmw_results = self
                .device
                .read_multi_as_bytes_by_handle(rmw_requests.iter().copied())
                .await?;
            for (result, index) in rmw_results.zip(rmw_indices) {
                match result {
                    Ok(bytes) => multi::apply_rmw_bytes(&mut buf, &slots, index, &bytes),
                    Err(e) => {
                        failures[index] =
                            Some(Err(self.device.map_stale(e, &cache, &self.paths[index])));
                    }
                }
            }
        }

        multi::serialize_all(
            self.serializers,
            &resolved,
            &slots,
            &cache,
            &mut buf,
            &mut failures,
        );

        let write_items = multi::collect_write_items(&resolved, &failures, &slots, &buf);
        if !write_items.is_empty() {
            let write_results = self
                .device
                .write_multi_as_bytes_by_handle(write_items.iter().map(|(h, b, _)| (*h, *b)))
                .await?;
            for (result, (_, _, idx)) in write_results.zip(&write_items) {
                if let Err(e) = result {
                    failures[*idx] = Some(Err(self.device.map_stale(e, &cache, &self.paths[*idx])));
                }
            }
        }

        multi::first_failure(failures)
    }
}

impl AdsDeviceExt for AdsRuntime {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
