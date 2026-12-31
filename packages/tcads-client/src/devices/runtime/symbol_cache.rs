//! Path-keyed symbol resolution cache.
//!
//! A [`SymbolCache`] holds everything needed to read or write a symbol by its
//! instance path: its resolved [`AdsTypeInfo`], its size, whether writes require
//! a read-modify-write cycle, and (once acquired) its [`SymbolHandle`]. Type
//! metadata is resolved once per type and shared, so that a thousand
//! symbols of the same function block type reference one type description.
//!
//! Each [`SymbolEntry`] also caches RPC method handles resolved on that
//! instance, keyed by bare method name, for reuse across repeated calls.
//!
//! All entries go stale together when the PLC invalidates its handles. Whoever notices calls
//! [`SymbolCache::retire`], and the runtime starts a new, empty cache on its next use. The old one
//! is never emptied, so a call or a subscription that is still using it is not disturbed.
//!
//! An online change can change a type without invalidating any handle, so it goes unnoticed here.
//! The user has to flush the cache.
//!
//! Handles are never released. TwinCAT 3 gives every client the same handle for a symbol, and it
//! goes on working however often it is released.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard};
use tcads_core::{AdsStringEncoding, AdsTypeInfo, SymbolHandle};
use tcads_serde::{AdsTypeCache, TypeProvider, resolvers};

/// A fully resolved symbol: type metadata, an optionally acquired handle, and any RPC method
/// handles resolved for this instance so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolEntry {
    type_info: Arc<AdsTypeInfo>,
    size: u32,
    requires_rmw: bool,
    encoding: AdsStringEncoding,
    handle: Option<SymbolHandle>,
    method_handles: HashMap<String, SymbolHandle>,
}

impl SymbolEntry {
    /// Creates an entry without a handle (metadata only).
    pub fn new(type_info: Arc<AdsTypeInfo>, size: u32, requires_rmw: bool) -> Self {
        Self {
            type_info,
            size,
            requires_rmw,
            encoding: AdsStringEncoding::default(),
            handle: None,
            method_handles: HashMap::new(),
        }
    }

    /// Attaches an acquired handle. To update a handle on an entry already in
    /// the cache, use [`SymbolCache::set_handle`] instead, which locks just
    /// that one entry rather than replacing it.
    pub fn with_handle(self, handle: SymbolHandle) -> Self {
        Self {
            handle: Some(handle),
            ..self
        }
    }

    /// Sets the encoding of every `STRING` in this symbol that has no mark of its own.
    pub fn with_encoding(self, encoding: AdsStringEncoding) -> Self {
        Self { encoding, ..self }
    }

    /// Cache a resolved RPC method handle on this instance.
    pub fn set_method_handle(&mut self, method_name: impl Into<String>, handle: SymbolHandle) {
        self.method_handles.insert(method_name.into(), handle);
    }

    /// Returns the cached handle for the named RPC method on this instance, if any.
    pub fn method_handle(&self, method_name: &str) -> Option<SymbolHandle> {
        self.method_handles.get(method_name).copied()
    }

    /// Returns the symbol's resolved type description.
    pub fn type_info(&self) -> &Arc<AdsTypeInfo> {
        &self.type_info
    }

    /// Returns the symbol's size in bytes on the PLC.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Returns `true` if writing this symbol requires a read-modify-write cycle.
    ///
    /// See [`resolvers::requires_read_modify_write`] for the rules.
    pub fn requires_rmw(&self) -> bool {
        self.requires_rmw
    }

    /// Returns the encoding of every `STRING` in this symbol that has no mark of its own.
    pub fn encoding(&self) -> AdsStringEncoding {
        self.encoding
    }

    /// Returns the acquired symbol handle, if any.
    pub fn handle(&self) -> Option<SymbolHandle> {
        self.handle
    }
}

/// The part of a [`SymbolEntry`] that is the same for every symbol of one type.
#[derive(Debug, Clone)]
struct ResolvedType {
    info: Arc<AdsTypeInfo>,
    requires_rmw: bool,
}

