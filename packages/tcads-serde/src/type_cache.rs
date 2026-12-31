use crate::TypeProvider;
use crate::resolvers::{ResolvedField, resolve_fields};
use indexmap::IndexMap;
use std::ops::Index;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use tcads_core::{AdsStringEncoding, AdsTypeInfo};

/// A simple, owned in‑memory cache for ADS type metadata.
///
/// This implements [`TypeProvider`] using an `IndexMap`. It's suitable for most
/// use cases and can be wrapped in `Arc<RwLock<...>>` if thread‑safety is needed.
///
/// It works out where the fields of a struct are when they are first needed, and remembers that
/// until a type is replaced or removed.
///
/// # Example
/// ```
/// use tcads_serde::{AdsTypeCache, TypeProvider};
///
/// let mut cache = AdsTypeCache::new(4);
/// // In practice, you'd fetch metadata from the PLC and insert it.
/// // cache.insert(motor_type_info);
/// ```
#[derive(serde::Deserialize, serde::Serialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct AdsTypeCache {
    map: IndexMap<String, CachedType>,
    ptr_size: u8,
}

#[derive(serde::Deserialize, serde::Serialize, Debug, Clone)]
#[serde(from = "AdsTypeInfo", into = "AdsTypeInfo")]
struct CachedType {
    info: Arc<AdsTypeInfo>,
    /// Where the fields are. Empty until they are needed.
    fields: OnceLock<Box<[CachedField]>>,
}

/// A [`ResolvedField`] that refers to its type by its position in the map.
#[derive(Debug, Clone)]
struct CachedField {
    name: String,
    offset: u32,
    size: u32,
    bit: Option<u8>,
    encoding: Option<AdsStringEncoding>,
    type_index: usize,
}

impl From<AdsTypeInfo> for CachedType {
    fn from(info: AdsTypeInfo) -> Self {
        Self {
            info: Arc::new(info),
            fields: OnceLock::new(),
        }
    }
}

impl From<CachedType> for AdsTypeInfo {
    fn from(cached: CachedType) -> Self {
        Arc::unwrap_or_clone(cached.info)
    }
}

/// The fields follow from the types, so they say nothing about equality.
impl PartialEq for CachedType {
    fn eq(&self, other: &Self) -> bool {
        self.info == other.info
    }
}

impl Eq for CachedType {}

impl AdsTypeCache {
    /// Creates a new empty cache with the given platform pointer size.
    ///
    /// The pointer size should be 4 for 32‑bit platforms or 8 for 64‑bit
    /// platforms. This is used to correctly interpret pointer‑sized types
    /// like `PVOID`, `REFERENCE TO`, and `INTERFACE`.
    pub fn new(ptr_size: u8) -> Self {
        Self {
            map: IndexMap::new(),
            ptr_size,
        }
    }

    /// Inserts a type definition into the cache.
    ///
    /// If the type already exists, it is overwritten.
    pub fn insert(&mut self, info: AdsTypeInfo) -> Option<AdsTypeInfo> {
        // The same type again changes nothing, so keep what is remembered.
        if self.get_type_info(info.name()) == Some(&info) {
            return Some(info);
        }

        let replaced = self.map.insert(info.name().to_string(), info.into())?;
        self.forget_fields();
        Some(replaced.into())
    }

    /// Inserts multiple type definitions into the cache.
    ///
    /// This is a convenience method for bulk insertion, e.g., from
    /// `RuntimeDevice::get_all_type_infos()`.
    pub fn insert_all(&mut self, types: impl IntoIterator<Item = AdsTypeInfo>) {
        for info in types {
            self.insert(info);
        }
    }

    /// Removes a type definition from the cache.
    ///
    /// Returns the removed type, or `None` if it was not present.
    pub fn remove(&mut self, name: &str) -> Option<AdsTypeInfo> {
        let removed = self.map.swap_remove(name)?;
        self.forget_fields();
        Some(removed.into())
    }

    /// Returns `true` if the cache contains a type with the given name.
    pub fn contains_type(&self, name: &str) -> bool {
        self.map.contains_key(name)
    }

