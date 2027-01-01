//! The derive macro for `AdsType`.

pub mod field_type;
pub mod options;
#[cfg(test)]
mod tests;

use field_type::field_type;
use options::{Common, FieldOptions, Kind, Names, PlcAttribute, TypeOptions};
use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::{
    Attribute, Data, DataEnum, DataStruct, DeriveInput, Error, Field, Fields, FieldsNamed, Ident,
    Path, Result, Token, parse_quote, punctuated::Punctuated, spanned::Spanned,
};

/// `krate` is the path to `tcads-core`.
pub fn expand(input: &DeriveInput, krate: &TokenStream) -> TokenStream {
    try_expand(input, krate).unwrap_or_else(Error::into_compile_error)
}

/// What the macro found out about a type.
struct Description {
    /// The call of the formatter.
    body: TokenStream,
    /// An `Option<Layout>`.
    layout: TokenStream,
}

struct Context<'a> {
    input: &'a DeriveInput,
    options: TypeOptions,
    krate: &'a TokenStream,
    /// Statements that only compile if everything is right.
    checks: Vec<TokenStream>,
}

fn try_expand(input: &DeriveInput, krate: &TokenStream) -> Result<TokenStream> {
    let options = TypeOptions::parse(&input.attrs)?;
    let ident = &input.ident;
    let name = options.common.name(ident)?;

    if options.kind != Kind::FunctionBlock {
        let methods = options.methods;
        let implements = options.implements.first().map(Spanned::span);
        if let Some(span) = methods.or(implements) {
            return Err(Error::new(span, "only a `function_block` can have this"));
        }
    }

    let mut context = Context {
        input,
        options,
        krate,
        checks: Vec::new(),
    };
    let Description { body, layout } = match &input.data {
        Data::Struct(data) => context.structure(data)?,
        Data::Enum(data) => context.enumeration(data)?,
        Data::Union(_) => {
            let message = "use a struct with `#[ads_type(union)]`";
            return Err(Error::new(ident.span(), message));
        }
    };
    let Context {
        options,
        mut checks,
        ..
    } = context;

    let mut generics = input.generics.clone();
    for param in generics.type_params_mut() {
        param.bounds.push(parse_quote!(#krate::AdsType));
    }
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();

    if let Some((small, large)) = &options.size {
        // The error points at the first word of the call, so that must not be the path
        checks.push(quote_spanned! {small.span()=> {
            use #krate::__private::Layout as __AdsLayout;
            __AdsLayout::expect(<#ident #type_generics as #krate::AdsType>::LAYOUT, #small, #large);
        }});
    }
    // Outside of the function, the checks run even if nobody uses the type. With generic parameters, they
    // have to wait for a use.
    let checks = quote!({ #(#checks)* });
    let (now, later) = if input.generics.params.is_empty() {
        (
            quote!(#[allow(clippy::unnecessary_cast)] const _: () = #checks;),
            quote!(),
        )
    } else {
        (quote!(), quote!(const #checks;))
    };

    let guid = options
        .guid
        .map(|guid| quote!(f.guid(#krate::Guid::new([#(#guid),*]));));
    let comment = &options.common.comment;
    let comment = (!comment.is_empty()).then(|| quote!(f.comment(#comment);));

    Ok(quote! {
        #now

        #[automatically_derived]
        impl #impl_generics #krate::AdsType for #ident #type_generics #where_clause {
            const LAYOUT: ::core::option::Option<#krate::__private::Layout> = #layout;

            fn name(_: &#krate::AdsTypeTarget) -> ::std::borrow::Cow<'static, str> {
                ::std::borrow::Cow::Borrowed(#name)
            }

            #[allow(clippy::unnecessary_cast)]
            fn describe(
                f: &mut #krate::AdsTypeFormatter<'_>,
            ) -> ::core::result::Result<(), #krate::AdsDescribeError> {
                #later
                #guid
                #comment
                #body
            }
        }

        #[automatically_derived]
        impl #impl_generics #krate::__private::Holds<Self> for #ident #type_generics #where_clause {}
    })
}

impl Context<'_> {
    fn structure(&mut self, data: &DataStruct) -> Result<Description> {
        match (&data.fields, self.options.kind) {
            (fields, Kind::Interface | Kind::TcomInterface) => self.interface(fields),
            (Fields::Unnamed(fields), Kind::Plain) if fields.unnamed.len() == 1 => {
                self.alias(&fields.unnamed[0])
            }
            (Fields::Unnamed(fields), _) => {
                let message = "a PLC needs a name for each field";
                Err(Error::new(fields.span(), message))
            }
            (Fields::Named(fields), _) => self.fields(Some(fields)),
            (Fields::Unit, _) => self.fields(None),
        }
    }

    fn interface(&mut self, fields: &Fields) -> Result<Description> {
        let krate = self.krate;
        if !fields.is_empty() {
            return Err(Error::new(fields.span(), "an interface has no fields"));
        }
        let name = self.options.common.name(&self.input.ident)?;
        let body = if self.options.kind == Kind::Interface {
            quote!(f.interface())
        } else {
            let Some(guid) = self.options.guid else {
                let span = self.options.kind_span.unwrap_or_else(Span::call_site);
                return Err(Error::new(span, "a TcCOM interface needs its `guid`"));
            };
            quote!(f.tcom_interface(#krate::Guid::new([#(#guid),*])))
        };
        Ok(Description {
            body,
            layout: quote!(::core::option::Option::Some(#krate::__private::Layout::interface(#name))),
        })
    }

    /// `struct Speed(f64)` is another name for `LREAL`.
    fn alias(&mut self, field: &Field) -> Result<Description> {
        let krate = self.krate;
        let options = FieldOptions::parse(&field.attrs)?;
        let ty = field_type(&field.ty, &options, krate, &mut self.checks)?;
        Ok(Description {
            body: quote!(f.alias::<#ty>()),
            layout: quote!(<#ty as #krate::AdsType>::LAYOUT),
        })
    }

    fn fields(&mut self, fields: Option<&FieldsNamed>) -> Result<Description> {
        let krate = self.krate;
        let kind = self.options.kind;
        let mut base = None;
        let mut calls = Vec::new();
        let mut layouts = Vec::new();
        let mut names = Names::default();

        for field in fields.iter().flat_map(|fields| &fields.named) {
            let options = FieldOptions::parse(&field.attrs)?;
            let Some(ident) = &field.ident else { continue };
            if options.skip {
                continue;
            }
            let ty = field_type(&field.ty, &options, krate, &mut self.checks)?;
            let layout = quote!(<#ty as #krate::AdsType>::LAYOUT);

            if options.extends {
                if base.is_some() || !calls.is_empty() || kind == Kind::Union {
                    let message = "`extends` has to be the first field, and a union has none";
                    return Err(Error::new(ident.span(), message));
                }
                base = Some((ty, layout));
                continue;
            }
            if options.is_stored() {
                layouts.push(quote!(.field(#layout)));
            }
            if options.hidden {
                calls.push(quote!(.hidden::<#ty>()));
                continue;
            }
            let name = names.add(&options.common, ident)?;
            let extras = extras(&options.common);
            let flags = &options.flags;
            calls.push(if extras.is_empty() && flags.is_empty() {
                quote!(.field::<#ty>(#name))
            } else {
                quote!(.field_with::<#ty>(#name, |o| o #extras #(.#flags())*))
            });
        }

        let start = match kind {
            Kind::Union => quote!(union),
            Kind::FunctionBlock => quote!(function_block),
            _ => quote!(structure),
        };
        let pack = self.options.pack.as_ref();
        let pack_call = pack.map(|pack| quote!(.pack(#pack)));
        let pack_size = pack.map_or(quote!(8), |pack| quote!(#pack));
        let (extends, base_layout) = match &base {
            Some((ty, layout)) => (quote!(.extends::<#ty>()), quote!(.extends(#layout))),
            None => (quote!(), quote!()),
        };
        let implements = &self.options.implements;
        let interfaces = implements
            .iter()
            .map(|interface| quote!(.implements(<#interface as #krate::AdsType>::LAYOUT)));
        let attributes = attributes(&self.options.common.attributes);
        let methods = self.options.methods.map(|_| quote!(.methods::<Self>()));

        Ok(Description {
            // `pack` comes before `extends` and `implements`, which already need space
            body: quote! {
                f.#start()
                    #pack_call
                    #extends
                    #(.implements::<#implements>())*
                    #attributes
                    #(#calls)*
                    #methods
                    .finish()
            },
            layout: quote! {
                #krate::__private::StructLayout::#start(#pack_size)
                    #base_layout
                    #(#interfaces)*
                    #(#layouts)*
                    .finish()
            },
        })
    }

    fn enumeration(&mut self, data: &DataEnum) -> Result<Description> {
        let krate = self.krate;
        if let Some(span) = self.options.kind_span {
            return Err(Error::new(span, "only a struct can have this"));
        }
        if let Some(pack) = &self.options.pack {
            return Err(Error::new(pack.span(), "only a struct can have this"));
        }
        let Some(base) = integer_repr(&self.input.attrs)? else {
            let message = "the size of the enum is missing, for example `#[repr(i16)]` for `INT`";
            return Err(Error::new(self.input.ident.span(), message));
        };

        let mut names = Names::default();
        let mut calls = Vec::new();
        for variant in &data.variants {
            if !matches!(variant.fields, Fields::Unit) {
                let message = "a value of a PLC enum has no fields";
                return Err(Error::new(variant.span(), message));
            }
            let common = Common::parse_value(&variant.attrs)?;
            let (ident, name) = (&variant.ident, names.add(&common, &variant.ident)?);
            let extras = extras(&common);
            calls.push(if extras.is_empty() {
                quote!(.value(#name, Self::#ident as i128))
            } else {
                quote!(.value_with(#name, Self::#ident as i128, |o| o #extras))
            });
        }
        let attributes = attributes(&self.options.common.attributes);
        Ok(Description {
            body: quote!(f.enumeration::<#base>() #attributes #(#calls)* .finish()),
            layout: quote!(<#base as #krate::AdsType>::LAYOUT),
        })
    }
}

/// Calls for the comment and the attributes of a field or value.
pub fn extras(common: &Common) -> TokenStream {
    let comment = &common.comment;
    let comment = (!comment.is_empty()).then(|| quote!(.comment(#comment)));
    let attributes = attributes(&common.attributes);
    quote!(#comment #attributes)
}

pub fn attributes(attributes: &[PlcAttribute]) -> TokenStream {
    let calls = attributes
        .iter()
        .map(|(name, value)| quote!(.attribute(#name, #value)));
    quote!(#(#calls)*)
}

/// `i16` for `#[repr(i16)]`. `None` if there is only something like `#[repr(C)]`.
fn integer_repr(attributes: &[Attribute]) -> Result<Option<Ident>> {
    for attribute in attributes {
        if !attribute.path().is_ident("repr") {
            continue;
        }
        let words =
            attribute.parse_args_with(Punctuated::<syn::Meta, Token![,]>::parse_terminated)?;
        for word in words {
            let path: &Path = word.path();
            if let Some(ident) = path.get_ident()
                && ident.to_string().starts_with(['i', 'u'])
            {
                return Ok(Some(ident.clone()));
            }
        }
    }
    Ok(None)
}
