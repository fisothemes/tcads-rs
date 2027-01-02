use super::SetupError;
use std::fmt;
use tcads_core::{AdsReturnCode, AdsType, AdsTypeInfo, AdsTypeSet};
use tcads_serde::{AdsTypeCache, DeserializeOwned, Serialize, TypeProvider};

/// The PLC types of all values that the handlers use. Converts between values and bytes.
pub struct Types {
    set: AdsTypeSet,
    cache: AdsTypeCache,
}

impl Types {
    pub fn new(set: AdsTypeSet) -> Self {
        let mut cache = AdsTypeCache::new(set.target().pointer_size());
        cache.insert_all(set.iter().cloned());
        Self { set, cache }
    }

    pub fn decode<T: AdsType + DeserializeOwned>(&self, data: &[u8]) -> Result<T, AdsReturnCode> {
        self.with::<T, _>(|info, cache| {
            if data.len() != info.size() as usize {
                return Err(AdsReturnCode::AdsErrDeviceInvalidSize);
            }
            tcads_serde::from_bytes(data, info, cache)
                .map_err(|_| AdsReturnCode::AdsErrDeviceInvalidData)
        })
    }

    pub fn encode<T: AdsType + Serialize>(&self, value: &T) -> Result<Vec<u8>, AdsReturnCode> {
        self.with::<T, _>(|info, cache| {
            tcads_serde::to_vec(value, info, cache)
                .map_err(|_| AdsReturnCode::AdsErrDeviceInvalidData)
        })
    }

    /// How many bytes a value has.
    pub fn size_of<T: AdsType>(&self) -> Option<usize> {
        self.with::<T, _>(|info, _| Ok(info.size() as usize)).ok()
    }

    fn with<T: AdsType, R>(
        &self,
        f: impl FnOnce(&AdsTypeInfo, &AdsTypeCache) -> Result<R, AdsReturnCode>,
    ) -> Result<R, AdsReturnCode> {
        let name = T::name(&self.set.target());
        if let Some(info) = self.cache.get_type_info(&name) {
            return f(info, &self.cache);
        }

        // Slow, but correct: an extractor of the user has a `Data` inside, and no `add_types`.
        let describe = || -> Result<(String, Self), SetupError> {
            let mut set = self.set.clone();
            let name = set.add::<T>()?.name().to_string();
            Ok((name, Self::new(set)))
        };
        let (name, types) = describe().map_err(|_| AdsReturnCode::AdsErrDeviceError)?;
        let info = types.cache.get_type_info(&name);
        f(info.ok_or(AdsReturnCode::AdsErrDeviceError)?, &types.cache)
    }
}

impl fmt::Debug for Types {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Types").finish_non_exhaustive()
    }
}
