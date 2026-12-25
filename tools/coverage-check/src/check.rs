//! Compares source files with a report.

use crate::{
    crates::Crates,
    error::Error,
    lcov::{Lines, Report},
    source::{Module, Source, Span},
};
use alloc::collections::{BTreeMap, BTreeSet};
use serde::Deserialize;
use std::{fs, path::Path};

/// What is wrong with code, and so which kind of exception it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Compiled, but never executed. An exception claims that no test can
    /// reach it.
    Unreachable,
    /// Not compiled in any run, so the reports don't mention it.
    NotCompiled,
}

/// Code that needs a test or an exception.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The line, or the lines of code that wasn't compiled.
    pub span: Span,
    /// What is wrong with it.
    pub kind: Kind,
}

/// A source file with what is wrong in it.
#[derive(Debug)]
pub struct CheckedFile {
    /// The file's path in the repository.
    pub path: String,
    /// The file itself.
    pub source: Source,
    /// What the report says about its lines, without those of tests.
    pub lines: Lines,
    /// What is wrong, in the file's order.
    pub findings: Vec<Finding>,
    /// How many findings exceptions have excused.
    pub excused: usize,
}

/// Checked files by their path in the repository.
pub type CheckedFiles = BTreeMap<String, CheckedFile>;

/// Checks all files of the crates, but for test modules.
pub fn check(root: &Path, crates: &Crates, mut report: Report) -> Result<CheckedFiles, Error> {
    let mut sources = BTreeMap::new();
    for path in crates.iter().flat_map(|(_, files)| files) {
        let full = root.join(path);
        let text = fs::read_to_string(&full).map_err(Error::unreadable(&full))?;
        sources.insert(path.clone(), Source::parse(path, &text)?);
    }
    let test_files = test_files(&sources);
    sources
        .into_iter()
        .filter(|(path, _)| !test_files.contains(path))
        .map(|(path, source)| {
            let lines = report.remove(&path).unwrap_or_default();
            Ok((path.clone(), CheckedFile::new(&path, source, lines)?))
        })
        .collect()
}

/// The files that only declarations for tests lead to. Files that nothing
/// declares, such as a crate's `lib.rs`, are normal code.
fn test_files(sources: &BTreeMap<String, Source>) -> BTreeSet<String> {
    let declarations = |path: &String| sources[path].modules.iter();
    let existing = |module: &Module| {
        let files = module.files.iter();
        files
            .filter(|file| sources.contains_key(*file))
            .cloned()
            .collect::<Vec<_>>()
    };
    let mut only_tests: BTreeSet<_> = sources
        .keys()
        .flat_map(declarations)
        .flat_map(existing)
        .collect();
    let undeclared = sources.keys().filter(|path| !only_tests.contains(*path));
    let mut normal: Vec<_> = undeclared.cloned().collect();
    while let Some(path) = normal.pop() {
        let modules = declarations(&path).filter(|module| !module.is_test);
        // Each file is taken out once, so this ends.
        for file in modules.flat_map(existing) {
            if only_tests.remove(&file) {
                normal.push(file);
            }
        }
    }
    only_tests
}

impl CheckedFile {
    /// Checks a file. `lines` is empty if no report mentions it.
    pub fn new(path: &str, source: Source, mut lines: Lines) -> Result<Self, Error> {
        let length = source.lines.len();
        if let Some((line, _)) = lines.last_key_value().filter(|(line, _)| **line > length) {
            return Err(Error::Mismatch(format!(
                "{path} has {length} lines, but a report mentions line {line}, \
                 so it is from another commit"
            )));
        }
        lines.retain(|line, _| !source.is_test(*line));
        let mut findings = not_compiled(&source, &lines);
        let uncovered = lines.iter().filter(|(_, executed)| !**executed);
        findings.extend(uncovered.map(|(line, _)| Finding {
            span: Span {
                first: *line,
                last: *line,
            },
            kind: Kind::Unreachable,
        }));
        findings.sort_by_key(|finding| finding.span.first);
        Ok(Self {
            path: path.to_owned(),
            source,
            lines,
            findings,
            excused: 0,
        })
    }

    /// Describes a finding in one line.
    pub fn describe(&self, finding: Finding) -> String {
        let problem = match finding.kind {
            Kind::Unreachable => "uncovered",
            Kind::NotCompiled => "not compiled",
        };
        let Span { first, last } = finding.span;
        let lines = match last - first {
            0 => first.to_string(),
            _ => format!("{first}-{last}"),
        };
        let place = match self.source.place(first) {
            "" => "no item",
            place => place,
        };
        let code = self.source.lines[first - 1].trim();
        format!("{}:{lines}: {problem} in {place}: {code}", self.path)
    }
}

/// The outermost pieces of code without a single line in the report.
fn not_compiled(source: &Source, lines: &Lines) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut last_line = 0;
    for piece in &source.pieces {
        let is_compiled = lines.range(piece.first..=piece.last).next().is_some();
        if is_compiled || piece.last <= last_line {
            continue;
        }
        last_line = piece.last;
        findings.push(Finding {
            span: *piece,
            kind: Kind::NotCompiled,
        });
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test files among these, given with their content.
    fn test_files_of(files: &[(&str, &str)]) -> Vec<String> {
        let parse = |(path, text): &(&str, &str)| {
            let source = Source::parse(path, text).unwrap();
            ((*path).to_owned(), source)
        };
        let sources = files.iter().map(parse).collect();
        test_files(&sources).into_iter().collect()
    }

    #[test]
    fn a_file_is_test_code_if_only_tests_reach_it() {
        let files = [
            (
                "a/src/lib.rs",
                "mod b; #[cfg(test)] mod c; #[cfg(test)] mod f { mod g; }",
            ),
            ("a/src/b.rs", "mod e;"),
            ("a/src/b/e.rs", ""),
            ("a/src/c.rs", "mod d;"),
            ("a/src/c/d.rs", ""),
            ("a/src/f/g.rs", ""),
            ("a/src/undeclared.rs", ""),
        ];
        let expected = ["a/src/c.rs", "a/src/c/d.rs", "a/src/f/g.rs"];
        assert_eq!(test_files_of(&files), expected);
    }

    #[test]
    fn a_normal_declaration_wins() {
        let files = [
            (
                "a/src/lib.rs",
                "#[cfg(test)] #[path = \"b.rs\"] mod c; mod b;
                 #[cfg(test)] #[path = \"web.rs\"] mod f;
                 cfg_select! { unix => { mod web; } _ => {} }
                 #[cfg(test)] #[path = \"./x/../d.rs\"] mod e;",
            ),
            ("a/src/b.rs", ""),
            ("a/src/d.rs", ""),
            ("a/src/web.rs", ""),
        ];
        assert_eq!(test_files_of(&files), ["a/src/d.rs"]);
    }
}
