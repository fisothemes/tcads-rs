use crate::resolvers::{ResolvedField, resolve_fields};
use std::rc::Rc;
use tcads_core::ads::AdsTypeInfo;

/// A trait for fetching TwinCAT type metadata.
///
/// # Note
///
/// The provider is responsible for caching [`AdsTypeInfo`] entries to avoid
/// expensive network round‑trips. Since each [`get_type_info`](TypeProvider::get_type_info) call
/// would otherwise require an ADS read, it is strongly recommended to implement
/// this with a cache (e.g. `HashMap<String, AdsTypeInfo>`).
pub trait TypeProvider {
    /// Returns the type definition for the given type name, or [`None`] if not found.
    ///
    /// # Performance
    ///
    /// This method is called frequently during serialization and deserialization of nested structs.
    /// The provider should return `O(1)` lookups.
    fn get_type_info(&self, type_name: &str) -> Option<&AdsTypeInfo>;

    /// Returns the platform pointer size.
    ///
    /// This can be used to correctly interpret between interfaces vs FBs in some situations.
    fn get_platform_ptr_size(&self) -> u8;

    /// Returns the fields of a struct, union or function block. See [`resolve_fields`].
    ///
    /// # Performance
    ///
    /// This looks up the type of every field, each time it is called. Implement it if your provider
    /// can remember the result, as [`AdsTypeCache`](crate::AdsTypeCache) does.
    fn get_fields<'a>(
        &'a self,
        type_info: &'a AdsTypeInfo,
    ) -> crate::Result<Rc<[ResolvedField<'a>]>>
    where
        Self: Sized,
    {
        Ok(resolve_fields(type_info.field_infos(), self)?.into())
    }
}
