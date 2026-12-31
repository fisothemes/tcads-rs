use super::ads_type::model::TypeModel;
use super::ads_type::write::{count, with_length};
use super::ads_type::{AdsType, AdsTypeTarget};
use super::type_set::key;
use super::{
    AdsSymbol2Flags, AdsSymbolFlags, AdsSymbolInfo, AdsSymbolUploadFlags, AdsSymbolUploadInfoV3,
    AdsTypeFlags, AdsTypeSet,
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
///     symbols.add::<[f64; 3]>(&mut types, "MAIN.aSpeed")?;
///     assert_eq!(symbols.memory_size(), 32);
///
///     // A client can also ask for a part of a variable
///     let speed = symbols.find(&types, "MAIN.aSpeed[2]").unwrap();
///     assert_eq!(speed.info().type_name(), "LREAL");
///     assert_eq!(speed.info().index_offset().as_u32(), 24);
///     Ok(())
/// }
/// ```
#[derive(Debug, Clone, Default)]
pub struct AdsSymbolSet {
    symbols: BTreeMap<String, AdsSymbolEntry>,
    /// Where the next variable can start.
    end: u32,
}

/// A variable, or a part of one, with the bytes that a PLC would send for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdsSymbolEntry {
    info: AdsSymbolInfo,
    bytes: Vec<u8>,
}

impl AdsSymbolEntry {
    /// The name, type and place of the variable.
    pub fn info(&self) -> &AdsSymbolInfo {
        &self.info
    }

    /// The answer to `IndexGroup::SYMBOL_INFO_BY_NAME_EX`.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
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
            new.extend(self.entry(types, &name, model, offset)?);
        }
        let end = start.checked_add(list.size);
        self.end = end.ok_or_else(|| too_large(name))?;
        self.symbols.extend(new);
        Ok(())
    }

    /// Finds a variable by its full name.
    pub fn get(&self, name: &str) -> Option<&AdsSymbolEntry> {
        self.symbols.get(&key(name))
    }

    /// Finds a variable or a part of one, such as `MAIN.aMotors[2].fSpeed`.
    ///
    /// A `BIT` has the index group [`IndexGroup::PLC_DATA_BITS`], and its index offset is in bits. All
    /// other variables are in [`IndexGroup::PLC_DATA_BYTES`].
    ///
    /// Returns `None` for something behind a pointer or reference, and for a field that is not stored.
    pub fn find(&self, types: &AdsTypeSet, path: &str) -> Option<AdsSymbolEntry> {
        if let Some(symbol) = self.get(path) {
            return Some(symbol.clone());
        }
        let place = self.locate(types, path)?;
        entry(types, path, place.model, place.offset, place.bit).ok()
    }

    /// The number of bytes that the variables need.
    pub fn memory_size(&self) -> usize {
        self.end as usize
    }

    /// The bytes of all variables, sorted by name. This is the answer to `IndexGroup::SYMBOL_UPLOAD`.
    pub fn to_vec(&self) -> Vec<u8> {
        let symbols = self.symbols.values();
        symbols.flat_map(|symbol| symbol.bytes.clone()).collect()
    }

    /// Goes through all variables, sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = &AdsSymbolEntry> {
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
            self.to_vec().len() as u32,
            types.len() as u32,
            types.to_vec().len() as u32,
            0,
            0,
            0,
            types.target().code_page(),
            flags,
        )
    }

    fn add_one(&mut self, types: &AdsTypeSet, name: &str, type_name: &str) -> Result {
        let model = types.model(type_name)?;
        let start = self.next_start(name, model.align)?;
        let end = start.checked_add(model.size);
        let end = end.ok_or_else(|| too_large(name))?;
        if let Some((key, entry)) = self.entry(types, name, model, start)? {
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
    fn entry(
        &self,
        types: &AdsTypeSet,
        name: &str,
        model: &TypeModel,
        offset: u32,
    ) -> Result<Option<(String, AdsSymbolEntry)>> {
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
        let entry = entry(types, name, model, offset, None)?;
        Ok(Some((key(name), entry)))
    }

    fn locate<'t>(&self, types: &'t AdsTypeSet, path: &str) -> Option<Place<'t>> {
        // The name of a variable has dots too, so try the longest one first
        let ends = path.match_indices(['.', '[']).map(|(at, _)| at).rev();
        let (symbol, mut rest) = ends
            .map(|end| (self.get(&path[..end]), &path[end..]))
            .find_map(|(symbol, rest)| Some((symbol?, rest)))?;

        let mut place = Place {
            model: types.model(symbol.info.type_name()).ok()?,
            offset: symbol.info.index_offset().as_u32(),
            bit: None,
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
    offset: u32,
    /// The bit inside the byte at `offset`.
    bit: Option<u32>,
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

fn entry(
    types: &AdsTypeSet,
    name: &str,
    model: &TypeModel,
    offset: u32,
    bit: Option<u32>,
) -> Result<AdsSymbolEntry> {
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
            field_flags.contains(AdsTypeFlags::CONTAINS_ONLINE_CHANGE_PTR_REF),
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
            (IndexGroup::PLC_DATA_BITS, offset + bit)
        }
        None => (IndexGroup::PLC_DATA_BYTES, offset),
    };

    let texts = [
        target.encode(name)?,
        target.encode(&model.name)?,
        Vec::new(), // Comment
    ];
    let mut bytes = vec![0; 4]; // The length is added at the end
    for number in [
        index_group.as_u32(),
        index_offset,
        model.size,
        model.field_type_id.into(),
    ] {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend(flags.to_bytes());
    bytes.extend([0; 2]);
    for text in &texts {
        bytes.extend(count(text.len())?);
    }
    for text in texts {
        bytes.extend(text);
        bytes.push(0);
    }
    bytes.extend(types.guid_of(&model.name)?.as_bytes());
    if !extended.is_empty() {
        bytes.extend(extended.to_bytes());
    }
    bytes.resize(bytes.len().next_multiple_of(8), 0);

    let bytes = with_length(bytes)?;
    let (info, _) = AdsSymbolInfo::try_from_slice(&bytes)?;
    Ok(AdsSymbolEntry { info, bytes })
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

        let bytes = symbols.to_vec();
        let sent: Vec<_> = AdsSymbolInfoIterator::new(&bytes)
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
