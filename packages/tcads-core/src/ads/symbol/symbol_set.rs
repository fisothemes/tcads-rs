use super::ads_type::model::TypeModel;
use super::ads_type::{AdsType, AdsTypeTarget};
use super::type_set::key;
use super::wire::LONG;
use super::{
    AdsStringEncoding, AdsSymbol2Flags, AdsSymbolFlags, AdsSymbolInfo, AdsSymbolUploadFlags,
    AdsSymbolUploadInfoV3, AdsTypeFlags, AdsTypeId, AdsTypeSet,
};
use crate::IndexGroup;
use crate::ads::error::AdsDescribeError;
use std::collections::BTreeMap;

type Result<T = ()> = std::result::Result<T, AdsDescribeError>;

/// The variables that you made, ready to be sent like those of a PLC.
///
/// The set gives each variable a place in one block of memory, but it does not have the memory or the
/// values. A server creates a buffer of [`memory_size`](Self::memory_size) bytes and uses the index offset
/// of a variable as the position in it.
///
/// Like the names in a PLC, the names of variables ignore upper and lower case.
///
/// # Example
///
/// ```
/// use tcads_core::{AdsDescribeError, AdsSymbolSet, AdsTypeSet, AdsTypeTarget};
///
/// fn main() -> Result<(), AdsDescribeError> {
///     let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
///     let mut symbols = AdsSymbolSet::new();
///
///     symbols.add::<i16>(&mut types, "MAIN.nCount")?;
///     symbols.add::<[f64; 3]>(&mut types, "MAIN.arSpeed")?;
///     assert_eq!(symbols.memory_size(), 32);
///
///     // A client can also ask for a part of a variable
///     let speed = symbols.find(&types, "MAIN.arSpeed[2]").unwrap();
///     assert_eq!(speed.type_name(), "LREAL");
///     assert_eq!(speed.index_offset().as_u32(), 24);
///     Ok(())
/// }
/// ```
#[derive(Debug, Clone, Default)]
pub struct AdsSymbolSet {
    symbols: BTreeMap<String, AdsSymbolInfo>,
    /// Where the next variable can start.
    end: u32,
}

impl AdsSymbolSet {
    /// Creates an empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a variable of the type `T`, such as `MAIN.nCount`. Its type is added to `types`.
    ///
    /// A type without data, such as an empty struct, adds no variable. A PLC does not list such a
    /// variable either.
    pub fn add<T: AdsType>(&mut self, types: &mut AdsTypeSet, name: &str) -> Result {
        let type_name = types.add::<T>()?.name().to_string();
        self.add_one(types, name, &type_name)
    }

    /// Adds a variable whose type you know by its PLC name, such as `ARRAY [1..3] OF INT`.
    pub fn add_named(&mut self, types: &mut AdsTypeSet, name: &str, type_name: &str) -> Result {
        let type_name = types.add_named(type_name)?.name().to_string();
        self.add_one(types, name, &type_name)
    }

    /// Adds a variable for each field of the struct `T`, like a variable list of a PLC. With the name
    /// `GVL`, the field `nCount` becomes `GVL.nCount`.
    ///
    /// The variables are placed like the fields of the struct, so you can write a whole `T` to the memory,
    /// starting at the first variable. The types of the fields are added to `types`, but not `T`.
    ///
    /// If this fails, no variable is added.
    pub fn add_list<T: AdsType>(&mut self, types: &mut AdsTypeSet, name: &str) -> Result {
        let list_name = T::name(&types.target());
        let is_known = types.get(&list_name).is_some();
        types.add::<T>()?;
        let list = types.model(&list_name)?.clone();
        if !is_known {
            types.remove(&list_name);
        }

        let start = self.next_start(name, 8)?;
        let mut new = Vec::new();
        for field in &list.fields {
            let name = format!("{name}.{}", field.name);
            if !field.flags.intersection(NOT_STORED).is_empty() {
                return Err(invalid(&name, "it is not stored in the list"));
            }
            let model = types.model(&field.type_name)?;
            let offset = start.checked_add(field.offset);
            let offset = offset.ok_or_else(|| too_large(&name))?;
            new.extend(self.create(types, &name, model, offset)?);
        }
        let end = start.checked_add(list.size);
        self.end = end.ok_or_else(|| too_large(name))?;
        self.symbols.extend(new);
        Ok(())
    }

    /// Finds a variable by its full name.
    pub fn get(&self, name: &str) -> Option<&AdsSymbolInfo> {
        self.symbols.get(&key(name))
    }

