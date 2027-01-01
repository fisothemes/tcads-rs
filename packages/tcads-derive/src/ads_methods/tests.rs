use super::expand;
use quote::quote;
use syn::{ItemImpl, parse_quote};

#[track_caller]
fn assert_error(input: ItemImpl, message: &str) {
    let output = expand(&quote!(), input, &quote!(::tcads_core)).to_string();
    assert!(output.contains("compile_error"), "no error: {output}");
    assert!(output.contains(message), "another error: {output}");
}

#[test]
fn lists_need_a_length() {
    assert_error(
        parse_quote! { impl A { fn sum(data: &[i32]) {} } },
        "needs to know how long the list is",
    );
    let message = "there is no input `count` before the list";
    assert_error(
        parse_quote! { impl A { fn sum(n: u32, #[ads_type(length_is = count)] data: &[i32]) {} } },
        message,
    );
    // TwinCAT ignores the attribute if the length comes later
    assert_error(
        parse_quote! { impl A { fn sum(#[ads_type(length_is = count)] data: &[i32], count: u32) {} } },
        message,
    );
    assert_error(
        parse_quote! {
            impl A {
                fn sum(#[ads_type(out)] count: &mut u32, #[ads_type(length_is = count)] data: &[i32]) {}
            }
        },
        message,
    );
    assert_error(
        parse_quote! { impl A { fn sum(count: u32, #[ads_type(length_is = count)] data: i32) {} } },
        "only a list can have a length",
    );
    assert_error(
        parse_quote! {
            impl A { fn sum(count: u32, #[ads_type(length_is = count)] rows: &[[i32; 3]]) {} }
        },
        "such as `struct Row([i32; 3])`",
    );
}

#[test]
fn functions_that_a_plc_cannot_have() {
    assert_error(
        parse_quote! { impl A { fn a<T>(a: T) {} } },
        "no generic parameters",
    );
    assert_error(
        parse_quote! { impl A { fn a((a, b): (i16, i16)) {} } },
        "needs a name",
    );
    assert_error(
        parse_quote! { impl A { fn größe() {} } },
        "does not accept the name `größe`",
    );
    assert_error(
        parse_quote! { impl A { fn start() {} #[ads_type(name = "Start")] fn other() {} } },
        "`start` and `Start` are the same name",
    );
    assert_error(
        parse_quote! { impl A { fn a(speed: i16, Speed: i16) {} } },
        "`speed` and `Speed` are the same name",
    );
    assert_error(parse_quote! { impl Default for A {} }, "without a trait");
}

#[test]
fn wrong_options() {
    assert_error(
        parse_quote! { impl A { fn a(#[ads_type(out)] a: i16) {} } },
        "needs a `&mut`",
    );
    assert_error(
        parse_quote! { impl A { fn a(#[ads_type(persistent)] a: i16) {} } },
        "a parameter does not have this option",
    );
    assert_error(
        parse_quote! { impl A { #[ads_type(out)] fn a() {} } },
        "a method does not have this option",
    );
    assert_error(
        parse_quote! { impl A { #[ads_type(string = 80)] fn a() -> String {} } },
        "write it in `returns(...)`",
    );
    assert_error(
        parse_quote! { impl A { #[ads_type(returns(name = "a"))] fn a() -> i16 { 0 } } },
        "a return value does not have this option",
    );
    let output = expand(
        &quote!(name = "a"),
        parse_quote!(impl A {}),
        &quote!(::tcads_core),
    );
    assert!(
        output
            .to_string()
            .contains("put the options on the methods")
    );
}

/// The options have to go away even after an error, because the compiler does not know them.
#[test]
fn the_functions_stay_without_the_options() {
    for input in [
        quote!(impl A { /** A */ #[ads_type(name = "B")] #[inline] fn a(/** B */ #[ads_type(as = WORD)] a: u16) {} }),
        quote!(impl A { #[ads_type(wrong)] fn a(#[ads_type(wrong)] a: u16) {} }),
    ] {
        let input = syn::parse2(input).unwrap();
        let output = expand(&quote!(), input, &quote!(::tcads_core)).to_string();
        assert!(!output.contains("ads_type ("), "{output}");
        assert!(output.contains("fn a (a : u16) { }"), "{output}");
    }
}
