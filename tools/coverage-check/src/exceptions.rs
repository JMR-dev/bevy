//! The approved exceptions, and which findings they excuse.

use crate::{
    check::{CheckedFile, CheckedFiles, Finding, Kind},
    crates::Crates,
    error::Error,
    source::Span,
};
use serde::Deserialize;
use std::{fs, ops::Range, path::Path};
use toml::Spanned;

/// One approved exception.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    /// The file's path in the repository.
    pub file: String,
    /// The function or item, as the tool names it.
    pub function: String,
    /// What has to hold for the code to be compiled, as the tool says it. Spaces
    /// don't matter.
    #[serde(default)]
    pub condition: String,
    /// The code, one or several whole lines. Indentation doesn't matter. For
    /// code that isn't compiled, all of it.
    pub code: String,
    /// How often this code occurs there with nothing executing it.
    pub count: usize,
    /// Why nothing executes it.
    pub kind: Kind,
    /// The reason, in words.
    pub reason: String,
    /// Where the entry starts in the list.
    #[serde(skip)]
    pub line: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default)]
    exception: Vec<Spanned<Exception>>,
}

/// Reads the list at `path`.
pub fn read(path: &Path) -> Result<Vec<Exception>, Error> {
    let text = fs::read_to_string(path).map_err(Error::unreadable(path))?;
    parse(&path.display().to_string(), &text)
}

fn parse(path: &str, text: &str) -> Result<Vec<Exception>, Error> {
    let line_at = |offset: usize| text[..offset].matches('\n').count() + 1;
    let list: List = toml::from_str(text).map_err(|error| {
        let line = error.span().map_or(1, |span| line_at(span.start));
        Error::malformed(path, line, error.message())
    })?;
    let entries = list.exception.into_iter().map(|entry| {
        let line = line_at(entry.span().start);
        let exception = Exception {
            line,
            ..entry.into_inner()
        };
        match exception.problem() {
            Some(problem) => Err(Error::malformed(path, line, problem)),
            None => Ok(exception),
        }
    });
    entries.collect()
}

/// Takes the findings that the exceptions excuse out of the files. Returns
/// what is wrong with exceptions for the checked crates that don't apply as
/// written, and with those for no crate at all, each with its line in the list.
pub fn apply(
    list: &[Exception],
    all: &Crates,
    checked: &Crates,
    files: &mut CheckedFiles,
) -> Vec<String> {
    let mut failures = Vec::new();
    for exception in list {
        let result = match files.get_mut(&exception.file) {
            Some(file) => exception.apply(file),
            None if checked.has_folder_of(&exception.file) => Err("no longer applies".to_owned()),
            None if all.has_folder_of(&exception.file) => Ok(()),
            None => Err("is in no crate".to_owned()),
        };
        if let Err(problem) = result {
            failures.push(format!(
                "{}: exception in {} of {} {problem}: {}",
                exception.line,
                exception.function,
                exception.file,
                exception.code.trim().lines().next().unwrap_or_default(),
            ));
        }
    }
    failures
}

