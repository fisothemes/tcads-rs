use super::super::{AdsTypeFlags, AdsTypeId, AdsTypeSet, Guid};
use super::model::{
    Attribute, FieldModel, GuidSource, MethodModel, ParamModel, TypeModel, ValueModel,
};
use super::{AdsMethods, AdsType, AdsTypeTarget, Result, guid_rules};
use crate::ads::error::AdsDescribeError;

/// The flags that a struct takes over from its fields.
const PASSED_ON: AdsTypeFlags = AdsTypeFlags::TCOM_INTERFACE_PTR
    .union(AdsTypeFlags::PLC_POINTER_TYPE)
    .union(AdsTypeFlags::CONTAINS_ONLINE_CHANGE_PTR_REF);

/// Describes one PLC type, as [`Formatter`](std::fmt::Formatter) does for a value.
///
/// You get one in [`AdsType::describe`] and in [`AdsTypeSet::add_with`]. Call `comment` and `guid` first
/// if you need them, and then one of the other methods, which says what the type is.
///
/// # Example
///
/// ```
/// use tcads_core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};
///
/// fn main() -> Result<(), AdsDescribeError> {
///     let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
///
///     let motor = types.add_with("ST_Motor", |f| {
///         f.comment("A motor of the conveyor");
///         f.structure()
///             .field::<bool>("bRunning")
///             .field::<f64>("fSpeed")
///             .finish()
///     })?;
///
///     assert_eq!(motor.size(), 16); // TwinCAT leaves 7 bytes free, so that the LREAL is aligned
///     Ok(())
/// }
/// ```
pub struct AdsTypeFormatter<'a> {
    set: &'a mut AdsTypeSet,
    name: String,
    comment: String,
    guid: Option<Guid>,
}

impl<'a> AdsTypeFormatter<'a> {
    pub(crate) fn new(set: &'a mut AdsTypeSet, name: &str) -> Self {
        Self {
            set,
            name: name.into(),
            comment: String::new(),
            guid: None,
        }
    }

    /// The PLC that the type is for.
    pub fn target(&self) -> AdsTypeTarget {
        self.set.target()
    }

    /// Sets the comment of the type.
    pub fn comment(&mut self, comment: &str) -> &mut Self {
        self.comment = comment.into();
        self
    }

    /// Sets the GUID of the type, for example to the one that a real PLC uses.
    ///
    /// Without this, the type gets a GUID that is made from its content. It stays the same until the
    /// type changes.
    ///
    /// The bytes are sent as they are. A GUID that you parse from text needs
    /// [`swap_fields`](Guid::swap_fields), because TwinCAT stores the first three parts in
    /// little-endian.
    pub fn guid(&mut self, guid: Guid) -> &mut Self {
        self.guid = Some(guid);
        self
    }

    fn model(&self, size: u32, align: u32, type_id: AdsTypeId) -> TypeModel {
        let mut model = TypeModel::new(&self.name, size, align, type_id);
        model.comment = self.comment.clone();
        if let Some(guid) = &self.guid {
            model.guid = GuidSource::Fixed(guid.clone());
        }
        model
    }

    /// A type that is built into TwinCAT.
    pub(super) fn built_in(
        &mut self,
        guid: u8,
        size: u32,
        type_id: AdsTypeId,
        change: impl FnOnce(&mut TypeModel),
    ) -> Result {
        let mut model = self.model(size, size, type_id);
        model.guid = GuidSource::Fixed(guid_rules::built_in(guid));
        change(&mut model);
        self.set.put(model)
    }

    pub(super) fn needs_4026(&self) -> Result {
        if self.target().is_4026() {
            return Ok(());
        }
        Err(invalid(&self.name, "it needs TwinCAT 3.1.4026"))
    }

    /// A `STRING` with space for `length` bytes.
    pub fn string(&mut self, length: u32) -> Result {
        let size = length.checked_add(1).ok_or_else(|| self.too_large())?;
        let mut model = self.model(size, 1, AdsTypeId::String);
        model.guid = GuidSource::Fixed(guid_rules::string(length));
        self.set.put(model)
    }

