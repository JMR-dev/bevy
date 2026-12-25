//! Splits macros that pick what to compile into their arms.

use super::{
    lines,
    tokens::{is_punct, is_word},
    Span,
};
use crate::condition::Condition;
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;
use syn::{
    parse::{Parse, ParseStream, Parser},
    Block, Macro, Path, Stmt,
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
    pub(super) fn statements(&self) -> Result<Vec<Stmt>, (usize, syn::Error)> {
        self.parse(Block::parse_within)
    }

    /// The code as items of one kind, such as those in an impl.
    pub(super) fn items<T: Parse>(&self) -> Result<Vec<T>, (usize, syn::Error)> {
        self.parse(|input: ParseStream| {
            let mut items = Vec::new();
            while !input.is_empty() {
                items.push(input.parse()?);
            }
            Ok(items)
        })
    }

    /// Parses the code. An error comes with its line.
    fn parse<T>(&self, parser: impl Parser<Output = T>) -> Result<T, (usize, syn::Error)> {
        parser.parse2(self.code.clone()).map_err(|error| {
            let line = error.span().start().line;
            // An error at the end of the code has no place of its own.
            let is_inside = self.span.contains(line);
            (if is_inside { line } else { self.span.first }, error)
        })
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
pub(super) fn arms(mac: &Macro) -> Vec<Arm> {
    let mut trees: Vec<_> = mac.tokens.clone().into_iter().collect();
    // A second pair of braces makes the result a value.
    if let [TokenTree::Group(inner)] = trees.as_slice() {
        trees = inner.stream().into_iter().collect();
    }
    let name = mac.path.segments.last().map(|part| part.ident.to_string());
    let alias = Condition::read(mac.path.to_token_stream());
    let mut arms = match name.as_deref() {
        Some("cfg_select" | "switch") => arms_with_arrows(&trees),
        _ if trees.first().is_some_and(|first| is_word(first, "if")) => arms_of_if(&trees, &alias),
        // Only asks for the condition, like `cfg!`.
        _ if trees.is_empty() => Vec::new(),
        _ => vec![Arm {
            span: lines(mac),
            condition: alias,
            code: trees.into_iter().collect(),
        }],
    };
    exclude_earlier(&mut arms);
    arms
}

/// An arm is only picked if none of those before it is.
fn exclude_earlier(arms: &mut [Arm]) {
    let mut earlier = Vec::new();
    for arm in arms {
        let own = core::mem::replace(&mut arm.condition, Condition::ALWAYS);
        let mut all = earlier.clone();
        all.push(own.clone());
        arm.condition = Condition::All(all);
        earlier.push(own.negated());
    }
}

/// Splits `condition => { code }` and `condition => code,`.
fn arms_with_arrows(mut trees: &[TokenTree]) -> Vec<Arm> {
    let mut arms = Vec::new();
    while let Some(arrow) = trees
        .windows(2)
        .position(|pair| is_punct(&pair[0], '=') && is_punct(&pair[1], '>'))
    {
        let code = arrow + 2;
        let end = match trees.get(code) {
            Some(tree) if braced(tree).is_some() => code + 1,
            _ => position(trees, code, |tree| is_punct(tree, ',')),
        };
        arms.extend(arm(&trees[..end], code, own_condition(&trees[..arrow])));
        // The comma after braces is optional.
        let has_comma = trees.get(end).is_some_and(|tree| is_punct(tree, ','));
        trees = &trees[end + usize::from(has_comma)..];
    }
    arms
}

/// The condition that an arm starts with: `unix`, `#[cfg(unix)]`, or `_`.
fn own_condition(head: &[TokenTree]) -> Condition {
    match head {
        [only] if is_word(only, "_") => Condition::ALWAYS,
        [hash, TokenTree::Group(attribute)] if is_punct(hash, '#') => {
            let content: Vec<_> = attribute.stream().into_iter().collect();
            match content.as_slice() {
                [name, TokenTree::Group(condition)] if is_word(name, "cfg") => {
                    Condition::read(condition.stream())
                }
                _ => Condition::unknown(),
            }
        }
        _ => Condition::read(head.iter().cloned().collect()),
    }
}

/// Splits `if { code } else { code }`, with or without `#[cfg(...)]` after each
/// `if`. Without it, `alias` is the condition.
fn arms_of_if(mut trees: &[TokenTree], alias: &Condition) -> Vec<Arm> {
    let mut arms = Vec::new();
    loop {
        let code = position(trees, 0, |tree| braced(tree).is_some());
        if code == trees.len() {
            return arms;
        }
        let condition = match &trees[..code] {
            [.., last] if is_word(last, "else") => Condition::ALWAYS,
            [.., last] if is_word(last, "if") => alias.clone(),
            [.., hash, attribute] => own_condition(&[hash.clone(), attribute.clone()]),
            _ => Condition::unknown(),
        };
        arms.extend(arm(&trees[..=code], code, condition));
        trees = &trees[code + 1..];
    }
}

/// The first position from `start` on that fits, or else the end.
fn position(trees: &[TokenTree], start: usize, fits: impl Fn(&TokenTree) -> bool) -> usize {
    let found = trees.iter().skip(start).position(fits);
    found.map_or(trees.len(), |offset| start + offset)
}

/// The arm made of these tokens, with its code from the position `code` on.
/// `None` without any code.
fn arm(trees: &[TokenTree], code: usize, condition: Condition) -> Option<Arm> {
    let last = trees.last().filter(|_| code < trees.len())?;
    Some(Arm {
        condition,
        span: Span {
            first: trees[0].span().start().line,
            last: last.span().end().line,
        },
        code: match &trees[code..] {
            [only] => braced(only).unwrap_or_else(|| only.clone().into()),
            several => several.iter().cloned().collect(),
        },
    })
}

/// What is inside a pair of braces.
fn braced(tree: &TokenTree) -> Option<TokenStream> {
    match tree {
        TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => Some(group.stream()),
        _ => None,
    }
}
