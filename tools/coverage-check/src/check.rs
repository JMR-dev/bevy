//! Compares source files with a report.

use crate::{
    crates::Crates,
    error::Error,
    lcov::{Lines, Report},
    source::Source,
};
use alloc::collections::BTreeMap;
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
    /// The line, or the first one of code that wasn't compiled.
    pub line: usize,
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
        sources.insert(path, Source::parse(path, &text)?);
    }
    let test_modules: Vec<_> = sources
        .values()
        .flat_map(|source| source.test_modules.clone())
        .collect();
    let is_test = |path: &str| test_modules.iter().any(|module| is_in_module(path, module));
    sources
        .into_iter()
        .filter(|(path, _)| !is_test(path))
        .map(|(path, source)| {
            let lines = report.remove(path).unwrap_or_default();
            Ok((path.clone(), CheckedFile::new(path, source, lines)?))
        })
        .collect()
}

/// Whether a file is `module.rs` or below the folder `module/`.
fn is_in_module(path: &str, module: &str) -> bool {
    path.strip_prefix(module)
        .is_some_and(|rest| rest == ".rs" || rest.starts_with('/'))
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
            line: *line,
            kind: Kind::Unreachable,
        }));
        findings.sort_by_key(|finding| finding.line);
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
        let place = match self.source.place(finding.line) {
            "" => "no item",
            place => place,
        };
        let code = self.source.lines[finding.line - 1].trim();
        format!(
            "{}:{}: {problem} in {place}: {code}",
            self.path, finding.line
        )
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
            line: piece.first,
            kind: Kind::NotCompiled,
        });
    }
    findings
}