    /// A `WSTRING` with space for `length` characters of 2 bytes.
    pub fn wide_string(&mut self, length: u32) -> Result {
        let size = length
            .checked_add(1)
            .and_then(|characters| characters.checked_mul(2))
            .ok_or_else(|| self.too_large())?;
        let mut model = self.model(size, 2, AdsTypeId::WString);
        model.guid = GuidSource::Fixed(guid_rules::wide_string(length));
        self.set.put(model)
    }

    /// An array of `T`. Each dimension has its first index and its length, so `[(1, 3)]` is
    /// `ARRAY [1..3]`.
    pub fn array<T: AdsType>(&mut self, dimensions: &[(i32, u32)]) -> Result {
        let item = self.set.need::<T>()?;
        self.array_of(item, dimensions)
    }

    pub(crate) fn array_of(&mut self, item: TypeModel, dimensions: &[(i32, u32)]) -> Result {
        if item.is_bit() {
            return Err(invalid(
                &self.name,
                "an array cannot have elements of 1 bit",
            ));
        }
        if dimensions.is_empty() || dimensions.iter().any(|(_, length)| *length == 0) {
            return Err(invalid(&self.name, "the array has no elements"));
        }
        let size = dimensions
            .iter()
            .try_fold(item.size, |size, (_, length)| size.checked_mul(*length))
            .ok_or_else(|| self.too_large())?;

        let mut model = self.model(size, item.align, item.field_type_id);
        model.dimensions = dimensions.into();
        model.contains = if item.is_indirect {
            item.field_flags & AdsTypeFlags::PLC_POINTER_TYPE
        } else {
            item.contains
        };
        model.type_name = item.name;
        self.set.put(model)
    }

    /// A `POINTER TO` type. `T` can contain this pointer, as in a linked list.
    pub fn pointer<T: AdsType>(&mut self) -> Result {
        self.indirect_to::<T>(false)
    }

    /// A `REFERENCE TO` type. `T` can contain this reference.
    pub fn reference<T: AdsType>(&mut self) -> Result {
        self.indirect_to::<T>(true)
    }

    fn indirect_to<T: AdsType>(&mut self, is_reference: bool) -> Result {
        let name = T::name(&self.target());
        // First without the number type of the target, because the target may need this pointer
        self.indirect(&name, AdsTypeId::BigType, is_reference)?;
        let type_id = match self.set.find::<T>()? {
            Some(target) => target.field_type_id,
            None => AdsTypeId::BigType, // Only a struct or function block can still be open here
        };
        self.indirect(&name, type_id, is_reference)
    }

    pub(crate) fn indirect(
        &mut self,
        target: &str,
        target_id: AdsTypeId,
        is_reference: bool,
    ) -> Result {
        let size = self.target().pointer_size().into();
        let mut model = self.model(size, size, AdsTypeId::BigType);
        model.guid = if is_reference {
            GuidSource::Reference(target.into())
        } else {
            GuidSource::Pointer(target.into())
        };
        model.type_name = target.into();
        model.field_type_id = target_id;
        model.is_indirect = true;
        model.field_flags = indirect_field_flags(self.target(), is_reference);
        if self.target().is_4026() {
            model.flags = AdsTypeFlags::PLC_POINTER_TYPE;
        }
        self.set.put(model)
    }

    /// Another name for `T`.
    pub fn alias<T: AdsType>(&mut self) -> Result {
        let base = self.set.need::<T>()?;
        let mut model = self.model(base.size, base.align, base.type_id);
        model.flags = base.flags;
        if base.is_indirect {
            model.flags |= AdsTypeFlags::IGNORE_PERSIST;
        }
        model.field_flags = base.field_flags;
        model.contains = base.contains;
        // TwinCAT repeats the dimensions of an array, and names any other type
        model.type_name = if base.dimensions.is_empty() {
            base.name
        } else {
            base.type_name
        };
        model.dimensions = base.dimensions;
        self.set.put(model)
    }

