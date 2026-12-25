//! What attributes say about when code is compiled.

use crate::condition::Condition;
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::{parse::Parser, punctuated::Punctuated, Attribute, Meta, Token};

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

/// What has to hold for code with these attributes to be compiled, if they say
/// anything about that.
pub(super) fn condition(attributes: &[Attribute]) -> Option<Condition> {
    let conditions: Vec<_> = attributes
        .iter()
        .filter(|attribute| attribute.path().is_ident("cfg"))
        .filter_map(|attribute| attribute.meta.require_list().ok())
        .map(|list| Condition::read(list.tokens.clone()))
        .collect();
    (!conditions.is_empty()).then_some(Condition::All(conditions))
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

/// The attributes before a statement or expression. `syn` hides those of an
/// expression in whichever part of it comes first, so they are read from the
/// tokens.
pub(super) fn before(code: &impl ToTokens) -> syn::Result<Vec<Attribute>> {
    let read = |input: syn::parse::ParseStream| {
        let attributes = input.call(Attribute::parse_outer)?;
        input.parse::<TokenStream>()?;
        Ok(attributes)
    };
    let tokens = code.to_token_stream();
    let has_attributes = matches!(
        tokens.clone().into_iter().next(),
        Some(TokenTree::Punct(first)) if first.as_char() == '#'
    );
    if has_attributes {
        read.parse2(tokens)
    } else {
        Ok(Vec::new())
    }
}
