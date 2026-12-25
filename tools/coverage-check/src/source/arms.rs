//! Splits macros that pick what to compile into their arms.

use super::{attributes, lines, Span};
use crate::condition::Condition;
use proc_macro2::{Group, TokenStream, TokenTree};
use quote::ToTokens;
use syn::{
    parse::{Parse, ParseStream, Parser},
    spanned::Spanned,
    token::Brace,
    Attribute, Block, Expr, Macro, Path, Stmt, Token,
};

/// Code that a macro compiles under some condition.
pub(super) struct Arm {
    /// From the condition to the end of the code.
    pub(super) span: Span,
    /// What has to hold for the arm to be compiled.
    pub(super) condition: Condition,
    code: TokenStream,
}

impl Arm {
    /// The code as statements.
    pub(super) fn statements(&self) -> syn::Result<Vec<Stmt>> {
        Block::parse_within.parse2(self.code.clone())
    }

    /// The code as items of one kind, such as those in an impl.
    pub(super) fn items<T: Parse>(&self) -> syn::Result<Vec<T>> {
        let parse = |input: ParseStream| {
            let mut items = Vec::new();
            while !input.is_empty() {
                items.push(input.parse()?);
            }
            Ok(items)
        };
        parse.parse2(self.code.clone())
    }
}

/// Whether this macro picks what to compile: `cfg_select!`, `cfg_if!` and
/// those in a module called `cfg`, such as Bevy's `cfg::switch!`.
pub(super) fn is_conditional(path: &Path) -> bool {
    let names: Vec<_> = path.segments.iter().map(|part| &part.ident).collect();
    match names.as_slice() {
        // It declares such a macro.
        [.., name] if *name == "define_alias" => false,
        [.., module, _] if *module == "cfg" => true,
        [.., name] => *name == "cfg_select" || *name == "cfg_if",
        [] => false,
    }
}

/// The arms of such a macro.
pub(super) fn arms(mac: &Macro) -> syn::Result<Vec<Arm>> {
    let mut code = mac.tokens.clone();
    let trees: Vec<_> = code.clone().into_iter().collect();
    // A second pair of braces makes the result a value.
    if let [TokenTree::Group(inner)] = trees.as_slice() {
        code = inner.stream();
    }
    let name = mac.path.segments.last().map(|part| part.ident.to_string());
    let alias = Condition::read(mac.path.to_token_stream());
    let has_arrows = matches!(name.as_deref(), Some("cfg_select" | "switch"));
    let starts_with_if = matches!(trees.first(), Some(TokenTree::Ident(first)) if first == "if");
    let mut arms = match () {
        // Only asks for the condition, like `cfg!`.
        () if trees.is_empty() => Vec::new(),
        () if has_arrows => arms_with_arrows.parse2(code)?,
        () if starts_with_if => (|input: ParseStream| arms_of_if(input, &alias)).parse2(code)?,
        () => vec![Arm {
            span: lines(mac),
            condition: alias,
            code,
        }],
    };
    // An arm is only picked if none of those before it is.
    let mut earlier = Vec::new();
    for arm in &mut arms {
        let own = arm.condition.clone();
        let mut all = earlier.clone();
        all.push(own.clone());
        arm.condition = Condition::all(all);
        earlier.push(own.negated());
    }
    Ok(arms)
}

/// Reads `condition => { code }` and `condition => code,`.
fn arms_with_arrows(input: ParseStream) -> syn::Result<Vec<Arm>> {
    let mut arms = Vec::new();
    while !input.is_empty() {
        let first = input.span().start().line;
        let condition = if input.peek(Token![#]) {
            condition_of(input)?
        } else {
            let mut condition = TokenStream::new();
            while !input.peek(Token![=>]) {
                condition.extend([input.parse::<TokenTree>()?]);
            }
            match condition.to_string().as_str() {
                "_" => Condition::ALWAYS,
                _ => Condition::read(condition),
            }
        };
        input.parse::<Token![=>]>()?;
        let (code, last) = if input.peek(Brace) {
            braces(input)?
        } else {
            let code: Expr = input.parse()?;
            let last = code.span().end().line;
            (code.into_token_stream(), last)
        };
        input.parse::<Option<Token![,]>>()?;
        arms.push(Arm {
            span: Span { first, last },
            condition,
            code,
        });
    }
    Ok(arms)
}

/// Reads `if { code } else { code }`, with or without `#[cfg(...)]` after each
/// `if`. Without it, `alias` is the condition.
fn arms_of_if(input: ParseStream, alias: &Condition) -> syn::Result<Vec<Arm>> {
    let mut arms = Vec::new();
    while !input.is_empty() {
        let first = input.span().start().line;
        input.parse::<Option<Token![else]>>()?;
        let has_if = input.parse::<Option<Token![if]>>()?.is_some();
        let condition = match has_if {
            true if input.peek(Token![#]) => condition_of(input)?,
            true => alias.clone(),
            false => Condition::ALWAYS,
        };
        let (code, last) = braces(input)?;
        arms.push(Arm {
            span: Span { first, last },
            condition,
            code,
        });
    }
    Ok(arms)
}

fn condition_of(input: ParseStream) -> syn::Result<Condition> {
    let attrs = input.call(Attribute::parse_outer)?;
    Ok(attributes::condition(attrs.iter().map(|attr| &attr.meta)))
}

/// Code in braces, and the line of the last one.
fn braces(input: ParseStream) -> syn::Result<(TokenStream, usize)> {
    let group: Group = input.parse()?;
    Ok((group.stream(), group.span_close().end().line))
}