    /// A type that has only some of the values of the integer type `T`, such as `INT (0..100)`.
    pub fn sub_range<T: AdsType>(&mut self, low: i128, high: i128) -> Result {
        let base = self.set.need::<T>()?;
        let range = integer_range(&base)
            .ok_or_else(|| invalid(&self.name, "only an integer type can have a range"))?;
        if low > high || !range.contains(&low) || !range.contains(&high) {
            return Err(invalid(&self.name, "the range does not fit in the type"));
        }
        let mut model = self.model(base.size, base.align, base.type_id);
        model.type_name = base.name;
        model.attributes = vec![
            ("LowerBorder".into(), low.to_string()),
            ("UpperBorder".into(), high.to_string()),
        ];
        self.set.put(model)
    }

    /// An interface that is written in the PLC. A variable of this type is a pointer to a function
    /// block.
    ///
    /// The methods of the interface are missing, because a PLC does not send them either.
    pub fn interface(&mut self) -> Result {
        let size = self.target().pointer_size().into();
        let mut model = self.model(size, size, AdsTypeId::BigType);
        model.field_flags = AdsTypeFlags::METHOD_DEREF | AdsTypeFlags::IGNORE_PERSIST;
        if self.target().is_4026() {
            let attribute = ("TcPlcInterfaceType".into(), String::new());
            model.attributes.push(attribute);
        }
        self.set.put(model)
    }

    /// A TcCOM interface, such as `ITcUnknown`. Its GUID is the same on every computer.
    ///
    /// The order of the bytes is explained at [`guid`](Self::guid).
    pub fn tcom_interface(&mut self, guid: Guid) -> Result {
        self.guid(guid);
        let size = self.target().pointer_size().into();
        let mut model = self.model(size, size, AdsTypeId::BigType);
        model.field_flags = AdsTypeFlags::METHOD_DEREF
            | AdsTypeFlags::TCOM_INTERFACE_PTR
            | AdsTypeFlags::IGNORE_PERSIST;
        if self.target().is_4026() {
            model.flags = AdsTypeFlags::PLC_POINTER_TYPE;
            model.field_flags |= AdsTypeFlags::PLC_POINTER_TYPE;
        }
        self.set.put(model)
    }

    /// An enum that is stored as the integer type `T`.
    pub fn enumeration<T: AdsType>(&mut self) -> AdsEnumFormatter<'_> {
        let base = self.set.need::<T>();
        AdsEnumFormatter {
            model: self.model(0, 1, AdsTypeId::BigType),
            set: self.set,
            base,
        }
    }

    /// A struct. Its fields are placed as TwinCAT does it.
    pub fn structure(&mut self) -> AdsStructFormatter<'_> {
        self.fields(false)
    }

    /// A union. All of its fields start at the same place.
    pub fn union(&mut self) -> AdsStructFormatter<'_> {
        self.fields(true)
    }

    /// A function block. It starts with a pointer that TwinCAT needs, followed by its variables.
    pub fn function_block(&mut self) -> AdsStructFormatter<'_> {
        let pointer_size = self.target().pointer_size();
        let is_4026 = self.target().is_4026();
        let mut block = self.fields(false);
        block.bits = u64::from(pointer_size) * 8;
        block.model.align = pointer_size.into();
        if is_4026 {
            block = block.attribute("PouType", "FunctionBlock");
        }
        block
    }

    fn fields(&mut self, is_union: bool) -> AdsStructFormatter<'_> {
        AdsStructFormatter {
            model: self.model(0, 1, AdsTypeId::BigType),
            set: self.set,
            is_union,
            pack: 8,
            bits: 0,
            has_content: false,
            size: None,
            error: None,
        }
    }

    fn too_large(&self) -> AdsDescribeError {
        invalid(&self.name, "it has more than 4 GiB")
    }
}

/// The flags of a field that is a pointer or reference.
pub(crate) fn indirect_field_flags(target: AdsTypeTarget, is_reference: bool) -> AdsTypeFlags {
    let mut flags = AdsTypeFlags::IGNORE_PERSIST;
    flags.set(AdsTypeFlags::REFERENCE_TO, is_reference);
    if target.is_4026() {
        flags |= AdsTypeFlags::PLC_POINTER_TYPE | AdsTypeFlags::CONTAINS_ONLINE_CHANGE_PTR_REF;
    }
    flags
}

