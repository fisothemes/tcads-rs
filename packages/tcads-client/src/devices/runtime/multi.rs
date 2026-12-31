use super::symbol_cache::{SymbolCache, SymbolEntry};
use indexmap::IndexSet;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tcads_core::{
    AdsError, AdsReturnCode, AdsStringEncoding, AdsSymbolInfo, AdsTypeId, AdsTypeInfo, IndexGroup,
    IndexOffset, SumReadWriteRequest, SumReadWriteResponseOwned, SymbolHandle,
};

/// The maximum number of levels the type-closure batch fetch loop will run
/// before giving up (a corrupted or pathologically deep type table). Shared
/// so both runtimes use the same bound.
pub const MAX_FETCH_LEVELS: usize = 128;

/// How many bytes to ask for each symbol entry. Most need less than 300.
pub const SYMBOL_INFO_LEN: u32 = 1024;

/// How many bytes to ask for each type entry. Only large function blocks need more.
pub const TYPE_INFO_LEN: u32 = 4096;

/// How many bytes to ask for an entry that did not fit.
pub const MAX_ENTRY_LEN: u32 = 1024 * 1024;

/// How many bytes to ask for in one request. The PLC reserves memory for all of it, and refuses a
/// request for about 32 MiB.
const MAX_BATCH_LEN: u32 = 8 * 1024 * 1024;

/// How many entries of `length` bytes to ask for in one request.
pub const fn entries_per_batch(length: u32) -> usize {
    (MAX_BATCH_LEN / length) as usize
}

/// Whether an entry did not fit in the length that was asked for.
///
/// The PLC answers with an error for a type, but with the first part of the entry for a symbol. An
/// entry starts with its own length.
pub fn is_cut_short(answer: &Result<&[u8], AdsReturnCode>) -> bool {
    match answer {
        Ok(entry) => entry
            .first_chunk()
            .is_some_and(|len| u32::from_le_bytes(*len) as usize > entry.len()),
        Err(code) => *code == AdsReturnCode::AdsErrDeviceInvalidSize,
    }
}

/// A type-erased closure that serializes its captured value directly into a
/// caller-provided buffer, given the PLC type metadata and cache needed to do
/// so. Writing in place (rather than returning a fresh `Vec<u8>`) is what
/// lets a write batch allocate one shared buffer for the whole thing instead
/// of one per pushed value. Plain and synchronous either way: nothing about
/// serializing a value needs `.await`.
///
/// It is [`Send`], so that a batch write can run in a spawned task or a web handler.
pub type SerializerFn<'a> =
    Box<dyn FnOnce(&Resolved, &SymbolCache, &mut [u8]) -> crate::Result<()> + Send + 'a>;

/// Captures `value` for later serialization; used by both runtimes'
/// `WriteMultiValues::push`.
pub fn make_serializer<'a, T: serde::Serialize + Sync + ?Sized>(value: &'a T) -> SerializerFn<'a> {
    Box::new(move |symbol, cache, buf| {
        tcads_serde::to_bytes_with(
            value,
            buf,
            &symbol.type_info,
            &*cache.types()?,
            symbol.encoding,
        )?;
        Ok(())
    })
}

/// What is needed to decode a value: its type, and the encoding of every `STRING` in it that has no
/// mark of its own.
pub type ValueType = (Arc<AdsTypeInfo>, AdsStringEncoding);

/// Per-entry metadata gathered from a [`SymbolEntry`] in a single lock
/// acquisition.
pub struct Resolved {
    pub handle: SymbolHandle,
    pub size: usize,
    pub type_info: Arc<AdsTypeInfo>,
    pub requires_rmw: bool,
    pub encoding: AdsStringEncoding,
}

/// The two halves of a sum request that fetches a symbol's info and a handle for it. See
/// [`parse_info_and_handle`] for the reply.
pub fn info_and_handle_requests(path: &str) -> [SumReadWriteRequest<'_>; 2] {
    [
        SumReadWriteRequest::new(
            IndexGroup::SYMBOL_INFO_BY_NAME_EX,
            IndexOffset::ZERO,
            SYMBOL_INFO_LEN,
            path.as_bytes(),
        ),
        SumReadWriteRequest::new(
            IndexGroup::SYMBOL_HANDLE_BY_NAME,
            IndexOffset::ZERO,
            SymbolHandle::LENGTH as u32,
            path.as_bytes(),
        ),
    ]
}

