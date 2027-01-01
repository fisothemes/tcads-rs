//! Reads the XML of a `.tmc` file. What the entries mean for the sets is in `loader`.

use super::super::Guid;
use super::super::ads_type::builtin::array_name;
use crate::IndexGroup;
use crate::ads::error::AdsTmcError;
use roxmltree::{Document, Node};
use std::collections::BTreeMap;

type Result<T = ()> = std::result::Result<T, AdsTmcError>;

/// How many pointers can be inside each other. A broken file could ask for billions.
const MAX_POINTERS: u32 = 32;

#[derive(Debug, Clone)]
pub(super) struct File {
    pub types: Vec<Type>,
    pub modules: Vec<Module>,
}

/// A program for the real-time system, such as a PLC project.
#[derive(Debug, Clone)]
pub(super) struct Module {
    pub is_plc: bool,
    pub platform: String,
    pub areas: Vec<Area>,
}

#[derive(Debug, Clone)]
pub(super) struct Area {
    pub kind: String,
    /// The index group for everything but a `BIT`. `None` if the area is not known.
    pub group: Option<IndexGroup>,
    pub variables: Vec<Variable>,
}

#[derive(Debug, Clone)]
pub(super) struct Variable {
    pub name: String,
    pub ty: TypeRef,
    pub comment: String,
    pub properties: Properties,
    pub bit_offset: u64,
}

#[derive(Debug, Clone)]
pub(super) struct Type {
    /// With the namespace, as the PLC spells it.
    pub name: String,
    pub guid: Option<Guid>,
    pub comment: String,
    pub properties: Properties,
    pub size: Option<Size>,
    /// TwinCAT does not say what it is made of.
    pub is_built_in: bool,
    /// What an alias or enum is made of.
    pub base: Option<TypeRef>,
    pub extends: Option<TypeRef>,
    pub implements: Vec<TypeRef>,
    pub values: Vec<Value>,
    pub fields: Vec<Field>,
    /// Only those that a client can call.
    pub methods: Vec<Method>,
}

#[derive(Debug, Clone)]
pub(super) struct Value {
    pub name: String,
    pub value: i128,
    pub comment: String,
    pub properties: Properties,
}

#[derive(Debug, Clone)]
pub(super) struct Field {
    pub name: String,
    pub ty: TypeRef,
    pub comment: String,
    pub properties: Properties,
    pub place: Place,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Place {
    /// Without a number, it goes where TwinCAT usually places it.
    At(Option<Size>),
    Static,
    Property,
}

#[derive(Debug, Clone)]
pub(super) struct Method {
    pub name: String,
    pub number: Option<u32>,
    pub comment: String,
    pub properties: Properties,
    pub params: Vec<Param>,
    pub returns: Option<TypeRef>,
}

#[derive(Debug, Clone)]
pub(super) struct Param {
    pub name: String,
    pub ty: TypeRef,
    pub comment: String,
    pub properties: Properties,
    pub rpc_direction: Option<String>,
    pub length_is: Option<String>,
}

/// Names and values of pragmas and of TwinCAT's own notes.
#[derive(Debug, Clone, Default)]
pub(super) struct Properties(pub Vec<(String, String)>);

impl Properties {
    pub fn get(&self, name: &str) -> Option<&str> {
        let mut properties = self.0.iter();
        let (_, value) = properties.find(|(known, _)| known == name)?;
        Some(value)
    }
}

/// A number of bits, for PLCs with 4-byte and with 8-byte pointers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Size {
    x86: u32,
    x64: u32,
}

impl Size {
    pub fn bits(&self, pointer_size: u8) -> u32 {
        if pointer_size == 8 {
            self.x64
        } else {
            self.x86
        }
    }

    pub fn bytes(&self, pointer_size: u8) -> u32 {
        self.bits(pointer_size).div_ceil(8)
    }
}

