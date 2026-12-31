use super::expand;
use quote::quote;
use syn::{DeriveInput, parse_quote};

fn output(input: DeriveInput) -> String {
    expand(&input, &quote!(::tcads_core)).to_string()
}

#[track_caller]
fn assert_error(input: DeriveInput, message: &str) {
    let output = output(input);
    assert!(output.contains("compile_error"), "no error: {output}");
    assert!(output.contains(message), "another error: {output}");
}

#[test]
fn names_that_a_plc_does_not_accept() {
    assert_error(
        parse_quote! { #[ads_type(name = "ST Motor")] struct A {} },
        "does not accept the name `ST Motor`",
    );
    assert_error(
        parse_quote! { struct A { größe: i16 } },
        "does not accept the name `größe`",
    );
    assert_error(
        parse_quote! { struct A { #[ads_type(name = "1st")] a: i16 } },
        "does not accept the name `1st`",
    );
}

#[test]
fn names_that_are_the_same_for_a_plc() {
    let message = "`speed` and `Speed` are the same name";
    assert_error(
        parse_quote! { struct A { speed: i16, #[ads_type(name = "Speed")] other: i16 } },
        message,
    );
    assert_error(
        parse_quote! { #[repr(i16)] enum A { speed, Speed } },
        message,
    );
}

#[test]
fn unknown_and_repeated_options() {
    assert_error(
        parse_quote! { #[ads_type(persistent)] struct A {} },
        "a type does not have this option",
    );
    assert_error(
        parse_quote! { struct A { #[ads_type(pack = 1)] a: i16 } },
        "a field does not have this option",
    );
    assert_error(
        parse_quote! { struct A { #[ads_type(skip, skip)] a: i16 } },
        "already there",
    );
    assert_error(
        parse_quote! { #[ads_type(union, interface)] struct A {} },
        "a type can only be one of these",
    );
    assert_error(
        parse_quote! { #[repr(u8)] enum A { #[ads_type(skip)] B } },
        "can only have `name` and `attribute`",
    );
}

#[test]
fn options_with_wrong_values() {
    assert_error(
        parse_quote! { #[ads_type(pack = 3)] struct A {} },
        "pack modes 0, 1, 2, 4 and 8",
    );
    assert_error(
        parse_quote! { #[ads_type(guid = "123")] struct A {} },
        "write a GUID such as",
    );
    assert_error(
        parse_quote! { struct A { #[ads_type(bounds = 1..3)] a: [i16; 3] } },
        "write both ends",
    );
    assert_error(
        parse_quote! { struct A { #[ads_type(bounds = 1..=3)] a: i16 } },
        "needs an array",
    );
    assert_error(
        parse_quote! { struct A { #[ads_type(string = 3, wstring = 3)] a: String } },
        "only one of",
    );
}

#[test]
fn types_that_a_plc_does_not_have() {
    assert_error(
        parse_quote! { struct A(i16, i16); },
        "a name for each field",
    );
    assert_error(parse_quote! { enum A { B } }, "`#[repr(i16)]`");
    assert_error(parse_quote! { #[repr(C)] enum A { B } }, "`#[repr(i16)]`");
    assert_error(
        parse_quote! { #[repr(i16)] enum A { B(i16) } },
        "has no fields",
    );
    assert_error(parse_quote! { union A { a: i16 } }, "use a struct with");
    assert_error(
        parse_quote! { #[ads_type(tcom_interface)] struct A; },
        "needs its `guid`",
    );
    assert_error(
        parse_quote! { #[ads_type(interface)] struct A { a: i16 } },
        "an interface has no fields",
    );
    assert_error(
        parse_quote! { #[ads_type(methods)] struct A {} },
        "only a `function_block`",
    );
    assert_error(
        parse_quote! { struct A { a: i16, #[ads_type(extends)] b: B } },
        "has to be the first field",
    );
}

/// Serde names are often for another format, so they do not count.
#[test]
fn serde_is_ignored() {
    let with: DeriveInput = parse_quote! {
        #[serde(rename_all = "camelCase")]
        struct A { #[serde(rename = "b", skip)] a: i16 }
    };
    let without: DeriveInput = parse_quote! { struct A { a: i16 } };
    assert_eq!(output(with), output(without));
}
