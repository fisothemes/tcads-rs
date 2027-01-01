//! Turns the entries of a file into types and variables.

use super::super::ads_type::model::TypeModel;
use super::super::ads_type::{
    AdsFieldOptions, AdsParamOptions, AdsStructFormatter, AdsTypeFormatter, EXTENDS, PASSED_ON,
    integer_range, invalid,
};
use super::super::symbol_set::{describe, fill_up};
use super::super::type_set::key;
use super::super::wire::SHORT;
use super::super::{
    AdsAttribute, AdsStringEncoding, AdsSymbol2Flags, AdsSymbolFlags, AdsSymbolInfo, AdsTypeFlags,
    AdsTypeId, AdsTypeSet, AdsTypeTarget, Guid,
};
use super::file::{
    Field, File, Layer, Method, Param, Place, Properties, Type, TypeRef, Variable, wrap,
};
use crate::IndexGroup;
use crate::ads::error::AdsDescribeError;
use std::collections::{BTreeSet, HashMap, HashSet};

type Result<T = ()> = std::result::Result<T, AdsDescribeError>;

/// How deep types can be inside each other, or how many names in a row an alias can have.
const MAX_DEPTH: usize = 64;

/// What TwinCAT notes about a variable or field, but does not send as an attribute.
const NOT_SENT: [&str; 7] = [
    "ItemType",
    "TcComInterface",
    "TcInitOnReset",
    "TcPersistent",
    "TcVarGlobal",
    "const_non_replaced",
    "no_init",
];

/// Adds the types of files to a set. Call [`AdsTypeSet::write_new`] at the end.
pub(super) struct Loader<'a> {
    types: HashMap<String, &'a Type>,
    /// Some names have a namespace only where the type is described.
    by_guid: HashMap<&'a Guid, &'a Type>,
    /// The sizes of types that are used but described nowhere, as far as the files say.
    unknown_sizes: HashMap<String, u32>,
    target: AdsTypeTarget,
    /// What pointers point to. It comes later, because it can contain the pointer.
    later: Vec<(Vec<Layer>, String)>,
    depth: usize,
}

/// What a type of the file is.
enum Kind {
    Enum,
    Alias,
    SubRange(i128, i128),
    Interface,
    TcomInterface,
    Struct,
}