    /// Finds a variable or a part of one, such as `MAIN.arMotors[2].fSpeed`.
    ///
    /// A `BIT` has the index group [`IndexGroup::PLC_DATA_BITS`], and its index offset is in bits. All
    /// other variables are in [`IndexGroup::PLC_DATA_BYTES`]. Only variables from a `.tmc` file can have other
    /// index groups, see [`memory_size_of`](Self::memory_size_of).
    ///
    /// Returns `None` for something behind a pointer or reference, and for a field that is not stored.
    pub fn find(&self, types: &AdsTypeSet, path: &str) -> Option<AdsSymbolInfo> {
        if let Some(symbol) = self.get(path) {
            return Some(symbol.clone());
        }
        let place = self.locate(types, path)?;
        let mut info = describe(
            types,
            path,
            place.model,
            place.group,
            place.offset,
            place.bit,
        )
        .ok()?;
        if place.is_field {
            info.data_type_id = place.model.field_type_id;
        }
        Some(info)
    }

    /// The number of bytes that the variables in [`IndexGroup::PLC_DATA_BYTES`] need. These are all variables
    /// that you add yourself.
    pub fn memory_size(&self) -> usize {
        self.end as usize
    }

    /// The number of bytes that the variables in one memory area need. Variables from a `.tmc` file can be in
    /// several:
    ///
    /// | Area                                     | Variables                         |
    /// |------------------------------------------|-----------------------------------|
    /// | [`IndexGroup::PLC_DATA_BYTES`]           | All that are not in another area  |
    /// | [`IndexGroup::PLC_MEMORY_BYTES`]         | `AT %M`                           |
    /// | [`IndexGroup::PLC_RETAIN_BYTES`]         | `RETAIN`                          |
    /// | [`IndexGroup::IO_IMAGE_INPUT_BYTES`]     | `AT %I`                           |
    /// | [`IndexGroup::IO_IMAGE_OUTPUT_BYTES`]    | `AT %Q`                           |
    ///
    /// A server needs a buffer for each area. The index group of a `BIT` is one higher, but it is in the same
    /// buffer.
    ///
    /// The size includes the space before the first variable. TwinCAT starts inputs at 128000 and outputs at
    /// 256000.
    pub fn memory_size_of(&self, area: IndexGroup) -> usize {
        if area == IndexGroup::PLC_DATA_BYTES {
            return self.memory_size();
        }
        let ends = self.iter().filter_map(|info| {
            let offset = info.index_offset().as_u32() as usize;
            if info.index_group() == area {
                Some(offset + info.size() as usize)
            } else if info.index_group() == bit_group(area) {
                Some(offset / 8 + 1)
            } else {
                None
            }
        });
        ends.max().unwrap_or(0)
    }

    /// The bytes of all variables, sorted by name. This is the answer to `IndexGroup::SYMBOL_UPLOAD`.
    ///
    /// `encoding` is the one of the PLC, such as `types.target().encoding()`.
    pub fn to_vec(&self, encoding: AdsStringEncoding) -> Vec<u8> {
        self.iter().flat_map(|info| info.to_vec(encoding)).collect()
    }

