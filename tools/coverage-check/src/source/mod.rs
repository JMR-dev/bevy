//! Reads from a source file which code a report has to mention.

mod arms;
mod attributes;
mod modules;
mod names;
mod tokens;
mod walk;

#[cfg(test)]
mod tests;

pub use modules::Module;
pub(crate) use names::compact;

use crate::{condition::Condition, error::Error};
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::spanned::Spanned;

/// How deep brackets may be nested. Parsing and walking recurse as deep as
/// the code is nested, and this keeps them far from the end of the stack.
const MOST_NESTED: usize = 128;

/// How many lines an exception has to quote before a hash of them will do.
const LONGEST_QUOTE: usize = 30;

/// Lines of a file, counted from 1, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// The first line.
    pub first: usize,
    /// The last line.
    pub last: usize,
}

impl Span {
    /// The lines from the first to the last one.
    pub fn new(first: usize, last: usize) -> Self {
        Self { first, last }
    }

    /// Whether the line is one of these.
    pub fn contains(self, line: usize) -> bool {
        (self.first..=self.last).contains(&line)
    }
}

/// The lines from the first to the last of these tokens.
fn lines(tokens: &impl ToTokens) -> Span {
    let span = tokens.span();
    Span::new(span.start().line, span.end().line)
}

/// Hashes lines without their indentation.
fn hash(lines: &[impl AsRef<str>]) -> String {
    let lines: Vec<_> = lines.iter().map(|line| line.as_ref().trim()).collect();
    blake3::hash(lines.join("\n").as_bytes()).to_string()
}

/// Refuses code whose brackets are nested too deep. Code that can't even be
/// split into tokens passes, since parsing refuses it without going deep.
fn check_nesting(path: &str, text: &str) -> Result<(), Error> {
    let mut streams = vec![(text.parse::<TokenStream>().unwrap_or_default(), 0)];
    while let Some((stream, depth)) = streams.pop() {
        for tree in stream {
            let TokenTree::Group(group) = tree else {
                continue;
            };
            if depth == MOST_NESTED {
                let line = group.span_open().start().line;
                let problem = format!("more than {MOST_NESTED} nested brackets");
                return Err(Error::malformed(path, line, problem));
            }
            streams.push((group.stream(), depth + 1));
        }
    }
    Ok(())
}

/// Code that has to be compiled or have an exception.
#[derive(Clone, Debug)]
pub struct Piece {
    /// Its lines, with those of its own condition.
    pub span: Span,
    /// What has to hold for it to be compiled.
    pub condition: Condition,
    /// Whether an expression around it can give its lines a count though it
    /// wasn't compiled.
    pub can_be_wrapped: bool,
}

/// What the check needs to know about one source file.
#[derive(Debug, Default)]
pub struct Source {
    /// The file's lines.
    pub lines: Vec<String>,
    /// Functions, and conditional code inside them. In the file's order, so
    /// that a function comes before what is inside it.
    pub pieces: Vec<Piece>,
    /// Code that is only compiled for tests.
    pub tests: Vec<Span>,
    /// The modules in files of their own that this one declares.
    pub modules: Vec<Module>,
    /// Macros with code that reports only count where they are called, and
    /// their lines.
    pub hiding_macros: Vec<(usize, String)>,
    /// What the modules around the file need to be compiled.
    condition: Condition,
    /// Functions and other items with their names.
    places: Vec<(Span, String)>,
}

impl Source {
    /// Parses the file at `path`, a path in the repository.
    pub fn parse(path: &str, text: &str) -> Result<Self, Error> {
        check_nesting(path, text)?;
        let file = syn::parse_file(text).map_err(|error| {
            let line = error.span().start().line;
            Error::malformed(path, line, error.to_string())
        })?;
        let mut source = walk::walk(&file, path)
            .map_err(|(line, problem)| Error::malformed(path, line, problem))?;
        source.lines = text.lines().map(str::to_owned).collect();
        Ok(source)
    }

    /// What has to hold for the code at these lines to be compiled, with what
    /// is around it. Empty if it always is.
    pub fn condition(&self, span: Span) -> String {
        let around =
            |piece: &&Piece| piece.span.contains(span.first) && piece.span.contains(span.last);
        let pieces = self.pieces.iter().rev().filter(around);
        let innermost = pieces.min_by_key(|piece| piece.span.last - piece.span.first);
        match innermost.map_or(&self.condition, |piece| &piece.condition) {
            always if *always == Condition::ALWAYS => String::new(),
            condition => condition.to_string(),
        }
    }

    /// A hash for code that is too long to be quoted.
    pub fn hash(&self, span: Span) -> Option<String> {
        let lines = &self.lines[span.first - 1..span.last];
        (lines.len() > LONGEST_QUOTE).then(|| hash(lines))
    }

    /// Notes what the modules around the file need to be compiled.
    pub fn require(&mut self, condition: &Condition) {
        self.condition = condition.clone();
        for piece in &mut self.pieces {
            let own = piece.condition.clone();
            piece.condition = Condition::all(vec![condition.clone(), own]);
        }
    }

    /// The name of the innermost function or item around a line, such as
    /// `Srgba::from_hex`. Empty outside of all items.
    pub fn place(&self, line: usize) -> &str {
        // Inner items come later, and win if they are on the same lines.
        self.places
            .iter()
            .rev()
            .filter(|(span, _)| span.contains(line))
            .min_by_key(|(span, _)| span.last - span.first)
            .map_or("", |(_, name)| name)
    }
}