impl<'a> Loader<'a> {
    /// A type that is in several files is taken from the first.
    pub fn new(files: &[&'a File], target: AdsTypeTarget) -> Self {
        let mut types = HashMap::new();
        let mut by_guid = HashMap::new();
        for ty in files.iter().flat_map(|file| &file.types) {
            types.entry(key(&ty.name)).or_insert(ty);
            if let Some(guid) = &ty.guid {
                by_guid.entry(guid).or_insert(ty);
            }
        }
        let mut unknown_sizes = HashMap::new();
        let used = files.iter().flat_map(|file| {
            let types = file.types.iter().flat_map(references);
            types.chain(variables(file).map(|(_, variable)| &variable.ty))
        });
        for used in used {
            if let (Some(size), Some(count)) = (used.size, used.element_count()) {
                let size = size.bytes(target.pointer_size()) / count;
                unknown_sizes.entry(key(&used.name)).or_insert(size);
            }
        }
        Self {
            types,
            by_guid,
            unknown_sizes,
            target,
            later: Vec::new(),
            depth: 0,
        }
    }

    /// The types that are used but described nowhere.
    pub fn unknown(&self, file: &'a File) -> BTreeSet<&'a str> {
        let mut unknown = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut built_in = AdsTypeSet::new(self.target);
        let mut open: Vec<_> = file.types.iter().flat_map(references).collect();
        open.extend(variables(file).map(|(_, variable)| &variable.ty));
        while let Some(used) = open.pop() {
            if !seen.insert(key(&used.name)) || built_in.named(&used.name).is_ok() {
                continue;
            }
            if let Some(ty) = self.find(used) {
                open.extend(references(ty));
            } else if split_range(&used.name).is_none() {
                unknown.insert(used.name.as_str());
            }
        }
        unknown
    }

    pub fn add_type(&mut self, set: &mut AdsTypeSet, ty: &Type) -> Result {
        self.ensure(set, &ty.name, None)?;
        self.add_later(set)
    }

    /// `None` for a variable without data. A PLC does not list those.
    pub fn variable(
        &mut self,
        set: &mut AdsTypeSet,
        area: IndexGroup,
        variable: &Variable,
    ) -> Result<Option<AdsSymbolInfo>> {
        let type_name = self.resolve(set, &variable.ty)?;
        self.add_later(set)?;
        let model = set.model(&type_name)?;
        if model.size == 0 {
            return Ok(None);
        }

        let not_possible = || AdsDescribeError::InvalidVariable {
            name: variable.name.clone(),
            reason: "its address is too large".into(),
        };
        let offset = u32::try_from(variable.bit_offset / 8).map_err(|_| not_possible())?;
        let bit = (variable.bit_offset % 8) as u32;
        let bit = model.is_bit().then_some(bit);
        let mut info = describe(set, &variable.name, model, area, offset, bit)?;
        if model.is_bit() {
            // A PLC names the type of a `BIT` field, but not of a `BIT` variable
            info.type_name = set.named("BOOL")?.name;
            info.guid = Some(set.guid_of("BOOL")?);
        }

        let encoding = self.target.encoding();
        info.comment = lossy(&variable.comment, encoding);
        for (name, flag) in [
            ("TcPersistent", AdsSymbolFlags::PERSISTENT),
            ("TcInitOnReset", AdsSymbolFlags::INIT_ON_RESET),
            ("TcVarStatic", AdsSymbolFlags::STATIC),
        ] {
            if variable.properties.get(name).is_some() {
                info.flags |= flag;
            }
        }
        for (name, value) in self.attributes(&variable.properties) {
            if name != "TcVarStatic" {
                info.attributes.push(AdsAttribute::new(name, value));
            }
        }
        if self.target.is_4026() && variable.properties.get("no_init").is_some() {
            let flags = info.extended_flags.unwrap_or(AdsSymbol2Flags::empty());
            info.extended_flags = Some(flags | AdsSymbol2Flags::REDUNDANCY_IGNORE);
            info.flags |= AdsSymbolFlags::EXTENDED_FLAGS;
        }
        let has_attributes = !info.attributes.is_empty();
        info.flags.set(AdsSymbolFlags::ATTRIBUTES, has_attributes);
        fill_up(&mut info, encoding);
        Ok(Some(info))
    }

    /// Adds what pointers point to.
    fn add_later(&mut self, set: &mut AdsTypeSet) -> Result {
        while let Some((layers, name)) = self.later.pop() {
            self.resolve_layers(set, &layers, &name, None)?;
        }
        Ok(())
    }

    /// Finds the description of a type by its name or GUID.
    fn find(&self, used: &TypeRef) -> Option<&'a Type> {
        let by_name = self.types.get(&key(&used.name)).copied();
        by_name.or_else(|| {
            let guid = used.guid.as_ref()?;
            self.by_guid.get(guid).copied()
        })
    }

    /// Adds a type that something uses. Returns its name.
    fn resolve(&mut self, set: &mut AdsTypeSet, used: &TypeRef) -> Result<String> {
        let name = match self.find(used) {
            Some(ty) if set.named(&used.name).is_err() => &ty.name,
            _ => &used.name,
        };
        let name = self.resolve_layers(set, &used.layers, name, used.guid.as_ref())?;
        // A set can have a type with the same name already, and that one could be different
        if let (Some(size), Ok(model)) = (used.size, set.model(&name)) {
            let bits = if model.is_bit() {
                1
            } else {
                u64::from(model.size) * 8
            };
            if u64::from(size.bits(self.target.pointer_size())) != bits {
                return Err(AdsDescribeError::DifferentTypes { name });
            }
        }
        Ok(name)
    }

    fn resolve_layers(
        &mut self,
        set: &mut AdsTypeSet,
        layers: &[Layer],
        name: &str,
        guid: Option<&Guid>,
    ) -> Result<String> {
        let pointer = layers
            .iter()
            .position(|layer| !matches!(layer, Layer::Array(_)));
        match pointer {
            Some(at) if self.is_struct(name) => {
                let inside = &layers[at + 1..];
                let target = wrap(inside, self.spelling(name));
                let pointer = wrap(&layers[at..=at], &target);
                set.create(&pointer, |f| {
                    let is_reference = layers[at] == Layer::Reference;
                    f.indirect(&target, AdsTypeId::BigType, is_reference)
                })?;
                if set.model(&target).is_err() {
                    self.later.push((inside.into(), name.into()));
                }
            }
            _ => self.ensure(set, name, guid)?,
        }
        Ok(set.named(&wrap(layers, self.spelling(name)))?.name)
    }

    /// Whether the type is a struct or another name for one.
    fn is_struct(&self, name: &str) -> bool {
        let mut name = name;
        for _ in 0..MAX_DEPTH {
            let Some(ty) = self.types.get(&key(name)).filter(|ty| !ty.is_built_in) else {
                return false;
            };
            let Some(base) = &ty.base else {
                return matches!(self.kind(ty), Kind::Struct);
            };
            if base
                .layers
                .iter()
                .any(|layer| !matches!(layer, Layer::Array(_)))
            {
                return false;
            }
            name = &base.name;
        }
        false
    }

    /// The name as its own entry spells it.
    fn spelling<'b>(&self, name: &'b str) -> &'b str
    where
        'a: 'b,
    {
        self.types.get(&key(name)).map_or(name, |ty| &ty.name)
    }

