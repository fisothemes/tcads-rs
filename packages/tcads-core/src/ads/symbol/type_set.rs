use super::ads_type::model::{FieldModel, GuidSource, TypeModel};
use super::ads_type::write::{self, Part};
use super::ads_type::{
    AdsType, AdsTypeFormatter, AdsTypeTarget, builtin, guid_rules, indirect_field_flags, invalid,
};
use super::{AdsTypeFlags, AdsTypeId, AdsTypeInfo, Guid};
use crate::ads::error::{AdsDescribeError, AdsTypeInfoError};
use std::any::type_name;
use std::collections::{BTreeMap, HashMap};

type Result<T = ()> = std::result::Result<T, AdsDescribeError>;

/// The types that you made, ready to be sent like those of a PLC.
///
/// Add your types with [`add`](Self::add). Every type that they need, such as `INT` or
/// `ARRAY [0..2] OF INT`, is added too.
///
/// PLC names ignore upper and lower case, and so does this set.
///
/// # Example
///
/// `tcads-serde` needs the types to turn values into bytes. It keeps them in its `AdsTypeCache`, which you
/// can fill from this set with `cache.insert_all(types)`.
///
/// ```
/// use tcads_core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};
///
/// fn main() -> Result<(), AdsDescribeError> {
///     let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
///     let list = types.add_named("ARRAY [1..3] OF INT")?;
///     assert_eq!(list.size(), 6);
///
///     let names: Vec<_> = types.iter().map(|info| info.name()).collect();
///     assert_eq!(names, ["ARRAY [1..3] OF INT", "INT"]);
///     Ok(())
/// }
/// ```
///
/// # Text
///
/// A PLC with TwinCAT 3.1.4026 sends names and comments as UTF-8, but [`AdsTypeInfo`] reads them as
/// Windows-1252. In the [`AdsTypeInfo`]s of this set, a comment such as `Größe` is therefore wrong for
/// that target. The bytes for a client are right.
#[derive(Debug, Clone)]
pub struct AdsTypeSet {
    target: AdsTypeTarget,
    types: BTreeMap<String, Slot>,
    /// Types that were added since the last time that everything was written.
    new: Vec<String>,
}

#[derive(Debug, Clone)]
struct Slot {
    name: String,
    /// The Rust type, or empty if the type was added by its PLC name.
    rust: &'static str,
    /// Missing while the type is being described.
    model: Option<TypeModel>,
    entry: Option<Entry>,
}

#[derive(Debug, Clone)]
struct Entry {
    guid: Guid,
    bytes: Vec<u8>,
    info: AdsTypeInfo,
}

impl Entry {
    fn new(guid: Guid, bytes: Vec<u8>) -> Result<Self> {
        let (info, _) = AdsTypeInfo::try_from_slice(&bytes)?;
        Ok(Self { guid, bytes, info })
    }
}

/// Upper and lower case are the same in a PLC.
pub(super) fn key(name: &str) -> String {
    name.to_ascii_uppercase()
}

impl AdsTypeSet {
    /// Creates an empty set for a PLC.
    pub fn new(target: AdsTypeTarget) -> Self {
        Self {
            target,
            types: BTreeMap::new(),
            new: Vec::new(),
        }
    }

    /// The PLC that the types are for.
    pub fn target(&self) -> AdsTypeTarget {
        self.target
    }

    /// Adds a type and all types that it needs. A type that is already there stays as it is.
    ///
    /// If this fails, the set does not change.
    ///
    /// # Errors
    ///
    /// [`DifferentTypes`](AdsDescribeError::DifferentTypes) if another Rust type has the same PLC name
    /// but different content. For types that you added with [`import`](Self::import) or
    /// [`add_with`](Self::add_with), only the size is compared.
    pub fn add<T: AdsType>(&mut self) -> Result<&AdsTypeInfo> {
        self.change(|set| set.need::<T>())
    }