/// Cache mapping symbol instance paths to [`SymbolEntry`]s, backed by a shared
/// [`AdsTypeCache`] for type metadata.
#[derive(Debug)]
pub struct SymbolCache {
    /// Keyed by [`path_key`].
    entries: RwLock<HashMap<String, Arc<RwLock<SymbolEntry>>>>,
    types: RwLock<AdsTypeCache>,
    /// Types that at least one symbol was resolved with, by name.
    resolved: RwLock<HashMap<String, ResolvedType>>,
    retired: AtomicBool,
    ptr_size: u8,
    /// The encoding of every `STRING` without a mark, which is a setting of the PLC project.
    encoding: AdsStringEncoding,
    /// The encoding of names, comments and attributes.
    text_encoding: AdsStringEncoding,
}

/// TwinCAT ignores case in symbol paths, so every spelling of a path shares one entry.
fn path_key(path: &str) -> String {
    path.to_ascii_lowercase()
}

impl SymbolCache {
    /// Creates an empty cache for the given platform pointer size.
    pub fn new(ptr_size: u8) -> Self {
        Self {
            entries: RwLock::new(HashMap::new()),
            types: RwLock::new(AdsTypeCache::new(ptr_size)),
            resolved: RwLock::new(HashMap::new()),
            retired: AtomicBool::new(false),
            ptr_size,
            encoding: AdsStringEncoding::default(),
            text_encoding: AdsStringEncoding::default(),
        }
    }

    /// Sets the encoding of the PLC project.
    pub fn with_encoding(self, encoding: AdsStringEncoding) -> Self {
        Self { encoding, ..self }
    }

    /// Returns the encoding of the PLC project.
    pub fn encoding(&self) -> AdsStringEncoding {
        self.encoding
    }

    /// Sets the encoding of names, comments and attributes.
    pub fn with_text_encoding(self, text_encoding: AdsStringEncoding) -> Self {
        Self {
            text_encoding,
            ..self
        }
    }

    /// Returns the encoding of names, comments and attributes.
    pub fn text_encoding(&self) -> AdsStringEncoding {
        self.text_encoding
    }

    /// Returns the cached entry for a symbol `path`, if present.
    ///
    /// The returned `Arc` can be locked (`.read()`/`.write()`) by the caller
    /// directly, or held onto to skip the map lookup on repeat access.
    pub fn get(&self, path: &str) -> crate::Result<Option<Arc<RwLock<SymbolEntry>>>> {
        Ok(self.entries.read()?.get(&path_key(path)).cloned())
    }

    /// Inserts (or replaces) the entry for `path`, returning the previous one.
    pub fn insert(
        &self,
        path: Arc<str>,
        entry: SymbolEntry,
    ) -> crate::Result<Option<Arc<RwLock<SymbolEntry>>>> {
        Ok(self
            .entries
            .write()?
            .insert(path_key(&path), Arc::new(RwLock::new(entry))))
    }

    /// Stores a resolved entry, unless there is one for `path` already, and returns the stored one.
    ///
    /// Several callers can resolve the same symbol at the same time. The first one wins, so an
    /// entry never loses a handle it already has. If it has none, it takes over the one of `entry`.
    pub fn store(&self, path: &str, entry: SymbolEntry) -> crate::Result<Arc<RwLock<SymbolEntry>>> {
        let key = path_key(path);
        let existing = {
            let mut entries = self.entries.write()?;
            match entries.get(&key) {
                Some(existing) => existing.clone(),
                None => {
                    let entry = Arc::new(RwLock::new(entry));
                    entries.insert(key, entry.clone());
                    return Ok(entry);
                }
            }
        };

        {
            let mut existing = existing.write()?;
            existing.handle = existing.handle.or(entry.handle);
        }
        Ok(existing)
    }

    /// Records an acquired handle on an existing entry.
    ///
    /// Only the target entry is locked for writing; concurrent access to every
    /// other cached symbol is unaffected. Returns `Ok(false)` if `path` has no
    /// entry (e.g. it was flushed concurrently), in which case the caller
    /// should re-resolve rather than retry blindly. Returns
    /// [`Error::PoisonedLock`](crate::Error::PoisonedLock), not `Ok(false)`,
    /// if a lock is poisoned: that's a different problem than "not cached
    /// yet" and re-resolving won't fix it.
    pub fn set_handle(&self, path: &str, handle: SymbolHandle) -> crate::Result<bool> {
        let Some(entry) = self.entries.read()?.get(&path_key(path)).cloned() else {
            return Ok(false);
        };
        entry.write()?.handle = Some(handle);
        Ok(true)
    }

