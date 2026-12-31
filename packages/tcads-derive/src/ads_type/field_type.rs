//! Finds the PLC type of a field, and the checks for it.

use super::options::FieldOptions;
use proc_macro2::{Group, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::{Error, Result, Type, spanned::Spanned};

/// The names that `as` knows. They are labels in `tcads_core::__private`.
const PLC_NAMES: &[&str] = &[
    "BIT",
    "BYTE",
    "WORD",
    "DWORD",
    "LWORD",
    "TIME",
    "DATE",
    "TIME_OF_DAY",
    "DT",
    "DATE_AND_TIME",
    "LTIME",
    "LDATE",
    "LTIME_OF_DAY",
    "LDATE_AND_TIME",
    "HRESULT",
    "PVOID",
    "UXINT",
    "XINT",
    "XWORD",
    "__UXINT",
    "__XINT",
    "__XWORD",
    "StringOf",
    "WStringOf",
    "PointerTo",
    "ReferenceTo",
];

/// The type that implements `AdsType` for a field. Every option only picks another type, so the formatter
/// does not have to know about them.
pub fn field_type(
    ty: &Type,
    options: &FieldOptions,
    krate: &TokenStream,
    checks: &mut Vec<TokenStream>,
) -> Result<TokenStream> {
    let private = quote!(#krate::__private);

    // With bounds, the other options are about the elements
    let mut item = ty;
    let mut dimensions = Vec::new();
    for bounds in &options.bounds {
        let Type::Array(array) = item else {
            let message = "`bounds` needs an array with as many dimensions";
            return Err(Error::new(ty.span(), message));
        };
        let (low, high, length) = (&bounds.start, &bounds.end, &array.len);
        // Clippy would take a number at the position of `bounds` for one that the user wrote
        let one = quote!(1);
        checks.push(quote_spanned! {bounds.span()=>
            ::core::assert!(
                (#high) as i64 - (#low) as i64 + #one == (#length) as i64,
                "the bounds do not fit the length of the array"
            );
        });
        dimensions.push((low, length));
        item = &array.elem;
    }

    let mut picked = Vec::new();
    if let Some(length) = &options.string {
        picked.push(quote!(#private::StringOf<#length>));
    }
    if let Some(length) = &options.wstring {
        picked.push(quote!(#private::WStringOf<#length>));
    }
    if let Some(plc_type) = &options.plc_type {
        picked.push(with_paths(plc_type.to_token_stream(), &private));
    }
    if picked.len() > 1 {
        let message = "only one of `as`, `string` and `wstring` is possible";
        return Err(Error::new(ty.span(), message));
    }
    let is_changed = !picked.is_empty() || !dimensions.is_empty();
    let mut plc_type = picked.pop().unwrap_or_else(|| item.to_token_stream());

    if let Some(range) = &options.range {
        let (low, high) = (&range.start, &range.end);
        checks.push(quote_spanned! {range.span()=>
            ::core::assert!((#low) as i128 <= (#high) as i128, "the range is empty");
            ::core::assert!(
                (#low) as i128 >= <#item>::MIN as i128 && (#high) as i128 <= <#item>::MAX as i128,
                "the range does not fit in the type"
            );
        });
        plc_type = quote!(#private::SubRange<#plc_type, { #low }, { #high }>);
    }
    if !dimensions.is_empty() {
        let mut bounds = quote!(());
        for (low, length) in dimensions.iter().rev() {
            bounds = quote!(#private::Bound<{ #low }, { #length }, #bounds>);
        }
        plc_type = quote!(#private::Array<#plc_type, #bounds>);
    }
    if is_changed && !options.unchecked {
        // The error points at the first word of the call, so that must not be the path
        checks.push(quote_spanned! {ty.span()=> {
            use #private::check_holds as __check_holds;
            __check_holds::<#plc_type, #ty>();
        }});
    }
    Ok(plc_type)
}

/// Puts the path in front of the PLC names, so that nobody has to import them.
fn with_paths(tokens: TokenStream, private: &TokenStream) -> TokenStream {
    let mut is_in_path = false;
    let mut result = TokenStream::new();
    for token in tokens {
        match &token {
            TokenTree::Ident(ident)
                if !is_in_path && PLC_NAMES.contains(&ident.to_string().as_str()) =>
            {
                result.extend(quote!(#private::#ident));
            }
            TokenTree::Group(group) => {
                let content = with_paths(group.stream(), private);
                let mut group = Group::new(group.delimiter(), content);
                group.set_span(token.span());
                result.extend([TokenTree::Group(group)]);
            }
            _ => result.extend([token.clone()]),
        }
        is_in_path = matches!(&token, TokenTree::Punct(punct) if punct.as_char() == ':');
    }
    result
}