impl Exception {
    fn problem(&self) -> Option<&'static str> {
        let problems = [
            (self.code.trim().is_empty(), "`code` is empty"),
            (self.reason.trim().is_empty(), "`reason` is empty"),
            (self.count == 0, "`count` is 0"),
        ];
        problems
            .into_iter()
            .find_map(|(applies, problem)| applies.then_some(problem))
    }

    /// Takes the findings that this excuses out of the file. Fails if it
    /// doesn't apply as written.
    fn apply(&self, file: &mut CheckedFile) -> Result<(), String> {
        let occurrences = self.occurrences(file);
        if occurrences.is_empty() {
            return Err(self.why_not(file));
        }
        for lines in &occurrences {
            let span = Span {
                first: lines.start,
                last: lines.end - 1,
            };
            self.check_condition(&file.source.condition(span))?;
        }
        let before = file.findings.len();
        file.findings.retain(|finding| {
            !occurrences
                .iter()
                .any(|lines| self.excuses(lines, *finding))
        });
        file.excused += before - file.findings.len();
        if occurrences.len() == self.count {
            return Ok(());
        }
        let lines: Vec<_> = occurrences.iter().map(|at| at.start.to_string()).collect();
        Err(format!(
            "expected {} times, found {} (line {})",
            self.count,
            occurrences.len(),
            lines.join(", ")
        ))
    }

    fn check_condition(&self, condition: &str) -> Result<(), String> {
        let same = |text: &str| text.split_whitespace().collect::<String>();
        if same(condition) == same(&self.condition) {
            return Ok(());
        }
        let describe = |condition: &str| match condition {
            "" => "without a condition".to_owned(),
            condition => format!("if {condition}"),
        };
        let own = describe(&self.condition);
        Err(match condition {
            "" => format!("is for code {own}, but this is always compiled"),
            condition => format!("is for code {own}, but this is only compiled if {condition}"),
        })
    }

    /// Says why there is nothing to excuse.
    fn why_not(&self, file: &CheckedFile) -> String {
        let quoted = self.quoted(file);
        let mut findings = file.findings.iter();
        let part = findings.find(|finding| {
            let Span { first, last } = finding.span;
            let has_part = |lines: &Range<usize>| lines.start <= last && first < lines.end;
            finding.kind == self.kind && quoted.iter().any(has_part)
        });
        match part {
            Some(Finding { span, .. }) => {
                let Span { first, last } = span;
                format!("has to quote all of lines {first} to {last}")
            }
            None => "no longer applies".to_owned(),
        }
    }

    fn excuses(&self, lines: &Range<usize>, finding: Finding) -> bool {
        let Span { first, last } = finding.span;
        finding.kind == self.kind && lines.contains(&first) && lines.contains(&last)
    }

    /// Where the quoted code is with something to excuse and nothing that was
    /// executed.
    fn occurrences(&self, file: &CheckedFile) -> Vec<Range<usize>> {
        let mut quoted = self.quoted(file);
        quoted.retain(|lines| self.applies(file, lines));
        quoted
    }

    /// Where the quoted code is in the function.
    fn quoted(&self, file: &CheckedFile) -> Vec<Range<usize>> {
        let quoted: Vec<_> = self.code.trim().lines().map(str::trim).collect();
        let source: Vec<_> = file.source.lines.iter().map(|line| line.trim()).collect();
        let starts = source
            .windows(quoted.len())
            .enumerate()
            .filter(|(_, window)| *window == quoted)
            .map(|(index, _)| index + 1);
        starts
            .map(|start| start..start + quoted.len())
            .filter(|lines| file.source.place(lines.start) == self.function)
            .collect()
    }

    fn applies(&self, file: &CheckedFile, lines: &Range<usize>) -> bool {
        let was_executed = file.lines.range(lines.clone()).any(|(_, count)| *count > 0);
        let mut findings = file.findings.iter();
        !was_executed && findings.any(|finding| self.excuses(lines, *finding))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: &str = "[[exception]]\nfile = 'a.rs'\nfunction = 'a'\ncode = 'b()'\ncount = 1\n\
                         kind = 'unreachable'\nreason = 'c'\n";

    fn problem(text: &str) -> String {
        parse("list.toml", text).unwrap_err().to_string()
    }

    #[test]
    fn reads_entries_with_their_lines() {
        let list = parse("list.toml", &format!("# Explanation.\n\n{ENTRY}\n{ENTRY}")).unwrap();
        let lines: Vec<_> = list.iter().map(|entry| entry.line).collect();
        assert_eq!(lines, [3, 11]);
        assert_eq!(list[1].kind, Kind::Unreachable);
    }

    #[test]
    fn incomplete_entries_name_their_line() {
        let second = |from: &str, to: &str| format!("{ENTRY}{}", ENTRY.replace(from, to));
        let cases = [
            (second("'b()'", "' '"), "list.toml:8: `code` is empty"),
            (
                second("reason = 'c'", "reason = ''"),
                "list.toml:8: `reason` is empty",
            ),
            (
                second("count = 1", "count = 0"),
                "list.toml:8: `count` is 0",
            ),
            (second("count = 1", "count = -1"), "list.toml:12: "),
            (
                second("reason = 'c'\n", ""),
                "list.toml:8: missing field `reason`",
            ),
            (
                second("reason", "reasons"),
                "list.toml:14: unknown field `reasons`",
            ),
            (ENTRY.replace("'a.rs'", "'a.rs"), "list.toml:2: "),
        ];
        for (text, expected) in cases {
            let problem = problem(&text);
            assert!(problem.starts_with(expected), "{expected}: {problem}");
        }
    }
}