    /// Adds a type without pointers and arrays around it, unless it is there or being described.
    fn ensure(&mut self, set: &mut AdsTypeSet, name: &str, guid: Option<&Guid>) -> Result {
        if set.contains(name) || set.named(name).is_ok() {
            return Ok(());
        }
        if self.depth == MAX_DEPTH {
            return Err(invalid(name, "too many types are inside each other"));
        }
        self.depth += 1;
        let result = self.add(set, name, guid);
        self.depth -= 1;
        result
    }

    fn add(&mut self, set: &mut AdsTypeSet, name: &str, guid: Option<&Guid>) -> Result {
        if let Some(ty) = self.types.get(&key(name)).copied() {
            set.run(&ty.name, "", |f| self.describe(f, ty))?;
            return Ok(());
        }
        if let Some((base, low, high)) = split_range(name) {
            let base = set.named(base)?;
            set.run(name, "", |f| f.sub_range_of(base, low, high))?;
            return Ok(());
        }

        // Nothing describes the type. The names of TcCOM interfaces start with `ITc` or `ITCom`.
        if let Some(guid) = guid
            && key(name).starts_with("ITC")
        {
            set.run(name, "", |f| f.tcom_interface(guid.clone()))?;
            return Ok(());
        }
        // A client can read the bytes, but it could not read a type without any content
        let bytes = match self.unknown_sizes.get(&key(name)) {
            None | Some(0) => None,
            Some(1) => Some("BYTE".into()),
            Some(2) => Some("WORD".into()),
            Some(4) => Some("DWORD".into()),
            Some(8) => Some("LWORD".into()),
            Some(size) => Some(format!("ARRAY [0..{}] OF BYTE", size - 1)),
        };
        let bytes = bytes.map(|bytes| set.named(&bytes)).transpose()?;
        set.run(name, "", |f| {
            if let Some(guid) = guid {
                f.guid(guid.clone());
            }
            match bytes {
                Some(bytes) => f.alias_of(bytes),
                None => f.structure().finish(),
            }
        })?;
        Ok(())
    }