    /// Returns an iterator over all type names in the cache.
    pub fn get_type_names(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(|s| s.as_str())
    }

    /// Returns the type definition for the given name, shared with the cache.
    ///
    /// Reading and writing values is fastest with this one, or with the reference from
    /// [`get_type_info`](TypeProvider::get_type_info). A copy of your own works too.
    pub fn get_shared_type_info(&self, name: &str) -> Option<Arc<AdsTypeInfo>> {
        self.map.get(name).map(|cached| cached.info.clone())
    }

    /// Returns a mutable reference to the type definition for the given name.
    ///
    /// This allows in‑place modifications of cached type metadata.
    pub fn get_type_info_mut(&mut self, name: &str) -> Option<&mut AdsTypeInfo> {
        // The caller can change anything, and other types may refer to this one.
        self.forget_fields();
        self.map
            .get_mut(name)
            .map(|cached| Arc::make_mut(&mut cached.info))
    }

    /// Clears all type definitions from the cache.
    pub fn clear(&mut self) {
        self.map.clear();
    }

    /// Sets the platform pointer size.
    pub fn set_platform_ptr_size(&mut self, ptr_size: u8) {
        self.ptr_size = ptr_size;
        self.forget_fields();
    }

    /// Returns an iterator over all cached type definitions.
    pub fn iter(&self) -> impl Iterator<Item = &AdsTypeInfo> {
        self.map.values().map(|cached| &*cached.info)
    }

    /// Forgets where fields are, because a type that they refer to may be different now.
    fn forget_fields(&mut self) {
        for cached in self.map.values_mut() {
            cached.fields.take();
        }
    }

    fn find_fields(&self, info: &AdsTypeInfo) -> crate::Result<Box<[CachedField]>> {
        let fields = resolve_fields(info.field_infos(), self)?;
        fields
            .iter()
            .map(|field| {
                let type_name = field.type_info().name();
                Ok(CachedField {
                    name: field.name().to_string(),
                    offset: field.offset(),
                    size: field.size(),
                    bit: field.bit(),
                    encoding: field.encoding(),
                    type_index: self
                        .map
                        .get_index_of(type_name)
                        .ok_or_else(|| crate::Error::TypeNotFound(type_name.to_string()))?,
                })
            })
            .collect()
    }
}

impl TypeProvider for AdsTypeCache {
    fn get_type_info(&self, type_name: &str) -> Option<&AdsTypeInfo> {
        self.map.get(type_name).map(|cached| &*cached.info)
    }

    fn get_platform_ptr_size(&self) -> u8 {
        self.ptr_size
    }

    fn get_fields<'a>(
        &'a self,
        type_info: &'a AdsTypeInfo,
    ) -> crate::Result<Rc<[ResolvedField<'a>]>> {
        // The caller can have a different type of the same name, for example an older one.
        let Some(cached) = self.map.get(type_info.name()).filter(|cached| {
            std::ptr::eq(&*cached.info, type_info)
                || cached.info.field_infos() == type_info.field_infos()
        }) else {
            return Ok(resolve_fields(type_info.field_infos(), self)?.into());
        };

        let fields = match cached.fields.get() {
            Some(fields) => fields,
            None => {
                let fields = self.find_fields(&cached.info)?;
                cached.fields.get_or_init(|| fields)
            }
        };

        Ok(fields
            .iter()
            .map(|field| {
                ResolvedField::new(field.offset, field.size, &self.map[field.type_index].info)
                    .with_name(&field.name)
                    .with_bit(field.bit)
                    .with_encoding(field.encoding)
            })
            .collect())
    }
}

impl Index<&str> for AdsTypeCache {
    type Output = AdsTypeInfo;

    /// Returns a reference to the type definition for the given name.
    ///
    /// # Panics
    ///
    /// Panics if the type name is not present in the cache.
    fn index(&self, index: &str) -> &AdsTypeInfo {
        self.get_type_info(index).expect("Type not found in cache")
    }
}