    /// Goes through all variables, sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = &AdsSymbolInfo> {
        self.symbols.values()
    }

    /// The number of variables.
    pub fn len(&self) -> usize {
        self.symbols.len()
    }

    /// Returns `true` if there are no variables.
    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    /// Counts the variables and types. Its bytes are the answer to `IndexGroup::SYMBOL_UPLOAD_INFO2`, and
    /// a client asks for this first.
    ///
    /// It says that a `STRING` is Windows-1252, unless its variable is marked as UTF-8.
    pub fn upload_info(&self, types: &AdsTypeSet) -> AdsSymbolUploadInfoV3 {
        let mut flags = AdsSymbolUploadFlags::empty();
        flags.set(
            AdsSymbolUploadFlags::IS_64BIT_PLATFORM,
            types.target().pointer_size() == 8,
        );
        AdsSymbolUploadInfoV3::new(
            self.len() as u32,
            self.to_vec(types.target().encoding()).len() as u32,
            types.len() as u32,
            types.to_vec().len() as u32,
            0,
            0,
            0,
            types.target().code_page(),
            flags,
        )
    }

    /// Takes variables that already have an address.
    #[cfg(feature = "tmc")]
    pub(super) fn fill(&mut self, infos: Vec<AdsSymbolInfo>) -> Result {
        for info in infos {
            let key = key(info.name());
            if self.symbols.contains_key(&key) {
                let name = info.name().into();
                return Err(AdsDescribeError::NameAlreadyUsed { name });
            }
            let offset = info.index_offset().as_u32();
            let end = if info.index_group() == IndexGroup::PLC_DATA_BYTES {
                let end = offset.checked_add(info.size());
                end.ok_or_else(|| too_large(info.name()))?
            } else if info.index_group() == IndexGroup::PLC_DATA_BITS {
                offset / 8 + 1
            } else {
                0
            };
            self.end = self.end.max(end);
            self.symbols.insert(key, info);
        }
        Ok(())
    }

    fn add_one(&mut self, types: &AdsTypeSet, name: &str, type_name: &str) -> Result {
        let model = types.model(type_name)?;
        let start = self.next_start(name, model.align)?;
        let end = start.checked_add(model.size);
        let end = end.ok_or_else(|| too_large(name))?;
        if let Some((key, entry)) = self.create(types, name, model, start)? {
            self.symbols.insert(key, entry);
            self.end = end;
        }
        Ok(())
    }

    fn next_start(&self, name: &str, align: u32) -> Result<u32> {
        let start = self.end.checked_next_multiple_of(align);
        start.ok_or_else(|| too_large(name))
    }

    /// Checks and creates a variable. `None` if it has no data.
    fn create(
        &self,
        types: &AdsTypeSet,
        name: &str,
        model: &TypeModel,
        offset: u32,
    ) -> Result<Option<(String, AdsSymbolInfo)>> {
        if name.is_empty() {
            return Err(invalid(name, "it has no name"));
        }
        if model.is_bit() {
            return Err(invalid(name, "only a field can be a BIT"));
        }
        if self.symbols.contains_key(&key(name)) {
            return Err(AdsDescribeError::NameAlreadyUsed { name: name.into() });
        }
        if model.size == 0 {
            return Ok(None);
        }
        let entry = describe(types, name, model, IndexGroup::PLC_DATA_BYTES, offset, None)?;
        Ok(Some((key(name), entry)))
    }

    fn locate<'t>(&self, types: &'t AdsTypeSet, path: &str) -> Option<Place<'t>> {
        // The name of a variable has dots too, so try the longest one first
        let ends = path.match_indices(['.', '[']).map(|(at, _)| at).rev();
        let (symbol, mut rest) = ends
            .map(|end| (self.get(&path[..end]), &path[end..]))
            .find_map(|(symbol, rest)| Some((symbol?, rest)))?;

        let mut place = Place {
            model: types.model(symbol.type_name()).ok()?,
            group: symbol.index_group(),
            offset: symbol.index_offset().as_u32(),
            bit: None,
            is_field: false,
        };
        while !rest.is_empty() {
            place.model = without_alias(types, place.model)?;
            rest = if let Some(index) = rest.strip_prefix('[') {
                let (index, rest) = index.split_once(']')?;
                place.element(types, index)?;
                rest
            } else {
                let field = rest.strip_prefix('.')?;
                let end = field.find(['.', '[']).unwrap_or(field.len());
                place.field(types, &field[..end])?;
                &field[end..]
            };
        }
        Some(place)
    }
}

const NOT_STORED: AdsTypeFlags = AdsTypeFlags::STATIC.union(AdsTypeFlags::PROP_ITEM);

/// A part of a variable.
struct Place<'t> {
    model: &'t TypeModel,
    /// The index group of the memory area, for everything but a `BIT`.
    group: IndexGroup,
    offset: u32,
    /// The bit inside the byte at `offset`.
    bit: Option<u32>,
    /// A field of a struct, not an element of an array.
    is_field: bool,
}

impl<'t> Place<'t> {
    /// Moves to an element of an array. `index` is what stands between the brackets.
    fn element(&mut self, types: &'t AdsTypeSet, index: &str) -> Option<()> {
        let index: Vec<i64> = index
            .split(',')
            .map(|index| index.trim().parse().ok())
            .collect::<Option<_>>()?;
        let dimensions = &self.model.dimensions;
        if index.len() != dimensions.len() {
            return None;
        }
        let mut number = 0;
        for (index, (low, length)) in index.iter().zip(dimensions) {
            let index = u32::try_from(index.checked_sub(i64::from(*low))?).ok()?;
            if index >= *length {
                return None;
            }
            number = number * length + index;
        }
        self.model = types.model(&self.model.type_name).ok()?;
        self.offset += number * self.model.size;
        self.is_field = false;
        Some(())
    }

