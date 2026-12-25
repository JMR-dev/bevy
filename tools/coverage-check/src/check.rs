//! Compares source files with a report.

use crate::{
    condition::Facts,
    crates::Crates,
    error::Error,
    evidence::{self, Verdict},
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

/// What all reports together say about a file: its lines, and for each piece
/// of code the best verdict of any report.
#[derive(Default)]
struct Joined {
    lines: Lines,
    verdicts: Vec<Verdict>,
}

impl Joined {
    fn add(&mut self, lines: Lines, verdicts: Vec<Verdict>) {
        for (line, executed) in lines {
            *self.lines.entry(line).or_default() |= executed;
        }
        self.verdicts.resize(verdicts.len(), Verdict::NotCompiled);
        for (best, verdict) in self.verdicts.iter_mut().zip(verdicts) {
            *best = verdict.max(*best);
        }
    }
}

/// Checks all files of the crates, but for test modules. Each report comes
/// from one build and has a name for messages. Also returns warnings.
pub fn check(
    root: &Path,
    crates: &Crates,
    reports: Vec<(String, Report)>,
) -> Result<(CheckedFiles, Vec<String>), Error> {
    let sources = read_sources(root, crates)?;
    let mut joined: BTreeMap<String, Joined> = BTreeMap::new();
    let mut warnings = Vec::new();
    for (name, mut report) in reports {
        for (path, source) in &sources {
            if let Some(lines) = report.get_mut(path) {
                refuse_other_commit(path, source, lines)?;
                lines.retain(|line, _| !source.is_test(*line));
            }
        }
        let mut facts = learn_facts(crates, &sources, &report);
        if let Some(condition) = facts.contradiction() {
            warnings.push(format!(
                "{name} is from several builds, since `{condition}` both holds and doesn't. \
                 Give each build a report of its own, or conditional code stays unclear"
            ));
        }
        for (crate_name, files) in crates.iter() {
            facts.enter(crate_name);
            for (path, source) in files.iter().filter_map(|path| sources.get_key_value(path)) {
                let mut lines = report.remove(path).unwrap_or_default();
                let verdicts = evidence::judge(&facts, source, &mut lines);
                joined.entry(path.clone()).or_default().add(lines, verdicts);
            }
        }
    }
    let files = sources.into_iter().map(|(path, source)| {
        let joined = joined.remove(&path).unwrap_or_default();
        (path.clone(), CheckedFile::new(path, source, joined))
    });
    Ok((files.collect(), warnings))
}

/// Learns from a report which conditions held in its build.
fn learn_facts(crates: &Crates, sources: &BTreeMap<String, Source>, report: &Report) -> Facts {
    let mut facts = Facts::default();
    // What is learned from one piece can settle another one before it.
    for _ in 0..2 {
        for (crate_name, files) in crates.iter() {
            facts.enter(crate_name);
            for path in files {
                if let (Some(source), Some(lines)) = (sources.get(path), report.get(path)) {
                    evidence::learn(&mut facts, source, lines);
                }
            }
        }
    }
    facts
}

/// A report that mentions lines after a file's end is from another commit.
fn refuse_other_commit(path: &str, source: &Source, lines: &Lines) -> Result<(), Error> {
    let length = source.lines.len();
    match lines.last_key_value() {
        Some((line, _)) if *line > length => Err(Error::Mismatch(format!(
            "{path} has {length} lines, but a report mentions line {line}, \
             so it is from another commit"
        ))),
        _ => Ok(()),
    }
}

/// Parses all files of the crates, and leaves out test modules.
fn read_sources(root: &Path, crates: &Crates) -> Result<BTreeMap<String, Source>, Error> {
    let mut sources = BTreeMap::new();
    for path in crates.iter().flat_map(|(_, files)| files) {
        let full = root.join(path);
        let text = fs::read_to_string(&full).map_err(Error::unreadable(&full))?;
        sources.insert(path.clone(), Source::parse(path, &text)?);
    }
    let test_files = test_files(&sources);
    sources.retain(|path, _| !test_files.contains(path));
    Ok(sources)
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
    fn new(path: String, source: Source, joined: Joined) -> Self {
        let Joined { lines, verdicts } = joined;
        let mut findings = not_compiled(&source, &verdicts);
        let uncovered = lines.iter().filter(|(_, executed)| !**executed);
        findings.extend(uncovered.map(|(line, _)| Finding {
            span: Span {
                first: *line,
                last: *line,
            },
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
        let code = self.source.lines[first - 1].trim();
        format!("{}:{lines}: {problem} in {place}: {code}", self.path)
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