/// Parses the reply to [`info_and_handle_requests`].
///
/// The results are separate, because one can fail without the other. If only the handle arrived,
/// the caller has to release it.
///
/// `encoding` is the one of names and comments, see
/// [`AdsSymbolUploadInfo::text_encoding`](tcads_core::AdsSymbolUploadInfo::text_encoding).
///
/// The info is `None` if it did not fit in [`SYMBOL_INFO_LEN`]. The caller has to ask for it again,
/// with more room.
pub fn parse_info_and_handle(
    reply: &SumReadWriteResponseOwned,
    encoding: AdsStringEncoding,
) -> (
    crate::Result<Option<AdsSymbolInfo>>,
    crate::Result<SymbolHandle>,
) {
    let mut items = reply.iter();
    let missing = || {
        crate::Error::from(AdsError::UnexpectedDataLength {
            expected: 2,
            got: 0,
        })
    };

    let info = match items.next() {
        Some(item) if is_cut_short(&item) => Ok(None),
        Some(Ok(data)) => AdsSymbolInfo::try_from_slice(data, encoding)
            .map(|(info, _)| Some(info))
            .map_err(crate::Error::from),
        Some(Err(code)) => Err(code.into()),
        None => Err(missing()),
    };
    let handle = items.next().ok_or_else(missing).and_then(|item| {
        let data = item?;
        let bytes = data
            .try_into()
            .map_err(|_| AdsError::UnexpectedDataLength {
                expected: SymbolHandle::LENGTH,
                got: data.len(),
            })?;
        Ok(SymbolHandle::from_bytes(bytes))
    });
    (info, handle)
}

/// Splits `paths` into the set that needs fresh symbol info and a handle
/// (never seen before) and the set that only needs a handle (metadata
/// already cached, e.g. via `preload`, but no handle acquired yet).
pub fn partition_missing<'p, S: AsRef<str>>(
    cache: &SymbolCache,
    paths: &'p [S],
) -> crate::Result<(IndexSet<&'p str>, IndexSet<&'p str>)> {
    let mut missing_info_paths = IndexSet::new();
    let mut missing_handle_paths = IndexSet::new();

    for path in paths {
        if let Some(entry) = cache.get(path.as_ref())? {
            let has_handle = entry.read()?.handle().is_some();
            if !has_handle {
                missing_handle_paths.insert(path.as_ref());
            }
        } else {
            missing_info_paths.insert(path.as_ref());
            missing_handle_paths.insert(path.as_ref());
        }
    }

    Ok((missing_info_paths, missing_handle_paths))
}

/// One level of the type-closure batch fetch: given the symbol infos fetched
/// so far, which additional type names does the cache still not have. Empty
/// once the closure is fully resolved; the caller loops this against a batch
/// type fetch (its own network call, so it stays in each runtime file) until
/// it returns empty or [`MAX_FETCH_LEVELS`] is hit.
pub fn batch_missing_types(
    cache: &SymbolCache,
    infos: &[AdsSymbolInfo],
) -> crate::Result<IndexSet<String>> {
    let mut missing = IndexSet::new();
    for info in infos {
        for t in cache.missing_types(info.type_name())? {
            missing.insert(t);
        }
    }
    Ok(missing)
}

/// Populates the cache from batch-fetched symbol infos and handles, keyed
/// (not positional) so a repeated path in the original input can't misalign
/// fetched data against the wrong name: draining the fetched vectors
/// sequentially while checking membership (which doesn't consume) against
/// a possibly-duplicated path list either panics on an exhausted iterator or,
/// worse, silently inserts one symbol's data under a different symbol's name.
pub fn apply_resolved(
    cache: &SymbolCache,
    missing_info_paths: &IndexSet<&str>,
    missing_handle_paths: &IndexSet<&str>,
    fetched_infos: Vec<AdsSymbolInfo>,
    array_marks: HashMap<&str, AdsStringEncoding>,
    fetched_handles: Vec<SymbolHandle>,
) -> crate::Result<()> {
    let mut info_map = HashMap::new();
    for (path, info) in missing_info_paths.iter().zip(fetched_infos) {
        info_map.insert(*path, info);
    }

    let mut handle_map = HashMap::new();
    for (path, handle) in missing_handle_paths.iter().zip(fetched_handles) {
        handle_map.insert(*path, handle);
    }

    for path in missing_info_paths {
        let info = info_map.remove(path).expect("matched zip above");
        let handle = handle_map.get(path).expect("matched zip above");
        let mark = info.string_encoding().or_else(|| {
            array_marks
                .get(array_of_unmarked_string(path, &info)?)
                .copied()
        });
        let entry = cache.resolve_entry(info.type_name(), info.size(), mark)?;
        cache.store(path, entry.with_handle(*handle))?;
    }

    for path in missing_handle_paths {
        if missing_info_paths.contains(path) {
            continue;
        }
        let handle = handle_map.get(path).expect("matched zip above");
        cache.set_handle(path, *handle)?;
    }

    Ok(())
}

