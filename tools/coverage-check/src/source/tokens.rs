//! Finds code in the tokens of a macro, which `syn` doesn't parse.

use super::{attributes, Span};
use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use syn::{parse::Parser, Block, Macro, Path, Stmt};

/// Macros that turn code into data and don't compile it where it is.
const QUOTING: &[&str] = &[
    "quote",
    "quote_spanned",
    "parse_quote",
    "parse_quote_spanned",
    "stringify",
];

/// Whether this macro only quotes its arguments.
pub(super) fn is_quoting(path: &Path) -> bool {
    let name = path.segments.last().map(|part| part.ident.to_string());
    name.is_some_and(|name| QUOTING.contains(&name.as_str()))
}

/// A function in the tokens of a macro.
pub(super) struct Function {
    pub(super) span: Span,
    /// The function's name, with a `$` if the macro is given it.
    pub(super) name: String,
    pub(super) is_test: bool,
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

/// Whether what follows these tokens is the argument of a quoting macro.
fn are_quoting(before: &[TokenTree]) -> bool {
    match before {
        [.., TokenTree::Ident(name), bang] if is_punct(bang, '!') => {
            QUOTING.iter().any(|quoting| name == quoting)
        }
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
    let span = Span {
        first: trees[0].span().start().line,
        last: body.span_close().end().line,
    };
    Some(Function {
        span,
        name,
        is_test: end_with_test(before),
    })
}

/// Whether the attributes at the end of these tokens mark test code. Between
/// them and `fn` there can be words like `pub(crate) unsafe extern "C"`.
fn end_with_test(mut before: &[TokenTree]) -> bool {
    loop {
        before = match before {
            [rest @ .., hash, TokenTree::Group(group)] if is_punct(hash, '#') => {
                let content = syn::parse2(group.stream());
                if content.is_ok_and(|content| attributes::means_test(&content)) {
                    return true;
                }
                rest
            }
            [rest @ .., TokenTree::Ident(_) | TokenTree::Literal(_)] => rest,
            [rest @ .., TokenTree::Group(group)] if group.delimiter() == Delimiter::Parenthesis => {
                rest
            }
            _ => return false,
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

/// Code that a macro compiles under some condition.
pub(super) struct Arm {
    pub(super) span: Span,
    /// Empty if the code can't be parsed.
    pub(super) statements: Vec<Stmt>,
}

/// The arms in braces of macros such as `cfg_select!`, `cfg_if!` and Bevy's
/// own `cfg::switch!` and `cfg::std!`. None for other macros.
pub(super) fn conditional_arms(mac: &Macro) -> Vec<Arm> {
    if !is_conditional(&mac.path) {
        return Vec::new();
    }
    let mut trees: Vec<_> = mac.tokens.clone().into_iter().collect();
    // A second pair of braces makes the result a value.
    if let [TokenTree::Group(inner)] = trees.as_slice() {
        trees = inner.stream().into_iter().collect();
    }
    let mut arms = Vec::new();
    let mut start = 0;
    for index in 1..trees.len() {
        if let TokenTree::Group(group) = &trees[index]
            && group.delimiter() == Delimiter::Brace
            && comes_before_arm(&trees[index - 1])
        {
            arms.push(arm(&trees[start], group));
            start = index + 1;
        } else if is_punct(&trees[index], ',') {
            start = index + 1;
        }
    }
    arms
}

/// Whether this macro picks what to compile, such as `cfg_select!`, `cfg_if!`
/// and those in a module called `cfg`.
pub(super) fn is_conditional(path: &Path) -> bool {
    let names: Vec<_> = path.segments.iter().map(|part| &part.ident).collect();
    match names.as_slice() {
        [.., module, _] if *module == "cfg" => true,
        [.., name] => *name == "cfg_select" || *name == "cfg_if",
        [] => false,
    }
}

/// Whether this is the end of `=>` or of `if #[cfg(...)]`, or a bare `if` or
/// `else`.
fn comes_before_arm(tree: &TokenTree) -> bool {
    match tree {
        TokenTree::Punct(_) => is_punct(tree, '>'),
        TokenTree::Group(group) => group.delimiter() == Delimiter::Bracket,
        TokenTree::Ident(word) => word == "if" || word == "else",
        TokenTree::Literal(_) => false,
    }
}

fn arm(start: &TokenTree, group: &Group) -> Arm {
    Arm {
        span: Span {
            first: start.span().start().line,
            last: group.span_close().end().line,
        },
        statements: Block::parse_within
            .parse2(group.stream())
            .unwrap_or_default(),
    }
}

fn is_word(tree: &TokenTree, word: &str) -> bool {
    matches!(tree, TokenTree::Ident(ident) if ident == word)
}

fn is_punct(tree: &TokenTree, character: char) -> bool {
    matches!(tree, TokenTree::Punct(punct) if punct.as_char() == character)
}