    fn kind(&self, ty: &Type) -> Kind {
        if !ty.values.is_empty() {
            return Kind::Enum;
        }
        let parent = |ty: &Type| ty.base.as_ref().or(ty.extends.as_ref()).cloned();
        let leads_to = |names: &[&str]| {
            let mut name = key(&ty.name);
            let mut next = parent(ty);
            for _ in 0..MAX_DEPTH {
                if names.contains(&name.as_str()) {
                    return true;
                }
                let Some(of) = next.filter(|of| of.layers.is_empty()) else {
                    break;
                };
                name = key(&of.name);
                next = self.types.get(&name).and_then(|ty| parent(ty));
            }
            false
        };
        if ty.guid.is_some() && leads_to(&["ITCUNKNOWN"]) {
            return Kind::TcomInterface;
        }
        if ty.base.is_none() {
            let is_interface = ty.properties.get("TcPlcInterfaceType").is_some()
                || ty.extends.is_some() && leads_to(&["PVOID", "IQUERYINTERFACE"]);
            return if is_interface {
                Kind::Interface
            } else {
                Kind::Struct
            };
        }
        let border = |name| ty.properties.get(name)?.trim().parse().ok();
        match (border("LowerBorder"), border("UpperBorder")) {
            (Some(low), Some(high)) => Kind::SubRange(low, high),
            _ => Kind::Alias,
        }
    }

    fn describe(&mut self, f: &mut AdsTypeFormatter<'_>, ty: &Type) -> Result {
        f.comment(&lossy(&ty.comment, self.target.encoding()));
        if let Some(guid) = &ty.guid {
            f.guid(guid.clone());
        }
        match (self.kind(ty), &ty.base) {
            (Kind::TcomInterface, _) => {
                match &ty.guid {
                    Some(guid) => f.tcom_interface(guid.clone())?,
                    None => f.interface()?,
                }
                self.add_parent(f.set, ty);
                Ok(())
            }
            (Kind::Interface, _) => {
                // The interface comes first, because its methods can use it
                f.interface()?;
                self.add_members(f, ty)?;
                self.add_parent(f.set, ty);
                Ok(())
            }
            (Kind::Struct, _) | (_, None) => self.describe_struct(f, ty),
            (kind, Some(base)) => {
                let base = self.resolve(f.set, base)?;
                let base = f.set.named(&base)?;
                match kind {
                    Kind::Enum => self.describe_enum(f, ty, base),
                    Kind::SubRange(low, high) => {
                        // TwinCAT writes large limits of unsigned types as negative numbers
                        let is_unsigned =
                            integer_range(&base).is_some_and(|range| *range.start() == 0);
                        let limit = |limit: i128| {
                            if is_unsigned && limit < 0 {
                                limit + (1 << (base.size * 8))
                            } else {
                                limit
                            }
                        };
                        let (low, high) = (limit(low), limit(high));
                        f.sub_range_of(base, low, high)
                    }
                    _ => {
                        f.alias_of(base)?;
                        if let Some(model) = f.set.model_mut(&ty.name) {
                            for (name, value) in self.attributes(&ty.properties) {
                                model.attributes.push((name.into(), value.into()));
                            }
                        }
                        Ok(())
                    }
                }
            }
        }
    }

    /// The type that an interface extends.
    fn parent(ty: &Type) -> Option<&TypeRef> {
        ty.extends.as_ref().or(ty.base.as_ref())
    }

    /// Names the parent of an interface. A PLC with TwinCAT 3.1.4024 does not do that.
    fn add_parent(&self, set: &mut AdsTypeSet, ty: &Type) {
        let parent = Self::parent(ty).filter(|parent| parent.name != "PVOID");
        if let Some(parent) = parent.filter(|_| self.target.is_4026())
            && let Some(model) = set.model_mut(&ty.name)
        {
            let parent = self.spelling(&parent.name);
            model.attributes.push((EXTENDS.into(), parent.into()));
        }
    }