/// Returns the path of the array that `path` is an element of, if the PLC could have left out that
/// the element is UTF-8.
///
/// The PLC gives the mark of `ARRAY OF STRING` only for the array itself, not for its elements.
pub fn array_of_unmarked_string<'a>(path: &'a str, info: &AdsSymbolInfo) -> Option<&'a str> {
    if info.data_type_id() != AdsTypeId::String || info.string_encoding().is_some() {
        return None;
    }
    let mut array = path.trim_end();
    while let Some(index) = array.strip_suffix(']') {
        array = index.rsplit_once('[')?.0.trim_end();
    }
    (array.len() < path.trim_end().len()).then_some(array)
}

/// Stores a symbol from the list of all symbols, unless it is in the cache already. Its type has to be
/// there.
///
/// References are left out. The list has the type and size of the reference itself, but reads and
/// writes use the variable it points to. The first access looks that up.
pub fn store_preloaded(cache: &SymbolCache, info: &AdsSymbolInfo) -> crate::Result<()> {
    if info.flags().is_reference_to() || cache.get(info.name())?.is_some() {
        return Ok(());
    }
    let entry = cache.resolve_entry(info.type_name(), info.size(), info.string_encoding())?;
    cache.store(info.name(), entry)?;
    Ok(())
}

/// Looks every path back up from the now-fully-populated cache, in original
/// order, duplicates included: a lookup is idempotent, so repeats are safe
/// here even though they weren't safe in [`apply_resolved`]'s old
/// implementation.
pub fn collect_entries<S: AsRef<str>>(
    cache: &SymbolCache,
    paths: &[S],
) -> crate::Result<Vec<Arc<RwLock<SymbolEntry>>>> {
    let mut entries = Vec::with_capacity(paths.len());
    for path in paths {
        let entry = cache
            .get(path.as_ref())?
            .expect("guaranteed by apply_resolved above");
        entries.push(entry);
    }
    Ok(entries)
}

/// Gathers everything needed from each entry in a single lock acquisition
/// per entry (rather than re-locking later for handle and type info
/// separately), marking a poisoned entry's slot as failed rather than
/// aborting the whole batch over one bad lock.
pub fn gather_resolved(
    entries: &[Arc<RwLock<SymbolEntry>>],
) -> (Vec<Option<Resolved>>, Vec<Option<crate::Result<()>>>) {
    let mut resolved = Vec::with_capacity(entries.len());

    for entry_lock in entries {
        match entry_lock.read() {
            Ok(guard) => resolved.push(Some(Resolved {
                handle: guard
                    .handle()
                    .expect("resolve_multi_symbols attaches handles"),
                size: guard.size() as usize,
                type_info: guard.type_info().clone(),
                requires_rmw: guard.requires_rmw(),
                encoding: guard.encoding(),
            })),
            Err(_) => resolved.push(None),
        }
    }

    let mut failures = vec![None; entries.len()];
    for (i, r) in resolved.iter().enumerate() {
        if r.is_none() {
            failures[i] = Some(Err(crate::Error::PoisonedLock));
        }
    }

    (resolved, failures)
}

/// Lays out one shared, zero-filled buffer for every not-yet-failed entry,
/// contiguously, and returns each entry's `(offset, size)` slot within it.
///
/// Zero-filled, not just sized: any padding/reserved bytes a serializer
/// doesn't touch must reach the PLC as zero, not whatever the allocator left
/// behind.
pub fn plan_write_buffer(
    resolved: &[Option<Resolved>],
    failures: &[Option<crate::Result<()>>],
) -> (Vec<u8>, Vec<Option<(usize, usize)>>) {
    let mut slots = vec![None; resolved.len()];
    let mut total_size = 0usize;
    for (i, r) in resolved.iter().enumerate() {
        if failures[i].is_some() {
            continue;
        }
        let r = r.as_ref().expect("not failed, so resolution succeeded");
        slots[i] = Some((total_size, r.size));
        total_size += r.size;
    }
    (vec![0u8; total_size], slots)
}

