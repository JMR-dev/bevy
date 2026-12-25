//! The approved exceptions, and which findings they excuse.

use crate::{
    check::{CheckedFile, CheckedFiles, Finding, Kind},
    crates::Crates,
    error::Error,
    source::Span,
};
use serde::Deserialize;
use std::{fs, path::Path};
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
    /// The lines right before the code, if it isn't the only one like it in the
    /// function. They can be covered.
    #[serde(default)]
    pub after: String,
    /// The code, one or several whole lines. Indentation doesn't matter. For
    /// code that isn't compiled, all of it.
    pub code: String,
    /// The hash that the tool prints for code of more than 30 lines that isn't
    /// compiled. `code` then is its first line.
    pub blake3: Option<String>,
    /// How often this code occurs there, all without anything executing it.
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
            None if checked.owner(&exception.file).is_some() => Err("no longer applies".to_owned()),
            None if all.owner(&exception.file).is_some() => Ok(()),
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
            (
                self.blake3.is_some() && self.kind == Kind::Unreachable,
                "`blake3` is only for code that isn't compiled",
            ),
            (
                self.blake3.is_some() && self.code.trim().lines().count() > 1,
                "`code` is only the first line if there is `blake3`",
            ),
        ];
        problems
            .into_iter()
            .find_map(|(applies, problem)| applies.then_some(problem))
    }

    /// Takes the findings that this excuses out of the file. Fails if it
    /// doesn't apply as written.
    fn apply(&self, file: &mut CheckedFile) -> Result<(), String> {
        let quoted = self.quoted(file);
        if quoted.is_empty() {
            return Err("no longer applies, as its code isn't there".to_owned());
        }
        if quoted.len() != self.count {
            let lines: Vec<_> = quoted.iter().map(|span| span.first.to_string()).collect();
            return Err(format!(
                "expected {} times, found {} (line {}), covered or not. \
                 `after` can tell them apart by the lines before",
                self.count,
                quoted.len(),
                lines.join(", ")
            ));
        }
        for span in &quoted {
            self.check_findings(file, *span)?;
        }
        let before = file.findings.len();
        file.findings
            .retain(|finding| !quoted.iter().any(|span| self.excuses(*span, *finding)));
        file.excused += before - file.findings.len();
        Ok(())
    }

    /// Fails if a finding that would be excused is in another function, or has
    /// another condition.
    fn check_place(&self, file: &CheckedFile, finding: Finding) -> Result<(), String> {
        let line = finding.span.first;
        let place = file.source.place(line);
        if place != self.function {
            return Err(format!("also quotes line {line} of {place}"));
        }
        let condition = file.source.condition(finding.span);
        let same = |text: &str| text.split_whitespace().collect::<String>();
        if same(&condition) == same(&self.condition) {
            return Ok(());
        }
        Err(format!(
            "has the condition `{}`, but its code has `{condition}`",
            self.condition
        ))
    }

    /// Fails if these lines have nothing to excuse, or something that was
    /// executed.
    fn check_findings(&self, file: &CheckedFile, quoted: Span) -> Result<(), String> {
        let mut counts = file.lines.range(quoted.first..=quoted.last);
        if let Some((line, _)) = counts.find(|(_, count)| **count > 0) {
            return Err(format!("no longer applies, as tests run line {line}"));
        }
        let of_kind = |finding: &&Finding| {
            let Span { first, last } = finding.span;
            finding.kind == self.kind && first <= quoted.last && quoted.first <= last
        };
        let mut findings = file.findings.iter().filter(of_kind).peekable();
        if findings.peek().is_none() {
            return Err("no longer applies, as nothing of its kind is there".to_owned());
        }
        findings.try_for_each(|finding| {
            if self.excuses(quoted, *finding) {
                return self.check_place(file, *finding);
            }
            let Span { first, last } = finding.span;
            Err(format!(
                "quotes too little of the finding at lines {first}-{last}"
            ))
        })
    }

    fn excuses(&self, quoted: Span, finding: Finding) -> bool {
        let Span { first, last } = finding.span;
        finding.kind == self.kind && quoted.contains(first) && quoted.contains(last)
    }

    /// Where the quoted code is in the function.
    fn quoted(&self, file: &CheckedFile) -> Vec<Span> {
        let trimmed = |text| str::lines(str::trim(text)).map(str::trim);
        let before = trimmed(&self.after).count();
        let text: Vec<_> = trimmed(&self.after).chain(trimmed(&self.code)).collect();
        let source: Vec<_> = file.source.lines.iter().map(|line| line.trim()).collect();
        let windows = source.windows(text.len()).enumerate();
        let spans = windows
            .filter(|(_, window)| *window == text)
            .map(|(index, _)| Span::new(index + before + 1, index + text.len()));
        spans
            .filter(|span| file.source.place(span.first) == self.function)
            .filter_map(|span| self.whole(file, span))
            .collect()
    }

    /// All that is quoted by this code: itself, or what has the hash and starts
    /// there.
    fn whole(&self, file: &CheckedFile, code: Span) -> Option<Span> {
        let Some(expected) = &self.blake3 else {
            return Some(code);
        };
        let mut spans = file.source.pieces.iter().map(|piece| piece.span);
        spans.find(|span| {
            span.first == code.first && file.source.hash(*span).as_ref() == Some(expected)
        })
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
            (
                format!("{ENTRY}blake3 = 'd'"),
                "list.toml:1: `blake3` is only for code that isn't compiled",
            ),
            (
                format!("{ENTRY}blake3 = 'd'")
                    .replace("unreachable", "unclear")
                    .replace("'b()'", "\"b()\\nc()\""),
                "list.toml:1: `code` is only the first line if there is `blake3`",
            ),
        ];
        for (text, expected) in cases {
            let problem = problem(&text);
            assert!(problem.starts_with(expected), "{expected}: {problem}");
        }
    }
}
