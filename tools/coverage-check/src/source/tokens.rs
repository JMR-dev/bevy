//! Finds code in the tokens of a macro, which `syn` doesn't parse.

use super::Span;
use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use syn::{parse::Parser, Block, Macro, Path, Stmt};

/// The functions with a body in these tokens, with their names. A name that
/// the macro is given has a `$`.
pub(super) fn functions(tokens: TokenStream) -> Vec<(Span, String)> {
    let mut found = Vec::new();
    let mut streams = vec![tokens];
    while let Some(stream) = streams.pop() {
        let trees: Vec<_> = stream.into_iter().collect();
        for start in 0..trees.len() {
            if is_word(&trees[start], "fn") {
                found.extend(function(&trees[start..]));
            }
        }
        streams.extend(trees.into_iter().filter_map(|tree| match tree {
            TokenTree::Group(group) => Some(group.stream()),
            _ => None,
        }));
    }
    found.sort_by_key(|(span, _)| span.first);
    found
}

/// The function that starts with the first of these tokens, `fn`. `None` for
/// types such as `fn(u32)`, and for functions without a body of their own.
fn function(trees: &[TokenTree]) -> Option<(Span, String)> {
    let name = match (trees.get(1)?, trees.get(2)?) {
        (TokenTree::Ident(name), _) => name.to_string(),
        (TokenTree::Punct(dollar), TokenTree::Ident(name)) if dollar.as_char() == '$' => {
            format!("${name}")
        }
        _ => return None,
    };
    let body = trees[1..]
        .iter()
        .take_while(|tree| !is_word(tree, "fn") && !is_punct(tree, ';'))
        .find_map(|tree| match tree {
            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => Some(group),
            _ => None,
        })?;
    let span = Span {
        first: trees[0].span().start().line,
        last: body.span_close().end().line,
    };
    Some((span, name))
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

fn is_conditional(path: &Path) -> bool {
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