    /// Moves to a field of a struct.
    fn field(&mut self, types: &'t AdsTypeSet, name: &str) -> Option<()> {
        let mut fields = self.model.fields.iter();
        let field = fields.find(|field| field.name.eq_ignore_ascii_case(name))?;
        if field.flags.intersects(NOT_STORED) {
            return None;
        }
        self.model = types.model(&field.type_name).ok()?;
        if field.flags.is_bit_values() {
            self.offset += field.offset / 8;
            self.bit = Some(field.offset % 8);
        } else {
            self.offset += field.offset;
        }
        self.is_field = true;
        Some(())
    }
}

/// Follows other names for a type, until there is something with fields or elements.
fn without_alias<'t>(types: &'t AdsTypeSet, mut model: &'t TypeModel) -> Option<&'t TypeModel> {
    while model.fields.is_empty() && model.dimensions.is_empty() {
        if model.is_indirect || model.type_name.is_empty() {
            return None;
        }
        model = types.model(&model.type_name).ok()?;
    }
    Some(model)
}

/// The index group for a `BIT` in the same memory area.
fn bit_group(area: IndexGroup) -> IndexGroup {
    area.as_u32().wrapping_add(1).into()
}

/// Describes a variable, or a part of one, in the memory area `area`.
pub(super) fn describe(
    types: &AdsTypeSet,
    name: &str,
    model: &TypeModel,
    area: IndexGroup,
    offset: u32,
    bit: Option<u32>,
) -> Result<AdsSymbolInfo> {
    let target: AdsTypeTarget = types.target();
    let field_flags = model.field_flags;

    let mut extended = AdsSymbol2Flags::empty();
    if target.is_4026() {
        extended.set(
            AdsSymbol2Flags::PLC_POINTER_TYPE,
            field_flags.intersects(AdsTypeFlags::PLC_POINTER_TYPE | AdsTypeFlags::METHOD_DEREF),
        );
        extended.set(
            AdsSymbol2Flags::ONLINE_CHANGE_PTR_REF_TYPE,
            field_flags.contains(AdsTypeFlags::CONTAINS_ONLINE_CHANGE_PTR_REF)
                && !field_flags.contains(AdsTypeFlags::METHOD_DEREF),
        );
    }
    let mut flags = AdsSymbolFlags::TYPE_GUID;
    flags.set(AdsSymbolFlags::BIT_VALUE, bit.is_some());
    flags.set(AdsSymbolFlags::REFERENCE_TO, field_flags.is_reference_to());
    flags.set(
        AdsSymbolFlags::METHOD_DEREF,
        field_flags.contains(AdsTypeFlags::METHOD_DEREF),
    );
    flags.set(
        AdsSymbolFlags::TCOM_INTERFACE_PTR,
        field_flags.contains(AdsTypeFlags::TCOM_INTERFACE_PTR),
    );
    flags.set(AdsSymbolFlags::EXTENDED_FLAGS, !extended.is_empty());

    let (index_group, index_offset) = match bit {
        Some(bit) => {
            let offset = offset.checked_mul(8).ok_or_else(|| too_large(name))?;
            (bit_group(area), offset + bit)
        }
        None => (area, offset),
    };

    let mut info = AdsSymbolInfo {
        index_group,
        index_offset: index_offset.into(),
        size: model.size,
        // A pointer has the ID of its target only as a field, or if the target is an array without a name
        data_type_id: if model.is_indirect && !model.type_name.starts_with("ARRAY ") {
            AdsTypeId::BigType
        } else {
            model.field_type_id
        },
        flags,
        extended_flags: (!extended.is_empty()).then_some(extended),
        name: target.text(name, LONG)?,
        type_name: target.text(&model.name, LONG)?,
        comment: String::new(),
        guid: Some(types.guid_of(&model.name)?),
        attributes: Vec::new(),
        refactor_infos: Vec::new(),
        rest: Vec::new(),
    };
    fill_up(&mut info, target.encoding());
    Ok(info)
}

/// The length of an entry is a multiple of 8.
pub(super) fn fill_up(info: &mut AdsSymbolInfo, encoding: AdsStringEncoding) {
    info.rest.clear();
    let length = info.to_vec(encoding).len();
    info.rest = vec![0; length.next_multiple_of(8) - length];
}

fn invalid(name: &str, reason: &str) -> AdsDescribeError {
    AdsDescribeError::InvalidVariable {
        name: name.into(),
        reason: reason.into(),
    }
}

