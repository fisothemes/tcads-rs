//! The macro that describes the methods of a function block.

#[cfg(test)]
mod tests;

use crate::ads_type::{
    extras,
    field_type::field_type,
    options::{Common, FieldOptions, Names, read, word},
};
use proc_macro2::{TokenStream, TokenTree};
use quote::{quote, quote_spanned};
use std::collections::HashMap;
use syn::{
    Attribute, Error, FnArg, Ident, ImplItem, ImplItemFn, ItemImpl, Pat, PatType, Result,
    ReturnType, Type, ext::IdentExt, parse_quote, spanned::Spanned,
};

/// `krate` is the path to `tcads-core`.
pub fn expand(options: &TokenStream, mut input: ItemImpl, krate: &TokenStream) -> TokenStream {
    let description = if options.is_empty() {
        describe(&input, krate)
    } else {
        let message = "put the options on the methods, with `#[ads_type(...)]`";
        Err(Error::new(options.span(), message))
    };
    let description = description.unwrap_or_else(Error::into_compile_error);

    // The compiler does not know our options. It gets the functions even after an error, so that there are
    // no other errors about missing functions.
    for item in &mut input.items {
        if let ImplItem::Fn(function) = item {
            function.attrs.retain(|attribute| !is_ours(attribute));
            for param in &mut function.sig.inputs {
                if let FnArg::Typed(param) = param {
                    let is_comment = |a: &Attribute| a.path().is_ident("doc");
                    param.attrs.retain(|a| !is_ours(a) && !is_comment(a));
                }
            }
        }
    }
    quote!(#input #description)
}

fn is_ours(attribute: &Attribute) -> bool {
    attribute.path().is_ident("ads_type")
}

#[derive(Default)]
struct MethodOptions {
    common: Common,
    /// What the return value is.
    returns: FieldOptions,
    skip: bool,
}

#[derive(Default)]
struct ParamOptions {
    common: Common,
    plc_type: FieldOptions,
    out: bool,
    length_is: Option<Ident>,
}

impl MethodOptions {
    fn parse(attributes: &[Attribute]) -> Result<Self> {
        let mut options = Self::default();
        let mut common = Common::default();
        read(attributes, &mut common, |name, meta| {
            match name {
                "skip" => options.skip = true,
                "returns" => meta.parse_nested_meta(|meta| {
                    if options.returns.plc_type_option(&word(&meta.path), &meta)? {
                        return Ok(());
                    }
                    Err(meta.error("a return value does not have this option"))
                })?,
                _ if FieldOptions::default().plc_type_option(name, meta)? => {
                    return Err(meta.error("for the return value, write it in `returns(...)`"));
                }
                _ => return Err(meta.error("a method does not have this option")),
            }
            Ok(())
        })?;
        options.common = common;
        Ok(options)
    }
}

impl ParamOptions {
    fn parse(attributes: &[Attribute]) -> Result<Self> {
        let mut options = Self::default();
        let mut common = Common::default();
        read(attributes, &mut common, |name, meta| {
            match name {
                _ if options.plc_type.plc_type_option(name, meta)? => {}
                "out" => options.out = true,
                "length_is" => options.length_is = Some(meta.value()?.parse()?),
                _ => return Err(meta.error("a parameter does not have this option")),
            }
            Ok(())
        })?;
        options.common = common;
        Ok(options)
    }
}

fn describe(input: &ItemImpl, krate: &TokenStream) -> Result<TokenStream> {
    if let Some((_, path, _)) = &input.trait_ {
        let message = "use an `impl` block without a trait";
        return Err(Error::new(path.span(), message));
    }

    let mut names = Names::default();
    let mut checks = Vec::new();
    let mut methods = Vec::new();
    for item in &input.items {
        let ImplItem::Fn(function) = item else {
            continue;
        };
        let options = MethodOptions::parse(&function.attrs)?;
        if options.skip {
            continue;
        }
        let name = names.add(&options.common, &function.sig.ident)?;
        let cfgs = function.attrs.iter().filter(|a| a.path().is_ident("cfg"));
        let cfgs = quote!(#(#cfgs)*);
        let mut method_checks = Vec::new();
        let method = method(function, &options, &name, krate, &mut method_checks)?;
        methods.push(quote!(#cfgs #method));
        checks.push(quote!(#cfgs { #(#method_checks)* }));
    }

    let mut generics = input.generics.clone();
    for param in generics.type_params_mut() {
        param.bounds.push(parse_quote!(#krate::AdsType));
    }
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let this = &input.self_ty;

    // Outside of the function, the checks run even if nobody uses the type. With generic parameters or
    // `Self`, they have to stay inside.
    let checks = quote!({ #(#checks)* });
    let (now, later) = if input.generics.params.is_empty() && !has_self(checks.clone()) {
        let allow = quote!(#[allow(clippy::unnecessary_cast)]);
        (quote!(#allow const _: () = #checks;), quote!())
    } else {
        (quote!(), quote!(const #checks;))
    };
    Ok(quote! {
        #now

        #[automatically_derived]
        impl #impl_generics #krate::AdsMethods for #this #where_clause {
            #[allow(clippy::unnecessary_cast)]
            fn describe_methods(f: &mut #krate::AdsMethodsFormatter<'_>) {
                #later
                #(#methods)*
            }
        }
    })
}

fn has_self(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == "Self",
        TokenTree::Group(group) => has_self(group.stream()),
        _ => false,
    })
}

fn method(
    function: &ImplItemFn,
    options: &MethodOptions,
    name: &str,
    krate: &TokenStream,
    checks: &mut Vec<TokenStream>,
) -> Result<TokenStream> {
    let signature = &function.sig;
    if let Some(param) = signature.generics.type_params().next() {
        let message = "a PLC method has no generic parameters";
        return Err(Error::new(param.span(), message));
    }

    let mut params = Params::default();
    let mut calls = Vec::new();
    for input in &signature.inputs {
        if let FnArg::Typed(param) = input {
            calls.push(params.add(param, krate, checks)?);
        }
    }
    if let ReturnType::Type(_, ty) = &signature.output
        && !matches!(&**ty, Type::Tuple(tuple) if tuple.elems.is_empty())
    {
        let ty = field_type(ty, &options.returns, krate, checks)?;
        calls.push(quote!(.returns::<#ty>()));
    }
    let extras = extras(&options.common);
    Ok(quote!(f.method(#name) #extras #(#calls)*;))
}

/// The parameters of a method so far.
#[derive(Default)]
struct Params {
    names: Names,
    /// For each Rust name the PLC name and the type, if it can be the length of a list.
    inputs: HashMap<String, (String, Type)>,
}

impl Params {
    fn add(
        &mut self,
        param: &PatType,
        krate: &TokenStream,
        checks: &mut Vec<TokenStream>,
    ) -> Result<TokenStream> {
        let options = ParamOptions::parse(&param.attrs)?;
        let Pat::Ident(pattern) = &*param.pat else {
            return Err(Error::new(param.pat.span(), "a PLC needs a name here"));
        };
        let ident = &pattern.ident;
        let name = self.names.add(&options.common, ident)?;

        let (ty, is_mut) = match &*param.ty {
            Type::Reference(reference) => (&*reference.elem, reference.mutability.is_some()),
            ty => (ty, false),
        };
        if options.out && !is_mut {
            let message = "`out` needs a `&mut`, so that the method can write to it";
            return Err(Error::new(param.ty.span(), message));
        }
        let extras = extras(&options.common);

        let Type::Slice(list) = ty else {
            if let Some(length) = &options.length_is {
                let message = "only a list can have a length, such as `&[i32]`";
                return Err(Error::new(length.span(), message));
            }
            // A `&str` needs the same space in the PLC as a `String`
            let is_str = matches!(ty, Type::Path(path) if path.path.is_ident("str"));
            let owned = is_str.then(|| {
                let string = quote_spanned!(ty.span()=> ::std::string::String);
                Type::Verbatim(string)
            });
            let plc = owned.as_ref().unwrap_or(ty);
            let plc = field_type(plc, &options.plc_type, krate, checks)?;
            let (simple, with) = match (is_mut, options.out) {
                (false, _) => (quote!(input), quote!(input_with)),
                (true, true) => (quote!(output), quote!(output_with)),
                (true, false) => (quote!(in_out), quote!(in_out_with)),
            };
            if !options.out {
                let input = (name.clone(), ty.clone());
                self.inputs.insert(ident.unraw().to_string(), input);
            }
            return Ok(if extras.is_empty() {
                quote!(.#simple::<#plc>(#name))
            } else {
                quote!(.#with::<#plc>(#name, |p| p #extras))
            });
        };

        let Some(length) = &options.length_is else {
            let message = "a PLC needs to know how long the list is. Add a parameter for the length before \
                           it, and name it with `#[ads_type(length_is = ...)]`";
            return Err(Error::new(param.ty.span(), message));
        };
        let item = &list.elem;
        if matches!(&**item, Type::Array(_)) || !options.plc_type.bounds.is_empty() {
            let message = "a list cannot have arrays as its elements. Give the array a type of its own, \
                           such as `struct Row([i32; 3])`";
            return Err(Error::new(item.span(), message));
        }
        let Some((length_name, length_type)) = self.inputs.get(&length.unraw().to_string()) else {
            let message = format!("there is no input `{length}` before the list");
            return Err(Error::new(length.span(), message));
        };
        // The error points at the first word of the call, so that must not be the path
        checks.push(quote_spanned! {length.span()=> {
            use #krate::__private::check_list_length as __check_list_length;
            __check_list_length::<#length_type>();
        }});
        let plc = field_type(item, &options.plc_type, krate, checks)?;
        let direction = match (is_mut, options.out) {
            (false, _) => quote!(),
            (true, true) => quote!(.rpc_out()),
            (true, false) => quote!(.rpc_in_out()),
        };
        Ok(quote! {
            .input_with::<#krate::__private::PointerTo<#plc>>(#name, |p| {
                p #extras .length_is(#length_name) #direction
            })
        })
    }
}