    /// Removes a single entry, e.g. after a zero-length "handle invalid" advice
    /// notification for that symbol.
    pub fn remove(&self, path: &str) -> crate::Result<Option<Arc<RwLock<SymbolEntry>>>> {
        Ok(self.entries.write()?.remove(&path_key(path)))
    }

    /// Marks this cache as out of date, so that the runtime replaces it on its next use.
    ///
    /// Call on `AdsErrDeviceSymbolVersionInvalid`, a symbol-version notification, or a reconnect.
    /// Whoever still holds this cache can go on using it. Retiring it again does nothing, so two
    /// calls that fail at the same time do not flush the cache twice.
    pub fn retire(&self) {
        self.retired.store(true, Ordering::Relaxed);
    }

    /// Whether [`retire`](Self::retire) was called.
    pub fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Relaxed)
    }

    /// Whether the type table already contains `type_name`.
    pub fn contains_type(&self, type_name: &str) -> crate::Result<bool> {
        Ok(self.types()?.contains_type(type_name))
    }

    /// Inserts type descriptions into the shared type table.
    pub fn insert_types(&self, types: impl IntoIterator<Item = AdsTypeInfo>) -> crate::Result<()> {
        self.types.write()?.insert_all(types);
        Ok(())
    }

    /// Type names reachable from `type_name` that aren't cached yet, for
    /// batched fetching (see [`tcads_serde::resolvers::missing_types`]).
    ///
    /// Returns an empty `Vec` (not an error) if `type_name` itself is missing
    /// too; the caller fetches it like any other entry in the returned list.
    pub fn missing_types(&self, type_name: &str) -> crate::Result<Vec<String>> {
        let types = self.types()?;
        Ok(match types.get_type_info(type_name) {
            Some(info) => resolvers::missing_types(info, &*types),
            None => vec![type_name.to_string()],
        })
    }

    /// Resolves the metadata half of an entry from the type table: the type description,
    /// and whether it
    /// [requires a read-modify-write cycle](resolvers::requires_read_modify_write).
    ///
    /// Both are worked out once per type. Every entry of the same type shares the result. `mark` is
    /// the encoding that the symbol itself is marked with, see
    /// [`marked_encoding`](resolvers::marked_encoding).
    ///
    /// Returns [`tcads_serde::Error::TypeNotFound`] (wrapped in
    /// [`Error::Serde`](crate::Error::Serde)) if `type_name` or any nested type
    /// is missing; the caller should fetch it from the PLC via
    /// [`missing_types`](Self::missing_types) and [`insert_types`](Self::insert_types),
    /// and call this again.
    pub fn resolve_entry(
        &self,
        type_name: &str,
        size: u32,
        mark: Option<AdsStringEncoding>,
    ) -> crate::Result<SymbolEntry> {
        let known = self.resolved.read()?.get(type_name).cloned();
        let resolved = match known {
            Some(resolved) => resolved,
            None => {
                let types = self.types()?;
                let info = types
                    .get_shared_type_info(type_name)
                    .ok_or_else(|| tcads_serde::Error::TypeNotFound(type_name.to_string()))?;
                let resolved = ResolvedType {
                    requires_rmw: resolvers::requires_read_modify_write(&info, &*types)?,
                    info,
                };
                // If another thread was faster, use its copy.
                self.resolved
                    .write()?
                    .entry(type_name.to_string())
                    .or_insert(resolved)
                    .clone()
            }
        };

        let encoding = match mark {
            Some(_) => resolvers::marked_encoding(mark, &resolved.info, &*self.types()?),
            None => None,
        };
        Ok(SymbolEntry::new(resolved.info, size, resolved.requires_rmw)
            .with_encoding(encoding.unwrap_or(self.encoding)))
    }

    /// Read guard over the shared type table.
    ///
    /// [`AdsTypeCache`] already implements [`TypeProvider`], and
    /// the guard derefs to it, so pass `&*cache.types()?` anywhere an
    /// `impl TypeProvider` is expected (e.g. [`tcads_serde::to_bytes`],
    /// [`tcads_serde::from_bytes`]). `SymbolCache` itself can't implement
    /// `TypeProvider`: that trait returns a bare `&AdsTypeInfo` tied only to
    /// `&self`, which can't be produced from behind a lock without holding a
    /// guard alive past the call, this guard *is* that lifetime, held
    /// explicitly by the caller instead.
    pub fn types(&self) -> crate::Result<RwLockReadGuard<'_, AdsTypeCache>> {
        Ok(self.types.read()?)
    }
}

