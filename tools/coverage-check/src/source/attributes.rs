//! What attributes say about when code is compiled.

use crate::condition::Condition;
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::{
    parse::{ParseStream, Parser},
    punctuated::Punctuated,
    AttrStyle, Attribute, Expr, ExprBlock, ExprConst, ExprForLoop, ExprLoop, ExprMatch, ExprUnsafe,
    ExprWhile, Meta, MetaList, Stmt, Token,
};

/// Attributes that change neither whether code is compiled nor whether it is
/// measured, and tools with attributes of their own. `coverage` isn't one of
/// them.
const HARMLESS: &str = "\
    allow clippy cold deny deprecated derive diagnostic doc expect \
    export_name feature forbid global_allocator ignore inline macro_export \
    macro_use must_use no_mangle no_std non_exhaustive panic_handler path \
    proc_macro proc_macro_attribute proc_macro_derive recursion_limit repr \
    rustfmt should_panic target_feature track_caller unsafe warn";

/// What has to hold for code with these attributes to be compiled. Any other
/// attribute may be a macro that does what it wants with the code.
pub(super) fn condition<'a>(attributes: impl IntoIterator<Item = &'a Meta>) -> Condition {
    let conditions = attributes.into_iter().map(|meta| {
        let path = meta.path();
        let name = path.segments.first().map(|part| part.ident.to_string());
        let name = name.unwrap_or_default();
        match (name.as_str(), meta) {
            ("test", Meta::Path(_)) => Condition::Is(name),
            ("cfg", Meta::List(list)) => Condition::read(list.tokens.clone()),
            ("cfg_attr", Meta::List(list)) => of_cfg_attr(list),
            (name, _) if HARMLESS.split_whitespace().any(|other| other == name) => {
                Condition::ALWAYS
            }
            _ => Condition::unknown(),
        }
    });
    Condition::all(conditions.collect())
}

/// The condition of the attributes in `cfg_attr(condition, attributes)`, if the
/// first one holds. Recurses as deep as parentheses are nested, which parsing
/// has limited.
fn of_cfg_attr(list: &MetaList) -> Condition {
    let parts = list.parse_args_with(|input: ParseStream| {
        let first: Condition = input.parse()?;
        input.parse::<Option<Token![,]>>()?;
        let others = Punctuated::<Meta, Token![,]>::parse_terminated(input)?;
        Ok((first, others))
    });
    let Ok((first, others)) = parts else {
        return Condition::unknown();
    };
    let inner = condition(&others);
    if inner == Condition::ALWAYS {
        inner
    } else {
        Condition::Any(vec![first.negated(), inner])
    }
}

/// What has to hold for a file with these attributes at its start. Others there
/// are about the whole crate.
pub(super) fn condition_of_file(attributes: &[Attribute]) -> Condition {
    let of_code = attributes.iter().map(|attribute| &attribute.meta);
    condition(of_code.filter(|meta| {
        let mut names = ["cfg", "cfg_attr", "coverage"].iter();
        names.any(|name| meta.path().is_ident(name))
    }))
}

/// The attributes of a statement.
pub(super) fn of_statement(statement: &Stmt) -> syn::Result<Vec<Attribute>> {
    match statement {
        Stmt::Expr(expression, _) => of_expression(expression),
        _ => before(statement),
    }
}

/// The attributes of an expression, both before it and at the start of its
/// block.
pub(super) fn of_expression(expression: &Expr) -> syn::Result<Vec<Attribute>> {
    let inside = match expression {
        Expr::Block(ExprBlock { attrs, .. })
        | Expr::Const(ExprConst { attrs, .. })
        | Expr::ForLoop(ExprForLoop { attrs, .. })
        | Expr::Loop(ExprLoop { attrs, .. })
        | Expr::Match(ExprMatch { attrs, .. })
        | Expr::Unsafe(ExprUnsafe { attrs, .. })
        | Expr::While(ExprWhile { attrs, .. }) => attrs.as_slice(),
        _ => &[],
    };
    let mut attrs = before(expression)?;
    let is_inside = |attr: &&Attribute| matches!(attr.style, AttrStyle::Inner(_));
    attrs.extend(inside.iter().filter(is_inside).cloned());
    Ok(attrs)
}

/// The attributes before a statement or expression. `syn` hides those of an
/// expression in whichever part of it comes first, so they are read from the
/// tokens.
fn before(code: &impl ToTokens) -> syn::Result<Vec<Attribute>> {
    let tokens = code.to_token_stream();
    let first = tokens.clone().into_iter().next();
    if !matches!(first, Some(TokenTree::Punct(first)) if first.as_char() == '#') {
        return Ok(Vec::new());
    }
    let read = |input: ParseStream| {
        let attributes = input.call(Attribute::parse_outer)?;
        input.parse::<TokenStream>()?;
        Ok(attributes)
    };
    read.parse2(tokens)
}