pub(crate) fn invalid(name: &str, reason: &str) -> AdsDescribeError {
    AdsDescribeError::InvalidType {
        name: name.into(),
        reason: reason.into(),
    }
}

fn already_used(name: &str) -> AdsDescribeError {
    AdsDescribeError::NameAlreadyUsed { name: name.into() }
}

/// The values of an integer type. `None` for any other type.
fn integer_range(model: &TypeModel) -> Option<std::ops::RangeInclusive<i128>> {
    let is_signed = match model.type_id {
        AdsTypeId::Int8 | AdsTypeId::Int16 | AdsTypeId::Int32 | AdsTypeId::Int64 => true,
        AdsTypeId::UInt8 | AdsTypeId::UInt16 | AdsTypeId::UInt32 | AdsTypeId::UInt64 => false,
        _ => return None,
    };
    if !model.dimensions.is_empty() {
        return None;
    }
    let bits = model.size * 8;
    Some(if is_signed {
        -(1 << (bits - 1))..=(1 << (bits - 1)) - 1
    } else {
        0..=(1 << bits) - 1
    })
}

/// Collects the values of an enum. Made by [`AdsTypeFormatter::enumeration`].
#[must_use = "call `finish` at the end"]
pub struct AdsEnumFormatter<'a> {
    set: &'a mut AdsTypeSet,
    model: TypeModel,
    base: Result<TypeModel>,
}

impl AdsEnumFormatter<'_> {
    /// Adds a value.
    pub fn value(self, name: &str, value: impl Into<i128>) -> Self {
        self.value_with(name, value, |options| options)
    }

    /// Adds a value with a comment or attributes. A PLC with TwinCAT 3.1.4024 does not send them.
    pub fn value_with(
        mut self,
        name: &str,
        value: impl Into<i128>,
        options: impl FnOnce(AdsValueOptions) -> AdsValueOptions,
    ) -> Self {
        let options = options(AdsValueOptions::default());
        self.model.values.push(ValueModel {
            name: name.into(),
            value: value.into(),
            comment: options.comment,
            attributes: options.attributes,
        });
        self
    }

    /// Adds an attribute to the enum, such as `qualified_only`.
    pub fn attribute(mut self, name: &str, value: &str) -> Self {
        self.model.attributes.push((name.into(), value.into()));
        self
    }

    /// Ends the description. Everything that went wrong before is returned here.
    pub fn finish(self) -> Result {
        let (base, mut model) = (self.base?, self.model);
        let range = integer_range(&base)
            .ok_or_else(|| invalid(&model.name, "an enum needs an integer type"))?;
        if model.values.is_empty() {
            return Err(invalid(&model.name, "the enum has no values"));
        }
        for (i, value) in model.values.iter().enumerate() {
            if !range.contains(&value.value) {
                let reason = format!("{} does not fit in {}", value.name, base.name);
                return Err(invalid(&model.name, &reason));
            }
            let mut before = model.values[..i].iter();
            if before.any(|other| other.name.eq_ignore_ascii_case(&value.name)) {
                return Err(already_used(&value.name));
            }
        }
        model.size = base.size;
        model.align = base.align;
        model.type_id = base.type_id;
        model.field_type_id = base.type_id;
        model.type_name = base.name;
        self.set.put(model)
    }
}

/// What you can say about a value of an enum.
#[derive(Debug, Default)]
pub struct AdsValueOptions {
    comment: String,
    attributes: Vec<Attribute>,
}

impl AdsValueOptions {
    /// Sets the comment.
    pub fn comment(mut self, comment: &str) -> Self {
        self.comment = comment.into();
        self
    }

    /// Adds an attribute.
    pub fn attribute(mut self, name: &str, value: &str) -> Self {
        self.attributes.push((name.into(), value.into()));
        self
    }
}

/// Collects the fields of a struct, union or function block.
///
/// If something goes wrong, the first error is kept until [`finish`](Self::finish), so you need only
/// one `?`.
#[must_use = "call `finish` at the end"]
pub struct AdsStructFormatter<'a> {
    set: &'a mut AdsTypeSet,
    model: TypeModel,
    is_union: bool,
    pack: u32,
    /// Where the next field can start.
    bits: u64,
    /// There is already something that `pack` or `extends` would move.
    has_content: bool,
    size: Option<u32>,
    error: Option<AdsDescribeError>,
}