/// Which not-yet-failed entries need a read-modify-write pre-read, as
/// `(handle, size)` request pairs plus their original indices.
pub fn collect_rmw_requests(
    resolved: &[Option<Resolved>],
    failures: &[Option<crate::Result<()>>],
) -> (Vec<(SymbolHandle, usize)>, Vec<usize>) {
    let mut requests = Vec::new();
    let mut indices = Vec::new();
    for (i, r) in resolved.iter().enumerate() {
        if failures[i].is_some() {
            continue;
        }
        let r = r.as_ref().expect("not failed, so resolution succeeded");
        if r.requires_rmw {
            requests.push((r.handle, r.size));
            indices.push(i);
        }
    }
    (requests, indices)
}

/// Copies a successfully read-modify-write result into its slot in `buf`.
pub fn apply_rmw_bytes(
    buf: &mut [u8],
    slots: &[Option<(usize, usize)>],
    index: usize,
    bytes: &[u8],
) {
    let (offset, size) = slots[index].expect("not marked failed above");
    buf[offset..offset + size].copy_from_slice(bytes);
}

/// Runs every not-yet-failed entry's serializer directly into its slot in
/// `buf` (on top of its RMW-fetched current bytes if it needed one, or the
/// zeroed buffer otherwise), recording a serialization failure the same way
/// every earlier stage does.
pub fn serialize_all(
    serializers: Vec<SerializerFn<'_>>,
    resolved: &[Option<Resolved>],
    slots: &[Option<(usize, usize)>],
    cache: &SymbolCache,
    buf: &mut [u8],
    failures: &mut [Option<crate::Result<()>>],
) {
    for (i, serializer) in serializers.into_iter().enumerate() {
        if failures[i].is_some() {
            continue;
        }
        let r = resolved[i]
            .as_ref()
            .expect("not failed, so resolution succeeded");
        let (offset, size) = slots[i].expect("not marked failed above");
        if let Err(e) = serializer(r, cache, &mut buf[offset..offset + size]) {
            failures[i] = Some(Err(e));
        }
    }
}

/// Which not-yet-failed entries are ready to write, as `(handle, byte slice,
/// original index)`.
pub fn collect_write_items<'b>(
    resolved: &[Option<Resolved>],
    failures: &[Option<crate::Result<()>>],
    slots: &[Option<(usize, usize)>],
    buf: &'b [u8],
) -> Vec<(SymbolHandle, &'b [u8], usize)> {
    let mut items = Vec::new();
    for (i, r) in resolved.iter().enumerate() {
        if failures[i].is_some() {
            continue;
        }
        let r = r.as_ref().expect("not failed, so resolution succeeded");
        let (offset, size) = slots[i].expect("not marked failed above");
        items.push((r.handle, &buf[offset..offset + size], i));
    }
    items
}

/// Reports the first failure found across every stage (resolve, RMW read,
/// serialize, write), in path order, or `Ok(())` only if every entry made it
/// all the way through.
pub fn first_failure(failures: Vec<Option<crate::Result<()>>>) -> crate::Result<()> {
    for result in failures {
        if let Some(Err(e)) = result {
            return Err(e);
        }
    }
    Ok(())
}

