//! Reads from a source file which code a report has to mention.

mod attributes;
mod names;
mod tokens;
mod walk;

#[cfg(test)]
mod tests;

use crate::error::Error;

/// Lines of a file, counted from 1, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// The first line.
    pub first: usize,
    /// The last line.
    pub last: usize,
}

impl Span {
    /// Whether the line is one of these.
    pub fn contains(self, line: usize) -> bool {
        (self.first..=self.last).contains(&line)
    }
}

/// What the check needs to know about one source file.
#[derive(Debug, Default)]
pub struct Source {
    /// The file's lines.
    pub lines: Vec<String>,
    /// Functions, and conditional statements and match arms inside them.
    /// Compiled ones have at least one line in a report. In the file's order,
    /// so that a function comes before what is inside it.
    pub pieces: Vec<Span>,
    /// Code that is only compiled for tests.
    pub tests: Vec<Span>,
    /// Test modules, by the path that their file would have without `.rs`.
    pub test_modules: Vec<String>,
    /// Functions and other items with their names.
    places: Vec<(Span, String)>,
}

impl Source {
    /// Parses the file at `path`, a path in the repository.
    pub fn parse(path: &str, text: &str) -> Result<Self, Error> {
        let file = syn::parse_file(text).map_err(|error| {
            let line = error.span().start().line;
            Error::malformed(path, line, error.to_string())
        })?;
        let mut source = walk::walk(&file, path);
        source.lines = text.lines().map(str::to_owned).collect();
        Ok(source)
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

    /// Whether the line is only compiled for tests.
    pub fn is_test(&self, line: usize) -> bool {
        self.tests.iter().any(|span| span.contains(line))
    }
}