impl AdsStructFormatter<'_> {
    /// Sets the largest alignment of a field, like the attribute `pack_mode`: 0, 1, 2, 4 or 8 bytes.
    /// TwinCAT uses 8 without it. Call this before you add fields.
    pub fn pack(mut self, bytes: u32) -> Self {
        if ![0, 1, 2, 4, 8].contains(&bytes) {
            self.fail(invalid(
                &self.model.name,
                "the pack mode is not 0, 1, 2, 4 or 8",
            ));
        }
        if self.has_content {
            self.fail(invalid(
                &self.model.name,
                "`pack` has to come before the fields",
            ));
        }
        self.pack = bytes.max(1);
        self.attribute("pack_mode", &bytes.to_string())
    }

    /// Sets the size in bytes, if the type has free space at its end that does not follow from its
    /// fields.
    pub fn size(mut self, bytes: u32) -> Self {
        self.size = Some(bytes);
        self
    }

    /// Adds an attribute to the type.
    pub fn attribute(mut self, name: &str, value: &str) -> Self {
        self.model.attributes.push((name.into(), value.into()));
        self
    }

    /// Adds a field of the type `T`.
    pub fn field<T: AdsType>(self, name: &str) -> Self {
        self.field_with::<T>(name, |options| options)
    }

    /// Adds a field with options, such as a comment.
    pub fn field_with<T: AdsType>(
        mut self,
        name: &str,
        options: impl FnOnce(AdsFieldOptions) -> AdsFieldOptions,
    ) -> Self {
        let field = self.set.need::<T>();
        self.push(name, field, options(AdsFieldOptions::default()));
        self
    }

    /// Adds a field whose type you know by its PLC name, such as `WORD`, `POINTER TO INT` or
    /// `ARRAY [1..3] OF ST_Motor`.
    ///
    /// The names of your own types have to be in the set already.
    pub fn field_named(self, name: &str, type_name: &str) -> Self {
        self.field_named_with(name, type_name, |options| options)
    }

    /// Like [`field_named`](Self::field_named), with options.
    pub fn field_named_with(
        mut self,
        name: &str,
        type_name: &str,
        options: impl FnOnce(AdsFieldOptions) -> AdsFieldOptions,
    ) -> Self {
        let field = self.set.named(type_name);
        self.push(name, field, options(AdsFieldOptions::default()));
        self
    }

    /// Leaves space for a `T` that a client does not see, like a variable with the attribute `hide`.
    pub fn hidden<T: AdsType>(mut self) -> Self {
        match self.set.need::<T>() {
            Ok(field) => {
                if let Err(error) = self.place(&field, None) {
                    self.fail(error);
                }
            }
            Err(error) => self.fail(error),
        }
        self
    }

    /// Starts with the fields of `T`, like `EXTENDS`. Call this before you add fields.
    pub fn extends<T: AdsType>(mut self) -> Self {
        let base = match self.set.need::<T>() {
            Ok(base) => base,
            Err(error) => {
                self.fail(error);
                return self;
            }
        };
        if self.has_content || self.is_union {
            self.fail(invalid(
                &self.model.name,
                "`extends` has to come first, and a union does not have it",
            ));
        }
        self.has_content = true;
        self.bits = u64::from(base.size) * 8;
        self.model.align = self.model.align.max(base.align);
        self.model.contains |= base.contains;
        self.model.fields = base.fields;
        if self.set.target().is_4026() {
            self = self.attribute("TcExtends", &base.name);
        }
        self
    }

    /// Adds the interface `T` to a function block, like `IMPLEMENTS`. It needs the space of one
    /// pointer. Call this before you add fields.
    pub fn implements<T: AdsType>(self) -> Self {
        let name = T::name(&self.set.target());
        self.hidden::<T>().attribute("TcImplements", &name)
    }

    /// Adds the methods of a function block that a client can call.
    pub fn methods<T: AdsMethods>(mut self) -> Self {
        let mut formatter = AdsMethodsFormatter {
            set: self.set,
            methods: &mut self.model.methods,
            error: &mut self.error,
        };
        T::describe_methods(&mut formatter);
        self
    }

    /// Ends the description. Everything that went wrong before is returned here.
    pub fn finish(self) -> Result {
        if let Some(error) = self.error {
            return Err(error);
        }
        let mut model = self.model;
        let size = self
            .bits
            .div_ceil(8)
            .next_multiple_of(u64::from(model.align));
        let size =
            u32::try_from(size).map_err(|_| invalid(&model.name, "it has more than 4 GiB"))?;
        model.size = self.size.unwrap_or(size);
        if model.size < size {
            let reason = format!("its fields need {size} bytes");
            return Err(invalid(&model.name, &reason));
        }
        self.set.put(model)
    }

    /// Keeps the first error.
    fn fail(&mut self, error: AdsDescribeError) {
        self.error.get_or_insert(error);
    }

    /// Finds the place of a field. The result is in bits for a `BIT`, otherwise in bytes.
    fn place(&mut self, field: &TypeModel, at: Option<u32>) -> Result<u32> {
        self.has_content = true;
        let start = if self.is_union { 0 } else { self.bits };
        let (at, end) = if field.is_bit() {
            let at = at.map_or(start, u64::from);
            (at, at + 1)
        } else {
            let align = field.align.min(self.pack);
            self.model.align = self.model.align.max(align);
            let at = at.map_or(start.div_ceil(8).next_multiple_of(align.into()), u64::from);
            (at, (at + u64::from(field.size)) * 8)
        };
        self.bits = self.bits.max(end);
        // The largest number means that a field is not stored
        u32::try_from(at)
            .ok()
            .filter(|at| *at != u32::MAX)
            .ok_or_else(|| invalid(&self.model.name, "it has more than 4 GiB"))
    }

    fn push(&mut self, name: &str, field: Result<TypeModel>, options: AdsFieldOptions) {
        if self.error.is_some() {
            return;
        }
        if let Err(error) = self.try_push(name, field, options) {
            self.fail(error);
        }
    }

    fn try_push(
        &mut self,
        name: &str,
        field: Result<TypeModel>,
        options: AdsFieldOptions,
    ) -> Result {
        let field = field?;
        if name.is_empty() {
            return Err(invalid(&self.model.name, "a field has no name"));
        }
        let mut others = self.model.fields.iter();
        if others.any(|other| other.name.eq_ignore_ascii_case(name)) {
            return Err(already_used(name));
        }
        let is_static = options.flags.is_static();
        let offset = if is_static {
            u32::MAX
        } else if options.flags.is_prop_item() {
            0
        } else {
            self.place(&field, options.offset)?
        };
        if !is_static {
            self.model.contains |= field.contains | field.field_flags & PASSED_ON;
        }
        self.model.contains |= options.flags & AdsTypeFlags::PERSISTENT;
        self.model.fields.push(FieldModel {
            name: name.into(),
            type_name: field.name,
            comment: options.comment,
            offset,
            size: field.size,
            type_id: field.field_type_id,
            flags: field.field_flags | options.flags,
            attributes: options.attributes,
        });
        Ok(())
    }
}

