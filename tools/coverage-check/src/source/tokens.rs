//! Finds code in the tokens of a macro, which `syn` doesn't parse.

use super::{attributes, Span};
use crate::condition::Condition;
use proc_macro2::{Delimiter, Ident, TokenStream, TokenTree};
use syn::Meta;

/// Whether a macro of this name turns code into data, and doesn't compile it
/// where it is.
pub(super) fn is_quoting(name: &Ident) -> bool {
    let names = "quote quote_spanned parse_quote parse_quote_spanned stringify";
    names.split(' ').any(|quoting| name == quoting)
}

/// A function in the tokens of a macro.
pub(super) struct Function {
    pub(super) span: Span,
    /// The function's name, with a `$` if the macro is given it.
    pub(super) name: String,
    /// What its attributes say, without what the macro does.
    pub(super) condition: Condition,
}

/// The functions with a body in these tokens.
pub(super) fn functions(tokens: TokenStream) -> Vec<Function> {
    let mut found = Vec::new();
    let mut streams = vec![tokens];
    while let Some(stream) = streams.pop() {
        let trees: Vec<_> = stream.into_iter().collect();
        for start in 0..trees.len() {
            if is_word(&trees[start], "fn") {
                found.extend(function(&trees, start));
            }
        }
        for (index, tree) in trees.iter().enumerate() {
            if let TokenTree::Group(group) = tree
                && !are_quoting(&trees[..index])
            {
                streams.push(group.stream());
            }
        }
    }
    found.sort_by_key(|function: &Function| function.span.first);
    found
}

/// Whether the rules of a `macro_rules!` have branches outside of functions, or
/// conditions. Reports count such code where the macro is called, but the
/// functions line by line.
pub(super) fn hides_code(rules: TokenStream) -> bool {
    let functions = functions(rules.clone());
    let trees: Vec<_> = rules.into_iter().collect();
    // What comes before `=>` isn't code.
    let bodies = trees.windows(3).filter_map(|trees| match trees {
        [equals, greater, TokenTree::Group(body)] => {
            (is_punct(equals, '=') && is_punct(greater, '>')).then(|| body.stream())
        }
        _ => None,
    });
    let mut streams: Vec<_> = bodies.collect();
    while let Some(stream) = streams.pop() {
        for tree in stream {
            let line = tree.span().start().line;
            let is_in_function = || {
                functions
                    .iter()
                    .any(|function| function.span.contains(line))
            };
            match tree {
                TokenTree::Group(group) => streams.push(group.stream()),
                TokenTree::Ident(word) if is_conditional(&word) => return true,
                TokenTree::Ident(word) if is_branching(&word) && !is_in_function() => return true,
                _ => {}
            }
        }
    }
    false
}

/// Of `for`, only loops have `in`.
fn is_branching(word: &Ident) -> bool {
    ["if", "else", "match", "while", "in"]
        .iter()
        .any(|other| word == other)
}

fn is_conditional(word: &Ident) -> bool {
    ["cfg", "cfg_attr", "cfg_if", "cfg_select"]
        .iter()
        .any(|other| word == other)
}

/// Whether what follows these tokens is the argument of a quoting macro.
fn are_quoting(before: &[TokenTree]) -> bool {
    match before {
        [.., TokenTree::Ident(name), bang] => is_punct(bang, '!') && is_quoting(name),
        _ => false,
    }
}

/// The function whose `fn` is the token at `start`. `None` for types such as
/// `fn(u32)`, and for functions without a body of their own.
fn function(trees: &[TokenTree], start: usize) -> Option<Function> {
    let (before, trees) = trees.split_at(start);
    let name = name(trees)?;
    let mut body = None;
    for (index, tree) in trees.iter().enumerate().skip(1) {
        match tree {
            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => {
                body = Some(group);
                break;
            }
            // Another function starts here, not just a type like `fn(u32)`.
            tree if is_word(tree, "fn") && self::name(&trees[index..]).is_some() => break,
            tree if is_punct(tree, ';') => break,
            _ => {}
        }
    }
    let body = body?;
    let first = trees[0].span().start().line;
    Some(Function {
        span: Span::new(first, body.span_close().end().line),
        name,
        condition: condition(before),
    })
}

/// The condition of the attributes at the end of these tokens. Between them and
/// `fn` there can be words like `pub(crate) unsafe extern "C"`.
fn condition(mut before: &[TokenTree]) -> Condition {
    let mut found: Vec<Meta> = Vec::new();
    loop {
        before = match before {
            [rest @ .., hash, TokenTree::Group(group)] if is_punct(hash, '#') => {
                // Whatever isn't an attribute belongs to the macro.
                found.extend(syn::parse2(group.stream()));
                rest
            }
            [rest @ .., TokenTree::Ident(_) | TokenTree::Literal(_)] => rest,
            [rest @ .., TokenTree::Group(group)] if group.delimiter() == Delimiter::Parenthesis => {
                rest
            }
            _ => return attributes::condition(found.iter().rev()),
        };
    }
}

/// The name after `fn`, the first of these tokens.
fn name(trees: &[TokenTree]) -> Option<String> {
    match (trees.get(1)?, trees.get(2)?) {
        (TokenTree::Ident(name), _) => Some(name.to_string()),
        (dollar, TokenTree::Ident(name)) if is_punct(dollar, '$') => Some(format!("${name}")),
        _ => None,
    }
}

fn is_word(tree: &TokenTree, word: &str) -> bool {
    matches!(tree, TokenTree::Ident(ident) if ident == word)
}

fn is_punct(tree: &TokenTree, character: char) -> bool {
    matches!(tree, TokenTree::Punct(punct) if punct.as_char() == character)
}
