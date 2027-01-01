//! Reads `#[ads_type(...)]` and the comments.

use proc_macro2::Span;
use std::collections::{HashMap, HashSet};
use syn::{
    Attribute, Error, Expr, ExprRange, Ident, Lit, LitInt, LitStr, Meta, Path, RangeLimits, Result,
    Token, Type, ext::IdentExt, meta::ParseNestedMeta, parenthesized, punctuated::Punctuated,
    spanned::Spanned,
};

/// Name and value of an attribute in the PLC code.
pub type PlcAttribute = (LitStr, LitStr);

/// What both types and other things can have.
#[derive(Default)]
pub struct Common {
    pub name: Option<LitStr>,
    pub attributes: Vec<PlcAttribute>,
    pub comment: String,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Kind {
    #[default]
    Plain,
    Union,
    FunctionBlock,
    Interface,
    TcomInterface,
}

#[derive(Default)]
pub struct TypeOptions {
    pub common: Common,
    pub kind: Kind,
    /// Where the kind was written.
    pub kind_span: Option<Span>,
    pub guid: Option<[u8; 16]>,
    pub pack: Option<LitInt>,
    /// For a PLC with 4-byte and with 8-byte pointers.
    pub size: Option<(LitInt, LitInt)>,
    pub implements: Vec<Type>,
    pub methods: Option<Span>,
}

#[derive(Default)]
pub struct FieldOptions {
    pub common: Common,
    pub plc_type: Option<Type>,
    pub string: Option<LitInt>,
    pub wstring: Option<LitInt>,
    pub bounds: Vec<ExprRange>,
    pub range: Option<ExprRange>,
    pub unchecked: bool,
    pub extends: bool,
    pub skip: bool,
    pub hidden: bool,
    /// Options that are methods of `AdsFieldOptions` with the same name.
    pub flags: Vec<Ident>,
}

impl FieldOptions {
    /// Shared variables and properties are not in the memory of the struct.
    pub fn is_stored(&self) -> bool {
        let mut flags = self.flags.iter();
        !flags.any(|flag| flag == "shared" || flag == "property")
    }
}

impl TypeOptions {
    pub fn parse(attributes: &[Attribute]) -> Result<Self> {
        let mut options = Self::default();
        let mut common = Common::default();
        read(attributes, &mut common, |word, meta| {
            match word {
                "guid" => options.guid = Some(guid(&meta.value()?.parse()?)?),
                "pack" => options.pack = Some(pack(meta.value()?.parse()?)?),
                "size" if meta.input.peek(Token![=]) => {
                    let size: LitInt = meta.value()?.parse()?;
                    options.size = Some((size.clone(), size));
                }
                "size" => {
                    let content;
                    parenthesized!(content in meta.input);
                    let small = content.parse()?;
                    content.parse::<Token![,]>()?;
                    options.size = Some((small, content.parse()?));
                }
                "union" | "function_block" | "interface" | "tcom_interface" => {
                    if options.kind != Kind::Plain {
                        return Err(meta.error("a type can only be one of these"));
                    }
                    options.kind = match word {
                        "union" => Kind::Union,
                        "function_block" => Kind::FunctionBlock,
                        "interface" => Kind::Interface,
                        _ => Kind::TcomInterface,
                    };
                    options.kind_span = Some(meta.path.span());
                }
                "implements" => {
                    let content;
                    parenthesized!(content in meta.input);
                    let types = Punctuated::<Type, Token![,]>::parse_terminated(&content)?;
                    options.implements.extend(types);
                }
                "methods" => options.methods = Some(meta.path.span()),
                _ => return Err(meta.error("a type does not have this option")),
            }
            Ok(())
        })?;
        options.common = common;
        Ok(options)
    }
}

impl FieldOptions {
    pub fn parse(attributes: &[Attribute]) -> Result<Self> {
        let mut options = Self::default();
        let mut common = Common::default();
        read(attributes, &mut common, |word, meta| {
            match word {
                _ if options.plc_type_option(word, meta)? => {}
                "extends" => options.extends = true,
                "skip" => options.skip = true,
                "hidden" => options.hidden = true,
                "persistent" | "ignore_persistent" | "init_on_reset" | "shared" | "property" => {
                    options.flags.push(Ident::new(word, meta.path.span()));
                }
                _ => return Err(meta.error("a field does not have this option")),
            }
            Ok(())
        })?;
        options.common = common;
        Ok(options)
    }