/// What you can say about a field.
#[derive(Debug, Default)]
pub struct AdsFieldOptions {
    comment: String,
    attributes: Vec<Attribute>,
    offset: Option<u32>,
    flags: AdsTypeFlags,
}

impl AdsFieldOptions {
    /// Sets the comment.
    pub fn comment(mut self, comment: &str) -> Self {
        self.comment = comment.into();
        self
    }

    /// Adds an attribute.
    pub fn attribute(mut self, name: &str, value: &str) -> Self {
        self.attributes.push((name.into(), value.into()));
        self
    }

    /// Sets where the field starts, in bytes, or in bits for a `BIT`. Without this, the field goes
    /// where TwinCAT would place it.
    pub fn offset(mut self, offset: u32) -> Self {
        self.offset = Some(offset);
        self
    }

    /// The PLC keeps the value when it restarts, like `VAR PERSISTENT`.
    pub fn persistent(self) -> Self {
        self.flag(AdsTypeFlags::PERSISTENT)
    }

    /// The PLC does not keep the value, although the struct is persistent.
    pub fn ignore_persistent(self) -> Self {
        self.flag(AdsTypeFlags::IGNORE_PERSIST)
    }

    /// The PLC sets the value to its start value when it is reset.
    pub fn init_on_reset(self) -> Self {
        self.flag(AdsTypeFlags::INIT_ON_RESET)
    }