    /// Adds the properties of an interface and its methods that a client can call, also those of its
    /// parents.
    fn add_members(&mut self, f: &mut AdsTypeFormatter<'_>, ty: &Type) -> Result {
        let mut family = vec![ty];
        while let Some(parent) = family.last().and_then(|ty| Self::parent(ty))
            && let Some(parent) = self.find(parent)
            && family.len() < MAX_DEPTH
        {
            family.push(parent);
        }
        let mut fields = Vec::new();
        let mut methods = Vec::new();
        for ty in family.into_iter().rev() {
            for field in &ty.fields {
                fields.push((field, self.resolve(f.set, &field.ty)?));
            }
            for method in &ty.methods {
                methods.push(self.resolve_method(f.set, method)?);
            }
        }
        if fields.is_empty() && methods.is_empty() {
            return Ok(());
        }
        let interface = f.set.model(&ty.name)?.clone();
        self.members(f.structure(), &fields, &methods).finish()?;
        if let Some(model) = f.set.model_mut(&ty.name) {
            let mut fields = std::mem::take(&mut model.fields);
            for field in &mut fields {
                field.flags |= AdsTypeFlags::METHOD_DEREF;
            }
            let methods = std::mem::take(&mut model.methods);
            *model = TypeModel {
                fields,
                methods,
                ..interface
            };
        }
        Ok(())
    }