/// The [`SymbolCache`] of a runtime, shared by all of its clones.
///
/// Empty until the first use, because creating a cache needs the pointer size of the target.
#[derive(Debug, Clone, Default)]
pub(super) struct SharedSymbolCache(Arc<RwLock<Option<Arc<SymbolCache>>>>);

impl SharedSymbolCache {
    /// Returns the current cache, or `None` if there has not been one yet.
    ///
    /// A [retired](SymbolCache::retire) one is replaced by a new one first.
    pub fn get(&self) -> crate::Result<Option<Arc<SymbolCache>>> {
        let (ptr_size, encoding, text_encoding) = match &*self.0.read()? {
            None => return Ok(None),
            Some(cache) if !cache.is_retired() => return Ok(Some(cache.clone())),
            Some(retired) => (retired.ptr_size, retired.encoding, retired.text_encoding),
        };
        self.get_or_create(ptr_size, encoding, text_encoding)
            .map(Some)
    }

    /// Returns the current cache, and creates one if there is none or it is retired.
    pub fn get_or_create(
        &self,
        ptr_size: u8,
        encoding: AdsStringEncoding,
        text_encoding: AdsStringEncoding,
    ) -> crate::Result<Arc<SymbolCache>> {
        let mut current = self.0.write()?;
        match &*current {
            Some(cache) if !cache.is_retired() => Ok(cache.clone()),
            _ => {
                let cache = SymbolCache::new(ptr_size)
                    .with_encoding(encoding)
                    .with_text_encoding(text_encoding);
                Ok(current.insert(Arc::new(cache)).clone())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_types::{dint, structure};
    use super::*;
    use crate::Error;

    const HANDLE: SymbolHandle = SymbolHandle::new(1);
    const OTHER_HANDLE: SymbolHandle = SymbolHandle::new(2);

    fn cache() -> SymbolCache {
        let cache = SymbolCache::new(8);
        cache.insert_types([dint()]).unwrap();
        cache
    }

    fn entry(cache: &SymbolCache) -> SymbolEntry {
        cache.resolve_entry("DINT", 4, None).unwrap()
    }

    fn handle(cache: &SymbolCache, path: &str) -> Option<SymbolHandle> {
        cache.get(path).unwrap().unwrap().read().unwrap().handle()
    }

    #[test]
    fn paths_ignore_case() {
        let cache = cache();
        cache.store("MAIN.nCount", entry(&cache)).unwrap();

        assert!(cache.set_handle("main.NCOUNT", HANDLE).unwrap());
        assert_eq!(handle(&cache, "Main.ncount"), Some(HANDLE));
        assert!(cache.remove("MAIN.NCOUNT").unwrap().is_some());
        assert!(cache.get("MAIN.nCount").unwrap().is_none());
    }

    #[test]
    fn insert_replaces_an_entry() {
        let cache = cache();
        let with = |handle| entry(&cache).with_handle(handle);
        assert!(cache.insert("a".into(), with(HANDLE)).unwrap().is_none());

        let previous = cache.insert("A".into(), with(OTHER_HANDLE)).unwrap();
        assert_eq!(previous.unwrap().read().unwrap().handle(), Some(HANDLE));
        assert_eq!(handle(&cache, "a"), Some(OTHER_HANDLE));
    }

    #[test]
    fn store_never_replaces_a_handle() {
        let cache = cache();
        let first = cache.store("a", entry(&cache)).unwrap();

        // The first entry takes over a handle if it has none, and then keeps it.
        for new in [HANDLE, OTHER_HANDLE] {
            let stored = cache.store("a", entry(&cache).with_handle(new)).unwrap();
            assert!(Arc::ptr_eq(&first, &stored));
            assert_eq!(handle(&cache, "a"), Some(HANDLE));
        }
    }

    #[test]
    fn set_handle_needs_an_entry() {
        assert!(!cache().set_handle("unknown", HANDLE).unwrap());
    }

    #[test]
    fn method_handles_belong_to_one_symbol() {
        let mut first = entry(&cache());
        first.set_method_handle("Reset", HANDLE);
        assert_eq!(first.method_handle("Reset"), Some(HANDLE));
        assert_eq!(first.method_handle("Start"), None);
        assert_eq!(entry(&cache()).method_handle("Reset"), None);
    }

    #[test]
    fn missing_types_are_found_level_by_level() {
        let cache = SymbolCache::new(8);
        assert_eq!(cache.missing_types("ST_Outer").unwrap(), ["ST_Outer"]);

        let outer = structure("ST_Outer", 4, &[("inner", "ST_Inner", 0)]);
        cache.insert_types([outer]).unwrap();
        assert_eq!(cache.missing_types("ST_Outer").unwrap(), ["ST_Inner"]);

        let inner = structure("ST_Inner", 4, &[("value", "DINT", 0)]);
        cache.insert_types([inner, dint()]).unwrap();
        assert!(cache.missing_types("ST_Outer").unwrap().is_empty());
        assert!(cache.contains_type("ST_Inner").unwrap());
    }

    #[test]
    fn symbols_of_one_type_share_its_description() {
        let cache = cache();
        let (a, b) = (entry(&cache), entry(&cache));
        assert!(Arc::ptr_eq(a.type_info(), b.type_info()));
        assert_eq!((a.size(), a.handle()), (4, None));
    }

    #[test]
    fn resolving_an_unknown_type_is_an_error() {
        let cache = SymbolCache::new(8);
        assert!(matches!(
            cache.resolve_entry("DINT", 4, None),
            Err(Error::Serde(tcads_serde::Error::TypeNotFound(name))) if name == "DINT"
        ));
    }

    /// A function block stores a pointer in front of its fields, and a write must keep it.
    #[test]
    fn only_types_with_a_function_block_are_read_before_a_write() {
        let cache = cache();
        cache
            .insert_types([
                structure("ST_Plain", 4, &[("value", "DINT", 0)]),
                structure("FB_Block", 12, &[("value", "DINT", 8)]),
                structure("ST_WithBlock", 12, &[("block", "FB_Block", 0)]),
            ])
            .unwrap();

        for (name, expected) in [
            ("DINT", false),
            ("ST_Plain", false),
            ("FB_Block", true),
            ("ST_WithBlock", true),
        ] {
            let entry = cache.resolve_entry(name, 12, None).unwrap();
            assert_eq!(entry.requires_rmw(), expected, "{name}");
        }
    }

    #[test]
    fn a_mark_only_counts_for_strings() {
        let cache = SymbolCache::new(8);
        cache.insert_types([dint()]).unwrap();
        let utf8 = Some(AdsStringEncoding::Utf8);
        let encoding =
            |cache: &SymbolCache, mark| cache.resolve_entry("DINT", 4, mark).unwrap().encoding();
        assert_eq!(encoding(&cache, utf8), AdsStringEncoding::Windows1252);

        // Without a mark, the setting of the PLC project counts.
        let cache = cache.with_encoding(AdsStringEncoding::Utf8);
        assert_eq!(encoding(&cache, None), AdsStringEncoding::Utf8);
    }

    #[test]
    fn a_retired_cache_is_replaced_for_all_clones() {
        let shared = SharedSymbolCache::default();
        assert!(shared.get().unwrap().is_none());

        let first = shared
            .get_or_create(8, AdsStringEncoding::Utf8, AdsStringEncoding::Utf8)
            .unwrap();
        first.insert_types([dint()]).unwrap();
        first.store("a", entry(&first)).unwrap();
        let clone = shared.clone();
        assert!(Arc::ptr_eq(&first, &clone.get().unwrap().unwrap()));

        first.retire();
        first.retire();
        let second = clone.get().unwrap().unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        assert!(!second.is_retired());
        assert_eq!(second.types().unwrap().get_platform_ptr_size(), 8);
        assert_eq!(second.encoding(), AdsStringEncoding::Utf8);
        assert_eq!(second.text_encoding(), AdsStringEncoding::Utf8);
        assert!(second.get("a").unwrap().is_none());
        assert!(Arc::ptr_eq(&second, &shared.get().unwrap().unwrap()));

        // Whoever still has the old one can go on using it.
        assert!(first.get("a").unwrap().is_some());
    }
}
