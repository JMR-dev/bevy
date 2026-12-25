//! Reads LCOV reports and joins them by line.

use crate::error::Error;
use alloc::collections::BTreeMap;
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

/// Whether any run executed each line that a report mentions, by line number.
pub type Lines = BTreeMap<usize, bool>;

/// The lines of each file, by its path in the repository.
pub type Report = HashMap<String, Lines>;

/// Records with nothing the check needs: functions, branches and totals.
const IGNORED: &[&str] = &[
    "TN", "VER", "FN", "FNDA", "FNF", "FNH", "FNL", "FNA", "BRDA", "BRF", "BRH", "LF", "LH",
];

/// Adds the report at `path` to `report`.
///
/// `locate` turns a path from the report into one in the repository, or into
/// `None` for a file that isn't checked.
pub fn read_file(
    path: &Path,
    locate: impl Fn(&str) -> Result<Option<String>, String>,
    report: &mut Report,
) -> Result<(), Error> {
    let file = File::open(path).map_err(Error::unreadable(path))?;
    let name = path.display().to_string();
    read(BufReader::new(file), &name, locate, report)
}

/// The part of a report about one source file.
enum Section {
    /// Between two files.
    None,
    /// A file that isn't checked.
    Skipped,
    /// A file that is, with its path in the repository and its lines so far.
    Checked(String, Lines),
}

fn read(
    mut input: impl BufRead,
    name: &str,
    locate: impl Fn(&str) -> Result<Option<String>, String>,
    report: &mut Report,
) -> Result<(), Error> {
    let mut section = Section::None;
    let mut number = 0;
    let mut text = String::new();
    loop {
        text.clear();
        number += 1;
        let length = input
            .read_line(&mut text)
            .map_err(|error| Error::malformed(name, number, error.to_string()))?;
        if length == 0 {
            break;
        }
        section = read_record(text.trim_end(), section, &locate, report)
            .map_err(|problem| Error::malformed(name, number, problem))?;
    }
    match section {
        Section::None if number > 1 => Ok(()),
        Section::None => Err(Error::malformed(name, number, "the report is empty")),
        _ => Err(Error::malformed(
            name,
            number,
            "the report ends inside a file, so it was cut off",
        )),
    }
}

/// Handles one line, and returns the section that the next one is in.
fn read_record(
    text: &str,
    section: Section,
    locate: impl Fn(&str) -> Result<Option<String>, String>,
    report: &mut Report,
) -> Result<Section, String> {
    let (key, value) = text.split_once(':').unwrap_or((text, ""));
    match (key, section) {
        ("SF", Section::None) => Ok(match locate(value)? {
            Some(path) => Section::Checked(path, Lines::new()),
            None => Section::Skipped,
        }),
        ("SF", _) => Err("a file starts before the last one has ended".to_owned()),
        ("end_of_record", Section::None) => Err("a file ends that never started".to_owned()),
        ("end_of_record", Section::Skipped) => Ok(Section::None),
        ("end_of_record", Section::Checked(path, lines)) => {
            let joined = report.entry(path).or_default();
            for (line, executed) in lines {
                *joined.entry(line).or_default() |= executed;
            }
            Ok(Section::None)
        }
        ("DA", Section::None) => Err("a line without a file".to_owned()),
        ("DA", Section::Checked(path, mut lines)) => {
            let (line, executed) = read_line(value)?;
            *lines.entry(line).or_default() |= executed;
            Ok(Section::Checked(path, lines))
        }
        ("DA", Section::Skipped) => Ok(Section::Skipped),
        (key, section) if IGNORED.contains(&key) => Ok(section),
        _ => Err(format!("unknown record `{text}`")),
    }
}