/// Where a type is used, such as `ARRAY [0..3] OF POINTER TO ST_Motor`.
#[derive(Debug, Clone)]
pub(super) struct TypeRef {
    /// The arrays and pointers, from the outside to the inside.
    pub layers: Vec<Layer>,
    /// The type at the end, such as `ST_Motor`.
    pub name: String,
    pub size: Option<Size>,
    pub guid: Option<Guid>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Layer {
    Pointer,
    Reference,
    /// First and last index of each dimension.
    Array(Vec<(i64, i64)>),
}

impl TypeRef {
    /// How many of the type at the end there are. `None` if they are behind a pointer.
    pub fn element_count(&self) -> Option<u32> {
        self.layers.iter().try_fold(1_u32, |count, layer| {
            let Layer::Array(bounds) = layer else {
                return None;
            };
            bounds.iter().try_fold(count, |count, (low, high)| {
                let length = u32::try_from(high - low + 1).ok()?;
                count.checked_mul(length).filter(|count| *count > 0)
            })
        })
    }
}

/// Puts `layers` around a type.
pub(super) fn wrap(layers: &[Layer], name: &str) -> String {
    let mut name = name.to_string();
    for layer in layers.iter().rev() {
        name = match layer {
            Layer::Pointer => format!("POINTER TO {name}"),
            Layer::Reference => format!("REFERENCE TO {name}"),
            Layer::Array(bounds) => array_name(bounds.iter().copied(), &name),
        };
    }
    name
}

impl File {
    pub fn parse(text: &str) -> Result<Self> {
        let document = Document::parse(text).map_err(|error| AdsTmcError::InvalidXml {
            reason: error.to_string(),
        })?;
        let root = document.root_element();
        if !root.has_tag_name("TcModuleClass") {
            return Err(invalid(root, "this is not a `.tmc` file"));
        }

        let types = children(root, "DataTypes").flat_map(|list| children(list, "DataType"));
        let modules = children(root, "Modules").flat_map(|list| children(list, "Module"));
        Ok(Self {
            types: types.map(read_type).collect::<Result<_>>()?,
            modules: modules.map(read_module).collect::<Result<_>>()?,
        })
    }
}

fn read_module(node: Node<'_, '_>) -> Result<Module> {
    let areas = children(node, "DataAreas").flat_map(|list| children(list, "DataArea"));
    Ok(Module {
        is_plc: node.attribute("TcSmClass") == Some("TComPlcObjDef"),
        platform: node.attribute("TargetPlatform").unwrap_or_default().into(),
        areas: areas
            .filter_map(|area| read_area(area).transpose())
            .collect::<Result<_>>()?,
    })
}

/// `None` if TwinCAT does not show the variables of the area.
fn read_area(node: Node<'_, '_>) -> Result<Option<Area>> {
    let number = child(node, "AreaNo")?;
    if number.attribute("CreateSymbols") == Some("false") {
        return Ok(None);
    }
    let kind = number.attribute("AreaType").unwrap_or_default();
    Ok(Some(Area {
        kind: kind.into(),
        group: match kind {
            "Internal" => Some(IndexGroup::PLC_DATA_BYTES),
            "MArea" => Some(IndexGroup::PLC_MEMORY_BYTES),
            "RetainSrc" => Some(IndexGroup::PLC_RETAIN_BYTES),
            "InputDst" => Some(IndexGroup::IO_IMAGE_INPUT_BYTES),
            "OutputSrc" => Some(IndexGroup::IO_IMAGE_OUTPUT_BYTES),
            _ => None,
        },
        variables: children(node, "Symbol")
            .map(|node| {
                Ok(Variable {
                    name: text(node, "Name")?,
                    ty: read_ref(node, "BaseType")?,
                    comment: optional_text(node, "Comment"),
                    properties: properties(node),
                    bit_offset: number_in(child(node, "BitOffs")?)?,
                })
            })
            .collect::<Result<_>>()?,
    }))
}

fn read_type(node: Node<'_, '_>) -> Result<Type> {
    let name = child(node, "Name")?;
    let is_built_in = find(node, "BaseType").is_some_and(|base| own_text(base).is_empty());
    // The size next to an alias or enum is that of its base, but a struct can be larger than its base
    let base = find(node, "BaseType").map(|_| read_ref(node, "BaseType"));
    let extends = find(node, "ExtendsType").map(|node| read_name(node, None, &[]));
    let mut fields = Vec::new();
    for item in node.children() {
        let is_property = item.has_tag_name("PropertyItem");
        if is_property || item.has_tag_name("SubItem") {
            fields.push(read_field(item, is_property)?);
        }
    }
    Ok(Type {
        name: full_name(name),
        guid: guid(name),
        comment: optional_text(node, "Comment"),
        properties: properties(node),
        size: read_size(node, "BitSize")?,
        is_built_in,
        base: base.transpose()?.filter(|base| !base.name.is_empty()),
        extends: extends.transpose()?,
        implements: children(node, "Implements")
            .map(|node| read_name(node, None, &[]))
            .collect::<Result<_>>()?,
        values: children(node, "EnumInfo")
            .map(read_value)
            .collect::<Result<_>>()?,
        fields,
        methods: children(node, "Method")
            .filter(|node| find(*node, "Name").is_some_and(|name| name.has_attribute("RpcEnable")))
            .map(read_method)
            .collect::<Result<_>>()?,
    })
}

fn read_value(node: Node<'_, '_>) -> Result<Value> {
    Ok(Value {
        name: text(node, "Text")?,
        value: number_in(child(node, "Enum")?)?,
        comment: optional_text(node, "Comment"),
        properties: properties(node),
    })
}

fn read_field(node: Node<'_, '_>, is_property: bool) -> Result<Field> {
    let name = child(node, "Name")?;
    Ok(Field {
        name: own_text(name).into(),
        ty: read_ref(node, "Type")?,
        comment: optional_text(node, "Comment"),
        properties: properties(node),
        place: if is_property {
            Place::Property
        } else if name.attribute("Static") == Some("true") {
            Place::Static
        } else {
            Place::At(read_size(node, "BitOffs")?)
        },
    })
}

fn read_method(node: Node<'_, '_>) -> Result<Method> {
    let name = child(node, "Name")?;
    let number = name.attribute("VTableIndex");
    let params = children(node, "Parameter").map(|node| {
        let ty = child(node, "Type")?;
        Ok(Param {
            name: text(node, "Name")?,
            ty: read_ref(node, "Type")?,
            comment: optional_text(node, "Comment"),
            properties: properties(node),
            rpc_direction: ty.attribute("RpcDirection").map(String::from),
            length_is: ty.attribute("RpcLengthIs").map(String::from),
        })
    });
    Ok(Method {
        name: own_text(name).into(),
        number: number.map(|number| parse(name, number)).transpose()?,
        comment: optional_text(node, "Comment"),
        properties: properties(node),
        params: params.collect::<Result<_>>()?,
        returns: find(node, "ReturnType")
            .map(|_| read_ref(node, "ReturnType"))
            .transpose()?,
    })
}

/// Reads the type in the child `tag`. The arrays are next to it.
fn read_ref(node: Node<'_, '_>, tag: &str) -> Result<TypeRef> {
    let arrays: Vec<_> = children(node, "ArrayInfo").collect();
    read_name(child(node, tag)?, read_size(node, "BitSize")?, &arrays)
}

fn read_name(node: Node<'_, '_>, size: Option<Size>, arrays: &[Node<'_, '_>]) -> Result<TypeRef> {
    // An array of arrays has several levels, and each level has its dimensions
    let mut levels = BTreeMap::<u32, (Node<'_, '_>, Vec<(i64, i64)>)>::new();
    for array in arrays {
        let level = match array.attribute("Level") {
            Some(level) => parse(*array, level)?,
            None => 0,
        };
        let low: i32 = number_in(child(*array, "LBound")?)?;
        let count: u32 = number_in(child(*array, "Elements")?)?;
        let bounds = (i64::from(low), i64::from(low) + i64::from(count) - 1);
        let (_, dimensions) = levels.entry(level).or_insert((*array, Vec::new()));
        dimensions.push(bounds);
    }
    let mut layers = Vec::new();
    for (array, dimensions) in levels.into_values() {
        pointers(array, &mut layers)?;
        layers.push(Layer::Array(dimensions));
    }
    pointers(node, &mut layers)?;
    Ok(TypeRef {
        layers,
        name: full_name(node),
        size,
        guid: guid(node),
    })
}

fn pointers(node: Node<'_, '_>, layers: &mut Vec<Layer>) -> Result {
    if node.attribute("ReferenceTo") == Some("true") {
        layers.push(Layer::Reference);
    }
    let count = match node.attribute("PointerTo") {
        None | Some("false") => 0,
        Some("true") => 1,
        Some(count) => parse(node, count)?,
    };
    if count > MAX_POINTERS {
        return Err(invalid(
            node,
            "there are too many pointers inside each other",
        ));
    }
    layers.extend((0..count).map(|_| Layer::Pointer));
    Ok(())
}

fn full_name(node: Node<'_, '_>) -> String {
    let name = own_text(node);
    match node.attribute("Namespace") {
        Some(namespace) if !namespace.is_empty() => format!("{namespace}.{name}"),
        _ => name.into(),
    }
}

fn guid(node: Node<'_, '_>) -> Option<Guid> {
    let text = node.attribute("GUID")?;
    let text = text.trim_start_matches('{').trim_end_matches('}');
    // A PLC sends the first three parts in little-endian
    Some(text.parse::<Guid>().ok()?.swap_fields())
}

fn properties(node: Node<'_, '_>) -> Properties {
    let list = children(node, "Properties").flat_map(|list| children(list, "Property"));
    Properties(
        list.map(|node| (optional_text(node, "Name"), optional_text(node, "Value")))
            .collect(),
    )
}

fn read_size(node: Node<'_, '_>, tag: &str) -> Result<Option<Size>> {
    let Some(size) = find(node, tag) else {
        return Ok(None);
    };
    let x86 = number_in(size)?;
    let x64 = match size.attribute("X64") {
        Some(number) => parse(size, number)?,
        None => x86,
    };
    Ok(Some(Size { x86, x64 }))
}

// XML

fn children<'a, 'i>(node: Node<'a, 'i>, tag: &str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |node| node.has_tag_name(tag))
}