    /// Adds a type that is only known when the program runs, for example from a file.
    ///
    /// If this fails, the set does not change.
    pub fn add_with(
        &mut self,
        name: &str,
        describe: impl FnOnce(&mut AdsTypeFormatter<'_>) -> Result,
    ) -> Result<&AdsTypeInfo> {
        self.change(|set| {
            if set.types.contains_key(&key(name)) {
                return Err(AdsDescribeError::NameAlreadyUsed { name: name.into() });
            }
            set.run(name, "", describe)
        })
    }

    /// Adds a type by its PLC name, such as `STRING(80)`, `POINTER TO INT` or
    /// `ARRAY [1..3] OF ST_Motor`.
    ///
    /// The names of your own types have to be in the set already.
    pub fn add_named(&mut self, name: &str) -> Result<&AdsTypeInfo> {
        self.change(|set| set.named(name))
    }

    /// Adds the types that a PLC sent, so that your own types can use them. Types that are already there
    /// stay as they are.
    ///
    /// `entries` is the answer of the PLC to `IndexGroup::DATA_TYPE_UPLOAD`. Its bytes are kept, so a
    /// client gets exactly what the PLC sent. Returns how many types were added.
    ///
    /// If this fails, the set does not change.
    ///
    /// # Limits
    ///
    /// A PLC does not send the alignment of its types, so it is worked out from their fields. This is
    /// wrong for a type with hidden fields that need a larger alignment than the others.
    pub fn import(&mut self, entries: &[u8]) -> Result<usize> {
        let mut imported = BTreeMap::new();
        let mut rest = entries;
        while !rest.is_empty() {
            let length = rest
                .first_chunk()
                .map_or(0, |b| u32::from_le_bytes(*b) as usize);
            if length < AdsTypeInfo::MIN_LENGTH {
                return Err(AdsTypeInfoError::TooShort {
                    expected: AdsTypeInfo::MIN_LENGTH,
                    got: length,
                }
                .into());
            }
            let (info, length) = AdsTypeInfo::try_from_slice(rest)?;
            let (entry, others) = rest.split_at(length);
            imported.insert(key(info.name()), (info, entry));
            rest = others;
        }

        let mut import = Import {
            target: self.target,
            types: &imported,
            aligns: HashMap::new(),
        };
        let mut count = 0;
        for (key, (info, bytes)) in &imported {
            if self.types.contains_key(key) {
                continue;
            }
            let slot = Slot {
                name: info.name().into(),
                rust: "",
                model: Some(import.model(info)),
                entry: Some(Entry {
                    guid: info.guid().cloned().unwrap_or_default(),
                    bytes: bytes.to_vec(),
                    info: info.clone(),
                }),
            };
            self.types.insert(key.clone(), slot);
            count += 1;
        }
        Ok(count)
    }

    /// Finds a type by its PLC name.
    pub fn get(&self, name: &str) -> Option<&AdsTypeInfo> {
        self.entry(name).map(|entry| &entry.info)
    }

    /// The bytes of one type, as the PLC would send them. This is the answer to
    /// `IndexGroup::DATA_TYPE_INFO_BY_NAME_EX`.
    ///
    /// Do not use [`AdsTypeInfo::to_vec`] for this, because it does not know the encoding of the PLC.
    pub fn get_bytes(&self, name: &str) -> Option<&[u8]> {
        self.entry(name).map(|entry| &entry.bytes[..])
    }

    /// The bytes of all types, sorted by name. This is the answer to `IndexGroup::DATA_TYPE_UPLOAD`.
    pub fn to_vec(&self) -> Vec<u8> {
        let entries = self.types.values().filter_map(|slot| slot.entry.as_ref());
        entries.flat_map(|entry| entry.bytes.clone()).collect()
    }

    /// Goes through all types, sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = &AdsTypeInfo> {
        let entries = self.types.values().filter_map(|slot| slot.entry.as_ref());
        entries.map(|entry| &entry.info)
    }

    /// The number of types.
    pub fn len(&self) -> usize {
        self.types.len()
    }

    /// Returns `true` if there are no types.
    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    fn entry(&self, name: &str) -> Option<&Entry> {
        self.types.get(&key(name))?.entry.as_ref()
    }

    /// Runs `action` and writes the new types. If anything fails, they are removed again.
    fn change(
        &mut self,
        action: impl FnOnce(&mut Self) -> Result<TypeModel>,
    ) -> Result<&AdsTypeInfo> {
        self.forget_new(); // Something is left only if a description panicked
        let name = match action(self).and_then(|model| self.write_new().map(|()| model.name)) {
            Ok(name) => name,
            Err(error) => {
                self.forget_new();
                return Err(error);
            }
        };
        self.get(&name)
            .ok_or(AdsDescribeError::NotFinished { name })
    }