/// Decodes a single already-fetched byte buffer into `T` against the shared
/// type cache; used by both runtimes' `ReadMultiValues::decode`.
pub fn decode<T: serde::de::DeserializeOwned>(
    cache: &SymbolCache,
    bytes: &[u8],
    type_info: &AdsTypeInfo,
    encoding: AdsStringEncoding,
) -> crate::Result<T> {
    tcads_serde::from_bytes_with(bytes, type_info, &*cache.types()?, encoding).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::super::test_types::{dint, structure, symbol, symbol_bytes};
    use super::*;

    fn parse_reply(
        reply: &SumReadWriteResponseOwned,
    ) -> (
        crate::Result<Option<AdsSymbolInfo>>,
        crate::Result<SymbolHandle>,
    ) {
        parse_info_and_handle(reply, AdsStringEncoding::Windows1252)
    }
    use crate::Error;
    use tcads_core::AdsSymbolFlags;

    fn handle(number: u32) -> SymbolHandle {
        SymbolHandle::new(number)
    }

    /// A cache that knows `DINT`, a struct and a function block.
    fn cache() -> SymbolCache {
        let cache = SymbolCache::new(8);
        cache
            .insert_types([
                dint(),
                structure("ST_Pair", 8, &[("a", "DINT", 0), ("b", "DINT", 4)]),
                structure("FB_Block", 12, &[("value", "DINT", 8)]),
            ])
            .unwrap();
        cache
    }

    #[test]
    fn a_batch_asks_for_eight_mebibytes_at_most() {
        assert_eq!(entries_per_batch(SYMBOL_INFO_LEN), 8192);
        assert_eq!(entries_per_batch(TYPE_INFO_LEN), 2048);
        assert_eq!(entries_per_batch(MAX_ENTRY_LEN), 8);
    }

    #[test]
    fn an_entry_that_did_not_fit_is_noticed() {
        assert!(!is_cut_short(&Ok(&[5, 0, 0, 0, 1])));
        assert!(is_cut_short(&Ok(&[6, 0, 0, 0, 1])));
        assert!(!is_cut_short(&Ok(&[])));
        assert!(is_cut_short(&Err(AdsReturnCode::AdsErrDeviceInvalidSize)));
        assert!(!is_cut_short(&Err(
            AdsReturnCode::AdsErrDeviceSymbolNotFound
        )));
    }

    /// The reply to a sum read/write: the code and length of each item, then the data.
    fn reply(items: &[(AdsReturnCode, &[u8])]) -> SumReadWriteResponseOwned {
        let mut bytes = Vec::new();
        for (code, data) in items {
            bytes.extend(code.to_bytes());
            bytes.extend((data.len() as u32).to_le_bytes());
        }
        items.iter().for_each(|(_, data)| bytes.extend(*data));
        SumReadWriteResponseOwned::new(bytes, items.len())
    }

    #[test]
    fn info_and_handle_are_independent() {
        let info = symbol_bytes("MAIN.a", "DINT", 4);
        let ok = AdsReturnCode::Ok;
        let not_found = AdsReturnCode::AdsErrDeviceSymbolNotFound;

        let (a, b) = parse_reply(&reply(&[(ok, &info), (ok, &[7, 0, 0, 0])]));
        assert_eq!(a.unwrap().unwrap().type_name(), "DINT");
        assert_eq!(b.unwrap(), handle(7));

        let (a, b) = parse_reply(&reply(&[(not_found, &[]), (ok, &[7, 0, 0, 0])]));
        assert!(matches!(a, Err(Error::AdsReturnCode(code)) if code == not_found));
        assert_eq!(b.unwrap(), handle(7));
    }

    #[test]
    fn an_info_that_did_not_fit_is_none() {
        let info = symbol_bytes("MAIN.a", "DINT", 4);
        let ok = AdsReturnCode::Ok;
        let too_small = AdsReturnCode::AdsErrDeviceInvalidSize;

        for item in [(ok, &info[..20]), (too_small, &[][..])] {
            let (a, b) = parse_reply(&reply(&[item, (ok, &[7, 0, 0, 0])]));
            assert!(a.unwrap().is_none());
            assert_eq!(b.unwrap(), handle(7));
        }
    }

    #[test]
    fn a_broken_reply_has_no_info_and_no_handle() {
        let (a, b) = parse_reply(&reply(&[]));
        assert!(a.is_err() && b.is_err());

        let ok = AdsReturnCode::Ok;
        let (a, b) = parse_reply(&reply(&[(ok, &[1]), (ok, &[7, 0])]));
        assert!(a.is_err() && b.is_err());
    }

    #[test]
    fn only_what_is_missing_is_fetched() {
        let cache = cache();
        let entry = || cache.resolve_entry("DINT", 4, None).unwrap();
        cache
            .store("complete", entry().with_handle(handle(1)))
            .unwrap();
        cache.store("no_handle", entry()).unwrap();

        let paths = ["complete", "no_handle", "new", "new"];
        let (infos, handles) = partition_missing(&cache, &paths).unwrap();
        assert_eq!(infos.iter().collect::<Vec<_>>(), [&"new"]);
        assert_eq!(handles.iter().collect::<Vec<_>>(), [&"no_handle", &"new"]);
    }

    #[test]
    fn references_are_not_preloaded() {
        let cache = cache();
        store_preloaded(&cache, &symbol("a", "DINT", 4)).unwrap();
        assert!(cache.get("a").unwrap().is_some());

        let mut bytes = symbol_bytes("b", "REFERENCE TO DINT", 8);
        bytes[20..22].copy_from_slice(&AdsSymbolFlags::REFERENCE_TO.to_bytes());
        let reference = AdsSymbolInfo::try_from_slice(&bytes, AdsStringEncoding::Windows1252)
            .unwrap()
            .0;
        store_preloaded(&cache, &reference).unwrap();
        assert!(cache.get("b").unwrap().is_none());
    }

    #[test]
    fn preloading_keeps_an_entry_and_its_handle() {
        let cache = cache();
        let entry = cache.resolve_entry("DINT", 4, None).unwrap();
        cache.store("a", entry.with_handle(handle(1))).unwrap();
        store_preloaded(&cache, &symbol("a", "DINT", 4)).unwrap();

        let entry = cache.get("a").unwrap().unwrap();
        assert_eq!(entry.read().unwrap().handle(), Some(handle(1)));
    }

    #[test]
    fn a_string_in_an_array_asks_for_the_mark_of_the_array() {
        let number = symbol("a", "DINT", 4);
        assert_eq!(array_of_unmarked_string("MAIN.a[1]", &number), None);

        let mut bytes = symbol_bytes("a", "STRING(20)", 21);
        bytes[16..20].copy_from_slice(&AdsTypeId::String.to_bytes());
        let string = AdsSymbolInfo::try_from_slice(&bytes, AdsStringEncoding::Windows1252)
            .unwrap()
            .0;
        for (path, array) in [
            ("MAIN.a[1]", Some("MAIN.a")),
            ("MAIN.a[1, 2]", Some("MAIN.a")),
            ("MAIN.a[1][2]", Some("MAIN.a")),
            ("MAIN.st[3].a[1]", Some("MAIN.st[3].a")),
            ("MAIN.st[3].a", None),
            ("MAIN.a", None),
            ("]", None),
        ] {
            assert_eq!(array_of_unmarked_string(path, &string), array, "{path}");
        }
    }

    #[test]
    fn missing_types_are_listed_once() {
        let infos = [
            symbol("a", "ST_New", 4),
            symbol("b", "ST_New", 4),
            symbol("c", "DINT", 4),
        ];
        let missing = batch_missing_types(&cache(), &infos).unwrap();
        assert_eq!(missing.iter().collect::<Vec<_>>(), ["ST_New"]);
    }

    /// A path can be asked for twice. Its data must not end up under another path.
    #[test]
    fn repeated_paths_get_their_own_data() {
        let cache = cache();
        cache
            .store("known", cache.resolve_entry("DINT", 4, None).unwrap())
            .unwrap();
        let paths = ["a", "known", "b", "a"];
        let (infos, handles) = partition_missing(&cache, &paths).unwrap();
        assert_eq!(handles.iter().collect::<Vec<_>>(), [&"a", &"known", &"b"]);

        let fetched = vec![symbol("a", "DINT", 4), symbol("b", "ST_Pair", 8)];
        let new_handles = vec![handle(1), handle(2), handle(3)];
        apply_resolved(
            &cache,
            &infos,
            &handles,
            fetched,
            HashMap::new(),
            new_handles,
        )
        .unwrap();

        let entries = collect_entries(&cache, &paths).unwrap();
        let found: Vec<_> = entries
            .iter()
            .map(|entry| {
                let entry = entry.read().unwrap();
                (entry.handle().unwrap(), entry.type_info().name().to_owned())
            })
            .collect();
        let expected = [(1, "DINT"), (2, "DINT"), (3, "ST_Pair"), (1, "DINT")];
        assert_eq!(
            found,
            expected.map(|(h, name)| (handle(h), name.to_owned()))
        );
    }

    /// Entries for the given types, with the handles 1, 2, and so on.
    fn entries(cache: &SymbolCache, types: &[(&str, u32)]) -> Vec<Arc<RwLock<SymbolEntry>>> {
        types
            .iter()
            .zip(1..)
            .map(|((name, size), number)| {
                let entry = cache.resolve_entry(name, *size, None).unwrap();
                Arc::new(RwLock::new(entry.with_handle(handle(number))))
            })
            .collect()
    }

    #[test]
    fn a_poisoned_entry_does_not_stop_the_others() {
        let entries = entries(&cache(), &[("DINT", 4), ("DINT", 4)]);
        let poisoned = entries[0].clone();
        let _ = std::thread::spawn(move || {
            let _guard = poisoned.write().unwrap();
            panic!("poison the lock");
        })
        .join();

        let (resolved, failures) = gather_resolved(&entries);
        assert!(resolved[0].is_none());
        assert!(matches!(failures[0], Some(Err(Error::PoisonedLock))));
        assert_eq!(resolved[1].as_ref().unwrap().handle, handle(2));
        assert!(failures[1].is_none());
    }

    #[test]
    fn values_are_written_next_to_each_other() {
        let cache = cache();
        let entries = entries(&cache, &[("DINT", 4), ("FB_Block", 12), ("DINT", 4)]);
        let (resolved, mut failures) = gather_resolved(&entries);

        let (mut buf, slots) = plan_write_buffer(&resolved, &failures);
        assert_eq!(slots, [Some((0, 4)), Some((4, 12)), Some((16, 4))]);
        assert_eq!(buf, [0; 20]);

        // The function block keeps the pointer in front of its field.
        let (requests, indices) = collect_rmw_requests(&resolved, &failures);
        assert_eq!((requests, indices), (vec![(handle(2), 12)], vec![1]));
        apply_rmw_bytes(&mut buf, &slots, 1, &[0xAA; 12]);

        let block = (0x0B0B_0B0Bi32,);
        let serializers = vec![
            make_serializer(&1i32),
            make_serializer(&block),
            make_serializer(&3i32),
        ];
        serialize_all(
            serializers,
            &resolved,
            &slots,
            &cache,
            &mut buf,
            &mut failures,
        );
        let block_bytes = [&[0xAA; 8][..], &[0x0B; 4]].concat();
        let items = collect_write_items(&resolved, &failures, &slots, &buf);
        assert_eq!(
            items,
            [
                (handle(1), &[1, 0, 0, 0][..], 0),
                (handle(2), &block_bytes[..], 1),
                (handle(3), &[3, 0, 0, 0][..], 2)
            ]
        );
        assert!(first_failure(failures).is_ok());
    }

    #[test]
    fn a_failed_value_is_left_out() {
        let cache = cache();
        let entries = entries(&cache, &[("DINT", 4), ("FB_Block", 12), ("DINT", 4)]);
        let (resolved, mut failures) = gather_resolved(&entries);
        failures[1] = Some(Err(Error::Timeout));

        let (mut buf, slots) = plan_write_buffer(&resolved, &failures);
        assert_eq!(slots, [Some((0, 4)), None, Some((4, 4))]);
        assert!(collect_rmw_requests(&resolved, &failures).0.is_empty());

        // A text does not fit in a DINT.
        let serializers = vec![
            make_serializer("text"),
            make_serializer(&2i32),
            make_serializer(&3i32),
        ];
        serialize_all(
            serializers,
            &resolved,
            &slots,
            &cache,
            &mut buf,
            &mut failures,
        );
        let items = collect_write_items(&resolved, &failures, &slots, &buf);
        assert_eq!(items, [(handle(3), &[3, 0, 0, 0][..], 2)]);

        // The first failure in the order of the paths, not of time.
        assert!(matches!(first_failure(failures), Err(Error::Serde(_))));
    }

    #[test]
    fn decode_converts_with_the_types_of_the_cache() {
        let cache = cache();
        let entry = cache.resolve_entry("ST_Pair", 8, None).unwrap();
        let bytes = [1, 0, 0, 0, 2, 0, 0, 0];
        let pair: (i32, i32) = decode(&cache, &bytes, entry.type_info(), entry.encoding()).unwrap();
        assert_eq!(pair, (1, 2));
        assert!(
            decode::<(i32, i32)>(&cache, &bytes[..4], entry.type_info(), entry.encoding()).is_err()
        );
    }

    #[test]
    fn info_and_handle_are_asked_for_by_name() {
        let [info, handle] = info_and_handle_requests("MAIN.a");
        assert_eq!(info.index_group(), IndexGroup::SYMBOL_INFO_BY_NAME_EX);
        assert_eq!(handle.index_group(), IndexGroup::SYMBOL_HANDLE_BY_NAME);
    }

    /// Asking for much more than needed makes the PLC run out of memory when many threads do it.
    #[test]
    fn the_first_request_for_an_info_is_small() {
        let [info, _] = info_and_handle_requests("MAIN.a");
        assert_eq!(info.read_length(), SYMBOL_INFO_LEN);
    }
}