fn find<'a, 'i>(node: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    children(node, tag).next()
}

fn child<'a, 'i>(node: Node<'a, 'i>, tag: &str) -> Result<Node<'a, 'i>> {
    find(node, tag).ok_or_else(|| invalid(node, &format!("there is no `{tag}`")))
}

fn own_text<'a>(node: Node<'a, '_>) -> &'a str {
    node.text().unwrap_or_default()
}

fn text(node: Node<'_, '_>, tag: &str) -> Result<String> {
    child(node, tag).map(|node| own_text(node).into())
}

fn optional_text(node: Node<'_, '_>, tag: &str) -> String {
    find(node, tag).map(own_text).unwrap_or_default().into()
}

fn number_in<T: TryFrom<i128>>(node: Node<'_, '_>) -> Result<T> {
    parse(node, own_text(node))
}

/// Reads a number, which can also be hexadecimal, such as `#x1F`.
fn parse<T: TryFrom<i128>>(node: Node<'_, '_>, text: &str) -> Result<T> {
    let text = text.trim();
    let number = match text.strip_prefix("#x") {
        Some(digits) => i128::from_str_radix(digits, 16),
        None => text.parse(),
    };
    let number = number.ok().and_then(|number| T::try_from(number).ok());
    number.ok_or_else(|| invalid(node, &format!("`{text}` is not a possible number")))
}

fn invalid(node: Node<'_, '_>, reason: &str) -> AdsTmcError {
    let position = node.document().text_pos_at(node.range().start);
    AdsTmcError::InvalidEntry {
        line: position.row,
        reason: reason.into(),
    }
}