fn too_large(name: &str) -> AdsDescribeError {
    invalid(name, "there is no space left for it")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AdsSymbolInfoIterator;

    #[test]
    fn variables_are_aligned_and_sorted() -> Result {
        let mut types = AdsTypeSet::new(AdsTypeTarget::X86_4024);
        let mut symbols = AdsSymbolSet::new();
        symbols.add::<bool>(&mut types, "MAIN.z")?;
        symbols.add::<f64>(&mut types, "main.a")?;
        symbols.add_named(&mut types, "MAIN.p", "POINTER TO INT")?;

        let bytes = symbols.to_vec(types.target().encoding());
        let sent: Vec<_> = AdsSymbolInfoIterator::new(&bytes, types.target().encoding())
            .map(|info| info.unwrap())
            .map(|info| (info.name().to_string(), info.index_offset().as_u32()))
            .collect();
        let expected = [("main.a", 8), ("MAIN.p", 16), ("MAIN.z", 0)];
        assert_eq!(sent, expected.map(|(name, at)| (name.to_string(), at)));
        assert_eq!(symbols.memory_size(), 20);

        let info = symbols.upload_info(&types);
        assert_eq!(info.symbol_count(), 3);
        assert_eq!(info.symbol_blob_size() as usize, bytes.len());
        assert_eq!(info.data_type_blob_size() as usize, types.to_vec().len());
        assert_eq!(info.platform_ptr_size(), 4);
        assert_eq!(info.encoding_code_page(), 1252);
        Ok(())
    }

    /// The values are from real PLCs.
    #[test]
    fn pointers_and_interfaces() -> Result {
        use AdsTypeId::{BigType, Int16};
        let id = "00000001-0000-0000-e000-000000000064".parse().unwrap();
        let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
        types.add_with("ITcUnknown", |f| f.tcom_interface(id))?;
        types.add_with("I_Thing", |f| f.interface())?;
        types.add_with("ST_Pointer", |f| {
            f.structure().field_named("p", "POINTER TO INT").finish()
        })?;
        let mut symbols = AdsSymbolSet::new();
        for (name, type_name, flags, extended, id) in [
            ("a", "POINTER TO INT", 0x8008, 9, BigType),
            ("b", "ARRAY [0..1] OF POINTER TO INT", 0x0008, 0, Int16),
            ("c", "ITcUnknown", 0x8098, 1, BigType),
            ("d", "ARRAY [0..1] OF ITcUnknown", 0x8098, 1, BigType),
            ("e", "POINTER TO ITcUnknown", 0x8088, 1, BigType),
            ("f", "REFERENCE TO ITcUnknown", 0x808c, 1, BigType),
            ("g", "POINTER TO I_Thing", 0x8088, 1, BigType),
            ("i", "POINTER TO ARRAY [0..3] OF INT", 0x8008, 9, Int16),
            ("j", "REFERENCE TO ARRAY [-5..-3] OF INT", 0x800c, 9, Int16),
        ] {
            symbols.add_named(&mut types, name, type_name)?;
            let info = symbols.get(name).unwrap();
            assert_eq!(info.flags().as_raw(), flags, "{type_name}");
            let real = info.extended_flags().map_or(0, |flags| flags.bits());
            assert_eq!(real, extended, "{type_name}");
            assert_eq!(info.data_type_id(), id, "{type_name}");
        }

        // A field has the ID of the target
        symbols.add_named(&mut types, "h", "ST_Pointer")?;
        let id = |path| symbols.find(&types, path).unwrap().data_type_id();
        assert_eq!((id("b[1]"), id("h.p")), (BigType, Int16));
        Ok(())
    }

    #[test]
    fn variables_that_are_not_possible() -> Result {
        let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
        let mut symbols = AdsSymbolSet::new();
        symbols.add::<i16>(&mut types, "a")?;
        assert_eq!(
            symbols.add::<i32>(&mut types, "A"),
            Err(AdsDescribeError::NameAlreadyUsed { name: "A".into() })
        );
        assert!(symbols.add::<i16>(&mut types, "").is_err());
        assert!(symbols.add_named(&mut types, "b", "BIT").is_err());
        assert!(symbols.add_named(&mut types, "b", "ST_Nothing").is_err());
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols.memory_size(), 2);
        Ok(())
    }

    #[test]
    fn an_empty_struct_is_no_variable() -> Result {
        let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
        types.add_with("ST_Empty", |f| f.structure().finish())?;
        let mut symbols = AdsSymbolSet::new();
        symbols.add_named(&mut types, "a", "ST_Empty")?;
        assert!(symbols.is_empty());
        Ok(())
    }
}