    fn members<'f>(
        &self,
        mut formatter: AdsStructFormatter<'f>,
        fields: &[(&Field, String)],
        methods: &[ResolvedMethod<'_>],
    ) -> AdsStructFormatter<'f> {
        for (field, type_name) in fields {
            formatter = formatter.field_named_with(&field.name, type_name, |options| {
                self.field_options(options, field, type_name == "BIT")
            });
        }
        formatter.methods_with(|f| {
            for method in methods {
                method.describe(self, f);
            }
        })
    }

    fn describe_enum(&self, f: &mut AdsTypeFormatter<'_>, ty: &Type, base: TypeModel) -> Result {
        let encoding = self.target.encoding();
        let mut formatter = f.enumeration_of(Ok(base));
        for value in &ty.values {
            formatter = formatter.value_with(&value.name, value.value, |mut options| {
                options = options.comment(&lossy(&value.comment, encoding));
                for (name, value) in self.attributes(&value.properties) {
                    options = options.attribute(name, value);
                }
                options
            });
        }
        for (name, value) in self.attributes(&ty.properties) {
            formatter = formatter.attribute(name, value);
        }
        formatter.finish()
    }

    fn describe_struct(&mut self, f: &mut AdsTypeFormatter<'_>, ty: &Type) -> Result {
        // Everything that the struct needs comes first
        let extends = ty.extends.as_ref();
        let extends = extends.map(|of| self.resolve(f.set, of)).transpose()?;
        let mut implements = Vec::new();
        for interface in &ty.implements {
            implements.push(self.resolve(f.set, interface)?);
        }
        let mut fields = Vec::new();
        for field in &ty.fields {
            fields.push((field, self.resolve(f.set, &field.ty)?));
        }
        let mut methods = Vec::new();
        for method in &ty.methods {
            methods.push(self.resolve_method(f.set, method)?);
        }

        let pointer_size = self.target.pointer_size();
        let is_block = ty.properties.get("PouType") == Some("FunctionBlock");
        let mut formatter = if is_block {
            f.function_block()
        } else {
            f.structure()
        };
        if let Some(pack) = ty.properties.get("pack_mode") {
            formatter = formatter.packed(pack.trim().parse().unwrap_or(8));
        }
        if let Some(extends) = extends {
            let base = formatter.set.named(&extends);
            formatter = formatter.extends_of(base);
        }
        for interface in implements {
            let interface = formatter.set.named(&interface);
            formatter = formatter.implements_of(interface);
        }
        for (name, value) in self.attributes(&ty.properties) {
            if name != "PouType" {
                formatter = formatter.attribute(name, value);
            }
        }
        formatter = self.members(formatter, &fields, &methods);
        if let Some(size) = ty.size {
            formatter = formatter.size(size.bytes(pointer_size));
        }
        formatter.finish()?;

        // A variable list stores nothing itself, but its type still says what the variables contain
        let is_list = !is_block && ty.fields.iter().all(|field| field.place == Place::Static);
        if is_list {
            let mut contains = AdsTypeFlags::empty();
            for (_, type_name) in &fields {
                let model = f.set.model(type_name)?;
                contains |= model.contains | model.field_flags & PASSED_ON;
            }
            if let Some(model) = f.set.model_mut(&ty.name) {
                model.contains |= contains;
            }
        }
        Ok(())
    }

    fn field_options(
        &self,
        options: AdsFieldOptions,
        field: &Field,
        is_bit: bool,
    ) -> AdsFieldOptions {
        let mut options = options;
        // A PLC does not send the comment of a property
        if field.place != Place::Property {
            options = options.comment(&lossy(&field.comment, self.target.encoding()));
        }
        options = match field.place {
            Place::Static => options.shared(),
            Place::Property => options.property(),
            Place::At(None) => options,
            Place::At(Some(offset)) => {
                let bits = offset.bits(self.target.pointer_size());
                options.offset(if is_bit { bits } else { bits / 8 })
            }
        };
        let has = |name| field.properties.get(name).is_some();
        if has("TcPersistent") {
            options = options.persistent();
        }
        if has("TcIgnorePersistent") {
            options = options.ignore_persistent();
        }
        if has("TcInitOnReset") {
            options = options.init_on_reset();
        }
        for (name, value) in self.attributes(&field.properties) {
            options = options.attribute(name, value);
        }
        options
    }

    fn resolve_method<'m>(
        &mut self,
        set: &mut AdsTypeSet,
        method: &'m Method,
    ) -> Result<ResolvedMethod<'m>> {
        let returns = method.returns.as_ref();
        let returns = returns.map(|of| self.resolve(set, of)).transpose()?;
        let mut params: Vec<(&Param, String, Option<&str>)> = Vec::new();
        for param in &method.params {
            let type_name = self.resolve(set, &param.ty)?;
            // TwinCAT ignores a length that is not possible
            let length = param.length_is.as_deref().filter(|length| {
                let mut before = params.iter();
                before
                    .find(|(before, ..)| before.name.eq_ignore_ascii_case(length))
                    .is_some_and(|(before, type_name, _)| {
                        before.properties.get("ItemType") != Some("Output")
                            && is_integer(set, type_name)
                    })
            });
            let length = length.filter(|_| is_list(&type_name));
            params.push((param, type_name, length));
        }
        Ok(ResolvedMethod {
            method,
            params,
            returns,
        })
    }

    /// The pragmas that a PLC sends. It leaves out those that are too long.
    fn attributes<'p>(
        &self,
        properties: &'p Properties,
    ) -> impl Iterator<Item = (&'p str, &'p str)> + use<'p, 'a> {
        let target = self.target;
        let max = SHORT;
        properties
            .0
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .filter(|(name, _)| !NOT_SENT.contains(name))
            .filter(move |(name, value)| {
                target.text(name, max).is_ok() && target.text(value, max).is_ok()
            })
    }
}

/// A method whose types are in the set.
struct ResolvedMethod<'a> {
    method: &'a Method,
    /// The parameter, its type, and the parameter with its length.
    params: Vec<(&'a Param, String, Option<&'a str>)>,
    returns: Option<String>,
}

