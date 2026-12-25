//! Compares source files with a report.

use crate::{
    crates::Crates,
    error::Error,
    evidence::{self, Verdict},
    lcov::{self, Lines, Report},
    source::{Source, Span},
    sources,
};
use alloc::collections::{BTreeMap, BTreeSet};
use serde::Deserialize;
use std::path::Path;

/// What is wrong with code, and so which kind of exception it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Compiled, but never executed. An exception claims that no test can
    /// reach it.
    Unreachable,
    /// Not compiled in any run.
    NotCompiled,
    /// Not compiled in any run for certain, but the reports can't tell. An
    /// exception says how to know that it's covered or needs no test.
    Unclear,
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

/// A report with what held in the builds that it is from.
pub struct Measured {
    /// The report's path, for messages.
    pub name: String,
    /// The report itself.
    pub report: Report,
    /// What held in each build of each crate.
    pub builds: BTreeMap<String, Vec<BTreeSet<String>>>,
}

/// Checks all files of the crates, but for test modules.
pub fn check(root: &Path, crates: &Crates, reports: &[Measured]) -> Result<CheckedFiles, Error> {
    let mut files = CheckedFiles::new();
    for (path, source) in sources::read(root, crates)? {
        let mut lines = Lines::new();
        // The best verdict of any report on each piece.
        let mut verdicts = vec![Verdict::NotCompiled; source.pieces.len()];
        for measured in reports {
            let (of_report, judged) = measured.judge(&path, &source, crates)?;
            lcov::add(&mut lines, of_report);
            for (best, verdict) in verdicts.iter_mut().zip(judged) {
                *best = verdict.max(*best);
            }
        }
        files.insert(
            path.clone(),
            CheckedFile::new(path, source, lines, &verdicts),
        );
    }
    Ok(files)
}

impl Measured {
    /// The verdict on each piece of a file, and the lines without those of
    /// tests and of pieces that weren't compiled or might not have been.
    fn judge(
        &self,
        path: &str,
        source: &Source,
        crates: &Crates,
    ) -> Result<(Lines, Vec<Verdict>), Error> {
        let mut lines = self.report.files.get(path).cloned().unwrap_or_default();
        let length = source.lines.len();
        if lines.range(length + 1..).next().is_some() {
            return Err(Error::Mismatch(format!(
                "{path} has {length} lines, but {} mentions more, so it is from another commit",
                self.name
            )));
        }
        let owner = crates.owner(path).unwrap_or_default();
        let builds = self.builds.get(&owner).map_or(&[][..], Vec::as_slice);
        if builds.is_empty() && !lines.is_empty() {
            return Err(Error::Mismatch(format!(
                "{} has lines of {path}, but its record has no build of {owner}. \
                 Measure again after `cargo llvm-cov clean`",
                self.name
            )));
        }
        let verdicts = evidence::judge(source, &lines, builds);
        let pieces = source.pieces.iter().zip(&verdicts);
        let left_out = pieces.filter(|(_, verdict)| **verdict != Verdict::Compiled);
        let left_out: Vec<_> = left_out.map(|(piece, _)| piece.span).collect();
        let spans = left_out.iter().chain(&source.tests);
        lines.retain(|line, _| !spans.clone().any(|span| span.contains(*line)));
        Ok((lines, verdicts))
    }
}

impl CheckedFile {
    fn new(path: String, source: Source, lines: Lines, verdicts: &[Verdict]) -> Self {
        let mut findings = not_compiled(&source, verdicts);
        let uncovered = lines.iter().filter(|(_, count)| **count == 0);
        findings.extend(uncovered.map(|(line, _)| Finding {
            span: Span::new(*line, *line),
            kind: Kind::Unreachable,
        }));
        findings.sort_by_key(|finding| finding.span.first);
        Self {
            path,
            source,
            lines,
            findings,
            excused: 0,
        }
    }

    /// Describes a finding in one line.
    pub fn describe(&self, finding: Finding) -> String {
        let problem = match finding.kind {
            Kind::Unreachable => "uncovered",
            Kind::NotCompiled => "not compiled",
            Kind::Unclear => "maybe not compiled",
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
        let condition = match self.source.condition(finding.span).as_str() {
            "" => String::new(),
            condition => format!(" if {condition}"),
        };
        let code = self.source.lines[first - 1].trim();
        let hash = self.source.hash(finding.span);
        let hash = hash.map_or_else(String::new, |hash| format!(" (blake3 {hash})"));
        format!(
            "{}:{lines}: {problem} in {place}{condition}: {code}{hash}",
            self.path
        )
    }
}

/// The outermost pieces of code that no report shows to be compiled.
fn not_compiled(source: &Source, verdicts: &[Verdict]) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut last_line = 0;
    for (piece, verdict) in source.pieces.iter().zip(verdicts) {
        let kind = match verdict {
            Verdict::Compiled => continue,
            _ if piece.span.last <= last_line => continue,
            Verdict::NotCompiled => Kind::NotCompiled,
            Verdict::Unclear => Kind::Unclear,
        };
        last_line = piece.span.last;
        findings.push(Finding {
            span: piece.span,
            kind,
        });
    }
    findings
}