    /// Reads an option that says what the PLC type is. `false` if it is another option.
    pub fn plc_type_option(&mut self, word: &str, meta: &ParseNestedMeta) -> Result<bool> {
        match word {
            "as" => self.plc_type = Some(meta.value()?.parse()?),
            "string" => self.string = Some(meta.value()?.parse()?),
            "wstring" => self.wstring = Some(meta.value()?.parse()?),
            "bounds" if meta.input.peek(Token![=]) => {
                self.bounds.push(range(meta.value()?.parse()?)?);
            }
            "bounds" => {
                let content;
                parenthesized!(content in meta.input);
                for bounds in Punctuated::<Expr, Token![,]>::parse_terminated(&content)? {
                    self.bounds.push(range(bounds)?);
                }
            }
            "range" => self.range = Some(range(meta.value()?.parse()?)?),
            "unchecked" => self.unchecked = true,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

impl Common {
    /// The options of a value of an enum.
    pub fn parse_value(attributes: &[Attribute]) -> Result<Self> {
        let mut common = Self::default();
        read(attributes, &mut common, |_, meta| {
            Err(meta.error("a value of an enum can only have `name` and `attribute`"))
        })?;
        Ok(common)
    }

    /// The name in the PLC.
    pub fn name(&self, ident: &Ident) -> Result<String> {
        let (name, span) = match &self.name {
            Some(name) => (name.value(), name.span()),
            None => (ident.unraw().to_string(), ident.span()),
        };
        let is_valid = name
            .split('.')
            .all(|part| !part.is_empty() && !part.starts_with(|c: char| c.is_ascii_digit()))
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        if !is_valid {
            let message = format!("a PLC does not accept the name `{name}`");
            return Err(Error::new(span, message));
        }
        Ok(name)
    }
}

/// Finds names that are the same for a PLC, because they differ only in upper and lower case.
#[derive(Default)]
pub struct Names(HashMap<String, String>);

impl Names {
    pub fn add(&mut self, common: &Common, ident: &Ident) -> Result<String> {
        let name = common.name(ident)?;
        if let Some(other) = self.0.insert(name.to_ascii_uppercase(), name.clone()) {
            let span = common.name.as_ref().map_or(ident.span(), LitStr::span);
            let message = format!("`{other}` and `{name}` are the same name for a PLC");
            return Err(Error::new(span, message));
        }
        Ok(name)
    }
}

/// Reads the options that everything has, and passes any other option on.
pub fn read(
    attributes: &[Attribute],
    common: &mut Common,
    mut other: impl FnMut(&str, &ParseNestedMeta) -> Result<()>,
) -> Result<()> {
    let mut seen = HashSet::new();
    for attribute in attributes {
        if attribute.path().is_ident("doc") {
            add_comment(&attribute.meta, &mut common.comment);
        }
        if !attribute.path().is_ident("ads_type") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            let word = word(&meta.path);
            let can_repeat = word == "attribute" || word == "implements";
            if !can_repeat && !seen.insert(word.clone()) {
                return Err(meta.error("this option is already there"));
            }
            match &word[..] {
                "name" => common.name = Some(meta.value()?.parse()?),
                "attribute" => common.attributes.push(plc_attribute(&meta)?),
                word => other(word, &meta)?,
            }
            Ok(())
        })?;
    }
    Ok(())
}

pub fn word(path: &Path) -> String {
    let ident = path.get_ident();
    ident.map_or(String::new(), |ident| ident.unraw().to_string())
}

/// `/// Text` is an attribute with the value `" Text"`.
fn add_comment(meta: &Meta, comment: &mut String) {
    if let Meta::NameValue(meta) = meta
        && let Expr::Lit(value) = &meta.value
        && let Lit::Str(line) = &value.lit
    {
        if !comment.is_empty() {
            comment.push('\n');
        }
        comment.push_str(&line.value());
    }
}

fn plc_attribute(meta: &ParseNestedMeta) -> Result<PlcAttribute> {
    let content;
    parenthesized!(content in meta.input);
    let name: LitStr = content.parse()?;
    let value = if content.is_empty() {
        LitStr::new("", name.span())
    } else {
        content.parse::<Token![,]>()?;
        content.parse()?
    };
    if !content.is_empty() {
        return Err(content.error("an attribute has only a name and a value"));
    }
    for text in [&name, &value] {
        if text.value().len() > 255 {
            let message = "a name or value of an attribute has at most 255 bytes";
            return Err(Error::new(text.span(), message));
        }
    }
    Ok((name, value))
}

fn pack(pack: LitInt) -> Result<LitInt> {
    if ![0, 1, 2, 4, 8].contains(&pack.base10_parse::<u32>()?) {
        let message = "TwinCAT has the pack modes 0, 1, 2, 4 and 8";
        return Err(Error::new(pack.span(), message));
    }
    Ok(pack)
}

fn range(expr: Expr) -> Result<ExprRange> {
    match expr {
        Expr::Range(range)
            if range.start.is_some()
                && range.end.is_some()
                && matches!(range.limits, RangeLimits::Closed(_)) =>
        {
            Ok(range)
        }
        other => Err(Error::new(other.span(), "write both ends, as in `1..=3`")),
    }
}

/// Reads a GUID in the order of the wire: the first three parts are little-endian.
fn guid(text: &LitStr) -> Result<[u8; 16]> {
    let error = || {
        let message = "write a GUID such as `6ba7b810-9dad-11d1-80b4-00c04fd430c8`";
        Error::new(text.span(), message)
    };
    let value = text.value();
    let lengths: Vec<_> = value.split('-').map(str::len).collect();
    let digits: String = value.split('-').collect();
    if lengths != [8, 4, 4, 4, 12] || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(error());
    }
    let number = u128::from_str_radix(&digits, 16).map_err(|_| error())?;
    let mut bytes = number.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    Ok(bytes)
}