    fn forget_new(&mut self) {
        for key in self.new.drain(..) {
            self.types.remove(&key);
        }
    }

    pub(super) fn remove(&mut self, name: &str) {
        self.types.remove(&key(name));
    }

    pub(super) fn model(&self, name: &str) -> Result<&TypeModel> {
        let slot = self.types.get(&key(name));
        slot.and_then(|slot| slot.model.as_ref())
            .ok_or_else(|| AdsDescribeError::TypeNotFound { name: name.into() })
    }

    // Describing

    fn run(
        &mut self,
        name: &str,
        rust: &'static str,
        describe: impl FnOnce(&mut AdsTypeFormatter<'_>) -> Result,
    ) -> Result<TypeModel> {
        if name.is_empty() {
            return Err(invalid(name, "it has no name"));
        }
        let key = key(name);
        let slot = Slot {
            name: name.into(),
            rust,
            model: None,
            entry: None,
        };
        self.types.insert(key.clone(), slot);
        self.new.push(key.clone());
        describe(&mut AdsTypeFormatter::new(self, name))?;
        let model = self.types.get(&key).and_then(|slot| slot.model.clone());
        model.ok_or_else(|| AdsDescribeError::NotFinished { name: name.into() })
    }

    /// Takes the result of a formatter.
    pub(super) fn put(&mut self, model: TypeModel) -> Result {
        match self.types.get_mut(&key(&model.name)) {
            Some(slot) => {
                slot.model = Some(model);
                Ok(())
            }
            None => Err(AdsDescribeError::TypeNotFound { name: model.name }),
        }
    }

    /// Finds or describes a type.
    pub(super) fn need<T: AdsType>(&mut self) -> Result<TypeModel> {
        self.find::<T>()?
            .ok_or_else(|| AdsDescribeError::ContainsItself {
                name: T::name(&self.target).into(),
            })
    }

    /// Finds or describes a type. `None` if it is being described at the moment.
    pub(super) fn find<T: AdsType>(&mut self) -> Result<Option<TypeModel>> {
        let (name, rust) = (T::name(&self.target), type_name::<T>());
        let key = key(&name);
        let Some(slot) = self.types.get(&key) else {
            return self.run(&name, rust, T::describe).map(Some);
        };
        let Some(model) = slot.model.clone() else {
            return Ok(None);
        };
        let different = || AdsDescribeError::DifferentTypes {
            name: name.to_string(),
        };
        if slot.rust.is_empty() {
            let size = T::LAYOUT.map(|layout| layout.size_for(self.target.pointer_size()));
            if size.is_some_and(|size| size != model.size) {
                return Err(different());
            }
        } else if slot.rust != rust {
            // Two Rust types can stand for the same PLC type, but then they have to agree
            let was_new = self.new.contains(&key);
            let before = slot.clone();
            let other = self.run(&name, rust, T::describe);
            self.types.insert(key.clone(), before);
            self.new.retain(|new| *new != key);
            if was_new {
                self.new.push(key);
            }
            if other? != model {
                return Err(different());
            }
        }
        Ok(Some(model))
    }

    /// Finds a type by its PLC name. Creates arrays, pointers, strings and built-in types.
    pub(super) fn named(&mut self, name: &str) -> Result<TypeModel> {
        let name = name.trim();
        let upper = key(name);
        if let Some(slot) = self.types.get(&upper) {
            return slot
                .model
                .clone()
                .ok_or_else(|| AdsDescribeError::ContainsItself { name: name.into() });
        }
        let not_found = || AdsDescribeError::TypeNotFound { name: name.into() };

        match upper.as_str() {
            "STRING" => return self.named("STRING(80)"),
            "WSTRING" => return self.named("WSTRING(80)"),
            _ => {}
        }
        let length = |start: &str| {
            let number = upper.strip_prefix(start)?.strip_suffix(')')?;
            number.trim().parse::<u32>().ok()
        };
        if let Some(length) = length("STRING(") {
            return self.create(&format!("STRING({length})"), |f| f.string(length));
        }
        if let Some(length) = length("WSTRING(") {
            return self.create(&format!("WSTRING({length})"), |f| f.wide_string(length));
        }
        for (start, is_reference) in [("POINTER TO ", false), ("REFERENCE TO ", true)] {
            if upper.starts_with(start) {
                let (target, type_id) = self.pointer_target(&name[start.len()..])?;
                return self.create(&format!("{start}{target}"), |f| {
                    f.indirect(&target, type_id, is_reference)
                });
            }
        }
        if upper.starts_with("ARRAY") {
            let (bounds, item) = split_array(name).ok_or_else(not_found)?;
            let item = self.named(item)?;
            let mut dimensions = Vec::new();
            for (low, high) in &bounds {
                let length = i64::from(*high) - i64::from(*low) + 1;
                dimensions.push((*low, u32::try_from(length).map_err(|_| not_found())?));
            }
            let bounds = bounds
                .iter()
                .map(|(low, high)| (i64::from(*low), i64::from(*high)));
            let name = builtin::array_name(bounds, &item.name);
            return self.create(&name, |f| f.array_of(item, &dimensions));
        }
        if !builtin::add(self, &upper)? {
            return Err(not_found());
        }
        self.model(name).cloned()
    }

    /// Creates a type, unless it is already there under its usual name.
    fn create(
        &mut self,
        name: &str,
        describe: impl FnOnce(&mut AdsTypeFormatter<'_>) -> Result,
    ) -> Result<TypeModel> {
        if let Ok(model) = self.model(name) {
            return Ok(model.clone());
        }
        self.run(name, "", describe)
    }

    /// The name and number type of what a pointer points to. It may still be open, because a struct can
    /// have a pointer to itself.
    fn pointer_target(&mut self, name: &str) -> Result<(String, AdsTypeId)> {
        if let Some(slot) = self.types.get(&key(name.trim()))
            && slot.model.is_none()
        {
            return Ok((slot.name.clone(), AdsTypeId::BigType));
        }
        let target = self.named(name)?;
        Ok((target.name, target.field_type_id))
    }

    // Writing

    /// Writes the new types. This comes last, because a GUID can depend on a type that was not finished
    /// before.
    fn write_new(&mut self) -> Result {
        let mut guids = HashMap::new();
        for key in self.new.clone() {
            let Some(model) = self.types.get(&key).and_then(|slot| slot.model.as_ref()) else {
                continue;
            };
            let guid = self.guid(&model.name, &mut guids)?;
            let bytes = write::type_entry(self.target, model, &guid, |name| {
                let model = self.model(name)?;
                Ok(Part {
                    size: model.size,
                    align: model.align,
                    type_id: model.field_type_id,
                    guid: self.guid(name, &mut guids)?,
                })
            })?;
            let entry = Entry::new(guid, bytes)?;
            if let Some(slot) = self.types.get_mut(&key) {
                slot.entry = Some(entry);
            }
        }
        self.new.clear();
        Ok(())
    }

    pub(super) fn guid_of(&self, name: &str) -> Result<Guid> {
        self.guid(name, &mut HashMap::new())
    }

    fn guid(&self, name: &str, known: &mut HashMap<String, Guid>) -> Result<Guid> {
        if let Some(entry) = self.entry(name) {
            return Ok(entry.guid.clone());
        }
        let key = key(name);
        if let Some(guid) = known.get(&key) {
            return Ok(guid.clone());
        }
        let model = self.model(name)?;
        let guid = match &model.guid {
            GuidSource::Fixed(guid) => guid.clone(),
            GuidSource::Pointer(target) => guid_rules::pointer_to(&self.guid(target, known)?),
            GuidSource::Reference(target) => guid_rules::reference_to(&self.guid(target, known)?),
            GuidSource::Content => {
                let mut inner = Vec::new();
                let fields = model.fields.iter().map(|field| &field.type_name);
                let base = Some(&model.type_name).filter(|name| !name.is_empty());
                for name in fields.chain(base) {
                    // A pointer could lead back to this type
                    inner.push(if self.model(name)?.is_indirect {
                        None
                    } else {
                        Some(self.guid(name, known)?)
                    });
                }
                guid_rules::from_content(model, &inner)
            }
        };
        known.insert(key, guid.clone());
        Ok(guid)
    }
}

/// Goes through the types, so that `AdsTypeCache::insert_all` can take the set.
impl IntoIterator for AdsTypeSet {
    type Item = AdsTypeInfo;
    type IntoIter = std::vec::IntoIter<AdsTypeInfo>;

    fn into_iter(self) -> Self::IntoIter {
        let entries = self.types.into_values().filter_map(|slot| slot.entry);
        let infos: Vec<_> = entries.map(|entry| entry.info).collect();
        infos.into_iter()
    }
}

/// Splits `ARRAY [0..1,1..3] OF INT` into its bounds and `INT`.
fn split_array(name: &str) -> Option<(Vec<(i32, i32)>, &str)> {
    let rest = name.get(5..)?.trim_start().strip_prefix('[')?;
    let (bounds, item) = rest.split_once(']')?;
    let item = item.trim_start();
    if !item.get(..3)?.eq_ignore_ascii_case("OF ") {
        return None;
    }
    let bounds = bounds
        .split(',')
        .map(|bound| {
            let (low, high) = bound.split_once("..")?;
            Some((low.trim().parse().ok()?, high.trim().parse().ok()?))
        })
        .collect::<Option<_>>()?;
    Some((bounds, item[3..].trim()))
}

/// Works out what a PLC does not say about its types.
struct Import<'a> {
    target: AdsTypeTarget,
    types: &'a BTreeMap<String, (AdsTypeInfo, &'a [u8])>,
    aligns: HashMap<String, u32>,
}