impl ResolvedMethod<'_> {
    fn describe(
        &self,
        loader: &Loader<'_>,
        f: &mut super::super::ads_type::AdsMethodsFormatter<'_>,
    ) {
        let encoding = loader.target.encoding();
        let mut formatter = f
            .method(&self.method.name)
            .number(self.method.number)
            .comment(&lossy(&self.method.comment, encoding));
        for (name, value) in loader.attributes(&self.method.properties) {
            formatter = formatter.attribute(name, value);
        }
        // TwinCAT calls these itself, and does not say that their parameters are inputs
        let is_life_cycle = ["FB_init", "FB_exit", "FB_reinit"]
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&self.method.name));
        for (param, type_name, length) in &self.params {
            let options = |mut options: AdsParamOptions| {
                options = options.comment(&lossy(&param.comment, encoding));
                for (name, value) in loader.attributes(&param.properties) {
                    if !name.starts_with("TcRpc") {
                        options = options.attribute(name, value);
                    }
                }
                match length {
                    Some(length) => options.length_is(length),
                    None => options,
                }
            };
            let name = &param.name;
            formatter = match param.properties.get("ItemType") {
                Some("Output") => formatter.output_named_with(name, type_name, options),
                Some("InOut") => formatter.in_out_named_with(name, type_name, |o| {
                    let options = options(o);
                    if type_name.starts_with("REFERENCE TO ") {
                        options.already_reference()
                    } else {
                        options
                    }
                }),
                _ => formatter.input_named_with(name, type_name, |o| {
                    let options = options(o);
                    match param.rpc_direction.as_deref() {
                        None if is_life_cycle => options.has_no_direction(),
                        Some("out") if is_list(type_name) => options.rpc_out(),
                        Some("inout") if is_list(type_name) => options.rpc_in_out(),
                        _ => options,
                    }
                }),
            };
        }
        if let Some(returns) = &self.returns {
            formatter.returns_named(returns);
        }
    }
}

/// Every type that `ty` uses.
fn references(ty: &Type) -> impl Iterator<Item = &TypeRef> {
    let parents = ty.base.iter().chain(&ty.extends).chain(&ty.implements);
    let fields = ty.fields.iter().map(|field| &field.ty);
    let methods = ty.methods.iter().flat_map(|method| {
        let params = method.params.iter().map(|param| &param.ty);
        params.chain(&method.returns)
    });
    parents.chain(fields).chain(methods)
}

/// Every variable with its area.
fn variables(file: &File) -> impl Iterator<Item = (Option<IndexGroup>, &Variable)> {
    let areas = file.modules.iter().flat_map(|module| &module.areas);
    areas.flat_map(|area| {
        let variables = area.variables.iter();
        variables.map(|variable| (area.group, variable))
    })
}

/// Splits `INT (0..100)`.
fn split_range(name: &str) -> Option<(&str, i128, i128)> {
    let (base, range) = name.trim().strip_suffix(')')?.split_once('(')?;
    let (low, high) = range.split_once("..")?;
    Some((
        base.trim(),
        low.trim().parse().ok()?,
        high.trim().parse().ok()?,
    ))
}

/// A pointer that can be a list of values.
fn is_list(type_name: &str) -> bool {
    type_name.starts_with("POINTER TO ") || type_name == "PVOID"
}

fn is_integer(set: &AdsTypeSet, type_name: &str) -> bool {
    let Ok(mut model) = set.model(type_name) else {
        return false;
    };
    if model.is_indirect {
        match set.model(&model.type_name) {
            Ok(target) => model = target,
            Err(_) => return false,
        }
    }
    integer_range(model).is_some()
}

/// Replaces the characters that the PLC does not have. A comment is not worth an error.
fn lossy(text: &str, encoding: AdsStringEncoding) -> String {
    let mut buffer = [0; 4];
    let mut result = String::new();
    for char in text.chars() {
        let is_possible = match encoding {
            AdsStringEncoding::Utf8 => true,
            AdsStringEncoding::Windows1252 => {
                let (_, _, is_wrong) =
                    encoding_rs::WINDOWS_1252.encode(char.encode_utf8(&mut buffer));
                !is_wrong
            }
        };
        match char {
            // Reading the XML removes the `\r`
            '\n' => result.push_str("\r\n"),
            '\0' => result.push('?'),
            char if is_possible => result.push(char),
            _ => result.push('?'),
        }
    }
    result
}