/// Reads `<line>,<count>`, which may be followed by a checksum.
fn read_line(value: &str) -> Result<(usize, bool), String> {
    let mut fields = value.split(',');
    let line = fields.next().and_then(|field| field.parse().ok());
    let count = fields.next().and_then(|field| field.parse::<u64>().ok());
    match (line, count) {
        (Some(line), Some(count)) if line > 0 => Ok((line, count > 0)),
        _ => Err(format!("`{value}` isn't a line number and a count")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: &str = include_str!("../tests/fixtures/default.lcov");

    fn keep_all(path: &str) -> Result<Option<String>, String> {
        Ok(Some(path.to_owned()))
    }

    fn parse(text: &str) -> Result<Report, Error> {
        let mut report = Report::new();
        read(text.as_bytes(), "a.lcov", keep_all, &mut report)?;
        Ok(report)
    }

    fn problem(text: &str) -> String {
        parse(text).unwrap_err().to_string()
    }

    #[test]
    fn reads_what_cargo_llvm_cov_writes() {
        let report = parse(DEFAULT).unwrap();
        let names = &report["/build/bevy/crates/shapes/names/src/lib.rs"];
        let expected = [
            (4, true),
            (5, true),
            (6, true),
            (7, false),
            (8, true),
            (10, true),
        ];
        assert_eq!(*names, Lines::from(expected));
        assert_eq!(report.len(), 13);
    }

    #[test]
    fn a_line_listed_twice_counts_if_either_count_does() {
        let twice = "SF:a.rs\nDA:3,0\nDA:3,7\nDA:4,7\nDA:4,0\nDA:5,0\nDA:5,0\nend_of_record\n";
        let expected = [(3, true), (4, true), (5, false)];
        assert_eq!(parse(twice).unwrap()["a.rs"], Lines::from(expected));
    }

    #[test]
    fn a_file_listed_twice_is_joined() {
        let twice = "SF:a.rs\nDA:3,0\nend_of_record\nSF:a.rs\nDA:3,1\nDA:4,0\nend_of_record\n";
        let expected = [(3, true), (4, false)];
        assert_eq!(parse(twice).unwrap()["a.rs"], Lines::from(expected));
    }

    #[test]
    fn a_checksum_after_the_count_is_allowed() {
        let report = parse("SF:a.rs\nDA:3,18446744073709551615,abc=\nend_of_record\n").unwrap();
        assert_eq!(report["a.rs"], Lines::from([(3, true)]));
    }

    #[test]
    fn a_report_cut_off_anywhere_is_refused() {
        // Every cut but those right after a whole file.
        for (end, _) in DEFAULT.match_indices('\n') {
            let whole_file = DEFAULT[..end].ends_with("end_of_record");
            assert_eq!(parse(&DEFAULT[..=end]).is_ok(), whole_file, "at {end}");
        }
    }

    #[test]
    fn malformed_records_name_their_line() {
        let cases = [
            ("", "a.lcov:1: the report is empty"),
            ("DA:1,1\n", "a.lcov:1: a line without a file"),
            (
                "end_of_record\n",
                "a.lcov:1: a file ends that never started",
            ),
            (
                "SF:a.rs\nSF:b.rs\n",
                "a.lcov:2: a file starts before the last one has ended",
            ),
            (
                "SF:a.rs\nDA:0,1\n",
                "a.lcov:2: `0,1` isn't a line number and a count",
            ),
            (
                "SF:a.rs\nDA:7\n",
                "a.lcov:2: `7` isn't a line number and a count",
            ),
            (
                "SF:a.rs\nDA:7,-1\n",
                "a.lcov:2: `7,-1` isn't a line number and a count",
            ),
            ("SF:a.rs\nhello\n", "a.lcov:2: unknown record `hello`"),
        ];
        for (text, expected) in cases {
            assert_eq!(problem(text), expected);
        }
    }

    #[test]
    fn text_that_is_not_utf_8_is_refused() {
        let mut report = Report::new();
        let result = read(&b"SF:a.rs\n\xff\n"[..], "a.lcov", keep_all, &mut report);
        assert!(result.unwrap_err().to_string().starts_with("a.lcov:2: "));
    }
}