impl Import<'_> {
    fn model(&mut self, info: &AdsTypeInfo) -> TypeModel {
        let align = self.align(info.name());
        let mut model = TypeModel::new(info.name(), info.size(), align, info.type_id());
        model.type_name = info.type_name().into();
        model.guid = GuidSource::Fixed(info.guid().cloned().unwrap_or_default());
        model.flags = info.flags() & AdsTypeFlags::BIT_VALUES;
        model.contains = info.flags()
            & (AdsTypeFlags::PLC_POINTER_TYPE
                | AdsTypeFlags::CONTAINS_ONLINE_CHANGE_PTR_REF
                | AdsTypeFlags::TCOM_INTERFACE_PTR
                | AdsTypeFlags::PERSISTENT);
        model.dimensions = info
            .array_infos()
            .iter()
            .map(|array| (array.lower_bound(), array.element_count()))
            .collect();
        for field in info.field_infos() {
            let section = AdsTypeFlags::DATA_ITEM | AdsTypeFlags::TYPE_GUID;
            model.fields.push(FieldModel {
                name: field.name().into(),
                type_name: field.type_name().into(),
                comment: field.comment().into(),
                offset: field.offset(),
                size: field.size(),
                type_id: field.data_type(),
                flags: field.flags() & !(section | AdsTypeFlags::ATTRIBUTES),
                attributes: field
                    .attributes()
                    .iter()
                    .map(|attribute| (attribute.name().into(), attribute.value().into()))
                    .collect(),
            });
        }

        model.field_flags = model.flags;
        let is_reference = info.name().starts_with("REFERENCE TO ");
        if is_reference || info.name().starts_with("POINTER TO ") {
            model.is_indirect = true;
            model.contains = AdsTypeFlags::empty();
            model.field_flags = indirect_field_flags(self.target, is_reference);
            let target = self.types.get(&key(info.type_name()));
            model.field_type_id = match target {
                Some((target, _)) if !is_indirect(target) => target.type_id(),
                _ => AdsTypeId::BigType,
            };
        } else if has_attribute(info, "TcPlcInterfaceType") {
            model.field_flags = AdsTypeFlags::METHOD_DEREF | AdsTypeFlags::IGNORE_PERSIST;
        }
        model
    }

    fn align(&mut self, name: &str) -> u32 {
        let key = key(name);
        if let Some(align) = self.aligns.get(&key) {
            return *align;
        }
        self.aligns.insert(key.clone(), 1); // In case that broken types contain themselves
        let align = match self.types.get(&key) {
            Some((info, _)) => self.align_of(info),
            None => 1,
        };
        self.aligns.insert(key, align);
        align
    }

    fn align_of(&mut self, info: &AdsTypeInfo) -> u32 {
        let pointer_size = self.target.pointer_size().into();
        if is_indirect(info) {
            return pointer_size;
        }
        match info.type_id() {
            AdsTypeId::String if info.type_name().is_empty() => return 1,
            AdsTypeId::WString if info.type_name().is_empty() => return 2,
            _ => {}
        }
        if !info.field_infos().is_empty() {
            let pack = info
                .attributes()
                .iter()
                .find(|attribute| attribute.name().eq_ignore_ascii_case("pack_mode"))
                .and_then(|attribute| attribute.value().parse::<u32>().ok())
                .unwrap_or(8)
                .max(1);
            let mut align = if has_attribute(info, "PouType") {
                pointer_size
            } else {
                1
            };
            for field in info.field_infos().iter().filter(|field| field.is_stored()) {
                if !field.flags().is_bit_values() {
                    align = align.max(self.align(field.type_name()).min(pack));
                }
            }
            return align;
        }
        if !info.type_name().is_empty() {
            return self.align(info.type_name());
        }
        match info.type_id() {
            AdsTypeId::BigType if info.name().eq_ignore_ascii_case("LTIME") => 8,
            AdsTypeId::BigType if info.size() == pointer_size => pointer_size, // An interface
            AdsTypeId::BigType => 1,
            _ => info.size().max(1),
        }
    }
}