    /// All instances share the value, like `VAR_STAT`. It is not stored in the instances.
    pub fn shared(self) -> Self {
        self.flag(AdsTypeFlags::STATIC)
    }

    /// The field is a property of a function block. It is not stored.
    pub fn property(self) -> Self {
        self.flag(AdsTypeFlags::PROP_ITEM)
    }

    fn flag(mut self, flag: AdsTypeFlags) -> Self {
        self.flags |= flag;
        self
    }
}

/// Describes the methods of a function block. You get one in [`AdsMethods::describe_methods`].
pub struct AdsMethodsFormatter<'a> {
    set: &'a mut AdsTypeSet,
    methods: &'a mut Vec<MethodModel>,
    error: &'a mut Option<AdsDescribeError>,
}

impl AdsMethodsFormatter<'_> {
    /// Adds a method. Describe its parameters in the order of the PLC code.
    ///
    /// If something goes wrong, [`AdsStructFormatter::finish`] returns the error.
    pub fn method(&mut self, name: &str) -> AdsMethodFormatter<'_> {
        let mut others = self.methods.iter();
        if others.any(|other| other.name.eq_ignore_ascii_case(name)) {
            self.error.get_or_insert(already_used(name));
        }
        self.methods.push(MethodModel {
            name: name.into(),
            return_type: None,
            params: Vec::new(),
        });
        let last = self.methods.len() - 1;
        AdsMethodFormatter {
            set: self.set,
            method: &mut self.methods[last],
            error: self.error,
        }
    }
}

/// Describes one method.
pub struct AdsMethodFormatter<'a> {
    set: &'a mut AdsTypeSet,
    method: &'a mut MethodModel,
    error: &'a mut Option<AdsDescribeError>,
}

impl AdsMethodFormatter<'_> {
    /// Adds an input.
    pub fn input<T: AdsType>(self, name: &str) -> Self {
        let param = self.set.need::<T>();
        self.param(name, param, false)
    }

    /// Adds an input whose type you know by its PLC name, such as `WORD`.
    pub fn input_named(self, name: &str, type_name: &str) -> Self {
        let param = self.set.named(type_name);
        self.param(name, param, false)
    }

    /// Adds an output, like `VAR_OUTPUT`.
    pub fn output<T: AdsType>(self, name: &str) -> Self {
        let param = self.set.need::<T>();
        self.param(name, param, true)
    }

    /// Adds an output whose type you know by its PLC name.
    pub fn output_named(self, name: &str, type_name: &str) -> Self {
        let param = self.set.named(type_name);
        self.param(name, param, true)
    }

    /// Sets the type of the return value. Without this, the method returns nothing.
    pub fn returns<T: AdsType>(self) -> Self {
        let value = self.set.need::<T>();
        self.return_type(value)
    }

    /// Sets the type of the return value by its PLC name, such as `HRESULT`.
    pub fn returns_named(self, type_name: &str) -> Self {
        let value = self.set.named(type_name);
        self.return_type(value)
    }

    fn return_type(self, value: Result<TypeModel>) -> Self {
        match value {
            Ok(value) => self.method.return_type = Some(value.name),
            Err(error) => {
                self.error.get_or_insert(error);
            }
        }
        self
    }

    fn param(self, name: &str, param: Result<TypeModel>, is_output: bool) -> Self {
        let mut others = self.method.params.iter();
        if others.any(|other| other.name.eq_ignore_ascii_case(name)) {
            self.error.get_or_insert(already_used(name));
        }
        match param {
            Ok(param) => self.method.params.push(ParamModel {
                name: name.into(),
                type_name: param.name,
                is_output,
            }),
            Err(error) => {
                self.error.get_or_insert(error);
            }
        }
        self
    }
}
