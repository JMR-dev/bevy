//! What attributes say about when code is compiled.

use proc_macro2::TokenStream;
use quote::ToTokens;
use syn::{parse::Parser, punctuated::Punctuated, Attribute, Meta, Stmt, Token};

/// Whether code with these attributes is only compiled for tests.
pub(super) fn is_test_only(attributes: &[Attribute]) -> bool {
    attributes
        .iter()
        .any(|attribute| means_test(&attribute.meta))
}

/// Whether an attribute with this content marks test code.
pub(super) fn means_test(content: &Meta) -> bool {
    match content {
        Meta::Path(path) => path.is_ident("test"),
        Meta::List(list) if list.path.is_ident("cfg") => list.parse_args().is_ok_and(requires_test),
        _ => false,
    }
}

/// Whether some targets or features leave code with these attributes out.
pub(super) fn is_conditional(attributes: &[Attribute]) -> bool {
    attributes
        .iter()
        .any(|attribute| attribute.path().is_ident("cfg"))
}

/// Whether a condition holds in tests only: `test`, `doctest`, or `all` with
/// one of them inside.
fn requires_test(condition: Meta) -> bool {
    let mut required = vec![condition];
    while let Some(condition) = required.pop() {
        if condition.path().is_ident("test") || condition.path().is_ident("doctest") {
            return true;
        }
        if let Meta::List(list) = condition
            && list.path.is_ident("all")
            && let Ok(all) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        {
            required.extend(all);
        }
    }
    false
}

/// The attributes before a statement. `syn` hides those of an expression in
/// whichever part of it comes first, so they are read from the tokens.
pub(super) fn of_statement(statement: &Stmt) -> Vec<Attribute> {
    let read = |input: syn::parse::ParseStream| {
        let attributes = input.call(Attribute::parse_outer)?;
        input.parse::<TokenStream>()?;
        Ok(attributes)
    };
    read.parse2(statement.to_token_stream()).unwrap_or_default()
}