fn is_indirect(info: &AdsTypeInfo) -> bool {
    info.name().starts_with("POINTER TO ") || info.name().starts_with("REFERENCE TO ")
}

fn has_attribute(info: &AdsTypeInfo, name: &str) -> bool {
    let mut attributes = info.attributes().iter();
    attributes.any(|attribute| attribute.name().eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> AdsTypeSet {
        AdsTypeSet::new(AdsTypeTarget::X64_4026)
    }

    fn not_found(name: &str) -> AdsDescribeError {
        AdsDescribeError::TypeNotFound { name: name.into() }
    }

    #[test]
    fn names_are_written_in_one_way() -> Result {
        let mut types = set();
        for (name, expected) in [
            ("int", "INT"),
            ("String", "STRING(80)"),
            ("wstring( 5 )", "WSTRING(5)"),
            ("pointer to  int", "POINTER TO INT"),
            ("ARRAY[ 1..3, -1..0 ] of int", "ARRAY [1..3,-1..0] OF INT"),
            (
                "REFERENCE TO ARRAY[0..1] OF POINTER TO BYTE",
                "REFERENCE TO ARRAY [0..1] OF POINTER TO BYTE",
            ),
        ] {
            assert_eq!(types.add_named(name)?.name(), expected);
            let count = types.len();
            assert_eq!(types.add_named(expected)?.name(), expected);
            assert_eq!(types.len(), count, "{expected} was added twice");
        }
        Ok(())
    }

    #[test]
    fn names_that_are_no_types() {
        let mut types = set();
        for name in [
            "",
            "ST_Nothing",
            "POINTER TO ST_Nothing",
            "ARRAY [1..3] OF ST_Nothing",
            "ARRAY [1..3] INT",
            "ARRAY 1..3 OF INT",
            "ARRAY [1] OF INT",
            "ARRAY [3..1] OF INT",
            "ARRAY [1..3] OF",
            "ARRAYé",
            "STRING(x)",
            "STRING(80",
        ] {
            assert!(types.add_named(name).is_err(), "{name}");
            assert!(types.is_empty(), "{name} left something behind");
        }
    }

    #[test]
    fn a_failed_type_leaves_nothing_behind() -> Result {
        let mut types = set();
        types.add::<i16>()?;
        let before = types.to_vec();

        let error = types.add_with("ST_A", |f| {
            f.structure()
                .field::<f64>("a")
                .field_named("b", "ST_Nothing")
                .field::<f64>("A")
                .finish()
        });
        assert_eq!(
            error.unwrap_err(),
            not_found("ST_Nothing"),
            "the first error"
        );
        assert_eq!(types.to_vec(), before);

        let used = AdsDescribeError::NameAlreadyUsed { name: "int".into() };
        assert_eq!(types.add_with("int", |f| f.string(1)).unwrap_err(), used);

        let unfinished = types.add_with("ST_A", |_| Ok(())).unwrap_err();
        assert!(matches!(unfinished, AdsDescribeError::NotFinished { .. }));
        assert_eq!(types.to_vec(), before);
        Ok(())
    }

    #[test]
    fn impossible_types() {
        type Describe = fn(&mut AdsTypeFormatter<'_>) -> Result;
        let cases: [(&str, Describe); 13] = [
            ("itself", |f| {
                f.structure().field_named("a", "ST_A").finish()
            }),
            ("same field twice", |f| {
                f.structure().field::<i8>("a").field::<i8>("A").finish()
            }),
            ("field without a name", |f| {
                f.structure().field::<i8>("").finish()
            }),
            ("pack mode", |f| f.structure().pack(3).finish()),
            ("late pack mode", |f| {
                f.structure().field::<i8>("a").pack(1).finish()
            }),
            ("too small", |f| {
                f.structure().field::<i16>("a").size(1).finish()
            }),
            ("no values", |f| f.enumeration::<i16>().finish()),
            ("value too large", |f| {
                f.enumeration::<i8>().value("a", 128).finish()
            }),
            ("value too small", |f| {
                f.enumeration::<u8>().value("a", -1).finish()
            }),
            ("enum of floats", |f| {
                f.enumeration::<f32>().value("a", 1).finish()
            }),
            ("range", |f| f.sub_range::<u8>(0, 256)),
            ("no elements", |f| f.array::<i8>(&[(0, 0)])),
            ("array too large", |f| f.array::<f64>(&[(0, u32::MAX)])),
        ];
        for (what, describe) in cases {
            let mut types = set();
            assert!(types.add_with("ST_A", describe).is_err(), "{what}");
            assert!(types.is_empty(), "{what}");
        }
    }

    #[test]
    fn structs_that_are_too_large() {
        let mut types = set();
        let error = types.add_with("ST_A", |f| {
            f.structure()
                .field_named("a", "STRING(4294967290)")
                .field::<f64>("b")
                .finish()
        });
        assert!(matches!(error, Err(AdsDescribeError::InvalidType { .. })));
        assert!(types.add_named("STRING(4294967295)").is_err());
        assert!(types.add_named("WSTRING(2147483647)").is_err());
    }

    #[test]
    fn bits_share_a_byte() -> Result {
        let mut types = set();
        let info = types.add_with("ST_A", |f| {
            f.structure()
                .field_named("a", "BIT")
                .field_named("b", "BIT")
                .field::<bool>("c")
                .field_named("d", "BIT")
                .finish()
        })?;
        let offsets: Vec<_> = info.field_infos().iter().map(|f| f.offset()).collect();
        assert_eq!(offsets, [0, 1, 1, 16]);
        assert_eq!(info.size(), 3);
        assert!(types.add_named("ARRAY [0..7] OF BIT").is_err());
        Ok(())
    }

    #[test]
    fn long_dates_need_4026() {
        let mut types = AdsTypeSet::new(AdsTypeTarget::X86_4024);
        assert!(types.add_named("LDATE").is_err());
        assert!(types.add_named("LTIME").is_ok());
    }

    #[test]
    fn own_types_on_top_of_imported_ones() -> Result {
        let mut plc = set();
        plc.add_with("ST_Plc", |f| {
            f.structure()
                .field::<i8>("a")
                .field_named("p", "POINTER TO INT")
                .finish()
        })?;
        let entries = plc.to_vec();

        let mut types = set();
        assert_eq!(types.import(&entries)?, plc.len());
        assert_eq!(types.import(&entries)?, 0);
        assert_eq!(types.to_vec(), entries);

        // The same result with the imported type and with our own
        for types in [&mut types, &mut plc] {
            types.add_with("ST_Own", |f| {
                f.structure()
                    .field::<i8>("b")
                    .field_named("plc", "ST_Plc")
                    .field_named("list", "ARRAY [1..2] OF POINTER TO INT")
                    .finish()
            })?;
        }
        assert_eq!(types.get_bytes("ST_Own"), plc.get_bytes("ST_Own"));
        assert_eq!(types.to_vec(), plc.to_vec());
        Ok(())
    }

    #[test]
    fn broken_entries_are_not_imported() -> Result {
        let mut plc = set();
        plc.add_named("ARRAY [1..2] OF INT")?;
        let entries = plc.to_vec();

        let mut types = set();
        assert!(types.import(&entries[..entries.len() - 1]).is_err());
        assert!(types.import(&[0; 64]).is_err());
        assert!(types.is_empty());
        Ok(())
    }
}
