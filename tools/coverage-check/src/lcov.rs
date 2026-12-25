//! Reads LCOV reports and joins them by line.

use crate::error::Error;
use alloc::collections::{BTreeMap, BTreeSet};
use std::{collections::HashMap, fs, path::Path};

/// How often each line that a report mentions was executed, by line number.
pub type Lines = BTreeMap<usize, u64>;

/// What a report says.
#[derive(Debug, Default)]
pub struct Report {
    /// The lines of each file, by its path in the repository.
    pub files: HashMap<String, Lines>,
    /// The hashes of the builds that the report is from, by the crate's name.
    pub builds: BTreeMap<String, BTreeSet<String>>,
}

/// Records with nothing the check needs: counts of functions, branches and
/// totals.
const IGNORED: &[&str] = &[
    "TN", "VER", "FNDA", "FNF", "FNH", "FNL", "FNA", "BRDA", "BRF", "BRH", "LF", "LH",
];

/// How long the hash of a build can be: 64 bits in base 62.
const LONGEST_HASH: usize = 11;

/// Adds counts to those of the same lines.
pub fn add(sum: &mut Lines, lines: Lines) {
    for (line, count) in lines {
        let sum = sum.entry(line).or_default();
        *sum = sum.saturating_add(count);
    }
}

/// Reads the report at `path`.
///
/// `locate` turns a path from the report into one in the repository, or into
/// `None` for a file that isn't checked.
pub fn read(
    path: &Path,
    locate: impl Fn(&str) -> Result<Option<String>, String>,
) -> Result<Report, Error> {
    let text = fs::read_to_string(path).map_err(Error::unreadable(path))?;
    parse(&path.display().to_string(), &text, locate)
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

fn parse(
    name: &str,
    text: &str,
    locate: impl Fn(&str) -> Result<Option<String>, String>,
) -> Result<Report, Error> {
    let mut report = Report::default();
    let mut section = Section::None;
    for (index, line) in text.lines().enumerate() {
        section = read_record(line, section, &locate, &mut report)
            .map_err(|problem| Error::malformed(name, index + 1, problem))?;
    }
    let problem = match section {
        Section::None if !text.is_empty() => return Ok(report),
        Section::None => "the report is empty",
        _ => "the report ends inside a file, so it was cut off",
    };
    Err(Error::malformed(name, text.lines().count() + 1, problem))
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
            add(report.files.entry(path).or_default(), lines);
            Ok(Section::None)
        }
        ("DA", Section::None) => Err("a line without a file".to_owned()),
        ("DA", Section::Checked(path, mut lines)) => {
            add(&mut lines, Lines::from([read_line(value)?]));
            Ok(Section::Checked(path, lines))
        }
        ("DA", Section::Skipped) => Ok(Section::Skipped),
        ("FN", section) => {
            note_builds(value, &mut report.builds);
            Ok(section)
        }
        (key, section) if IGNORED.contains(&key) => Ok(section),
        _ => Err(format!("unknown record `{text}`")),
    }
}

/// Notes the crates in a function's name, such as
/// `_RNvCs9SNuAVELh8v_5plain4same`. `Cs` starts the hash of a build, and the
/// crate's name follows with its length.
fn note_builds(mut name: &str, builds: &mut BTreeMap<String, BTreeSet<String>>) {
    while let Some((_, rest)) = name.split_once("Cs") {
        name = rest;
        let Some((hash, rest)) = rest.split_once('_') else {
            return;
        };
        let text = rest.trim_start_matches(|character: char| character.is_ascii_digit());
        let length = rest[..rest.len() - text.len()].parse().ok();
        let crate_name = length.and_then(|length: usize| text.get(..length));
        let is_hash = hash.len() <= LONGEST_HASH && hash.chars().all(char::is_alphanumeric);
        if let Some(crate_name) = crate_name.filter(|_| is_hash && !hash.is_empty()) {
            let hashes = builds.entry(crate_name.to_owned()).or_default();
            hashes.insert(hash.to_owned());
            // The hash itself can have `Cs` in it.
            name = text;
        }
    }
}

/// Reads `<line>,<count>`, which may be followed by a checksum.
fn read_line(value: &str) -> Result<(usize, u64), String> {
    let mut fields = value.split(',');
    let line = fields.next().and_then(|field| field.parse().ok());
    let count = fields.next().and_then(|field| field.parse().ok());
    match (line, count) {
        (Some(line), Some(count)) if line > 0 => Ok((line, count)),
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

    fn parse(text: &str) -> Result<HashMap<String, Lines>, Error> {
        super::parse("a.lcov", text, keep_all).map(|report| report.files)
    }

    #[test]
    fn names_of_functions_tell_the_builds() {
        let mut builds = BTreeMap::new();
        let names = [
            "3,_RNvCs9SNuAVELh8v_5plain4same",
            "8,_RNvCs9SNuAVELh8v_5plain5value",
            // `Cs` in the hash, and at the end of a name before the next one.
            "9,_RINvNtCsgTCsNk4m3Yc_6shapes6drawCsNtCsiNekjdl96nZ_4core3u32E",
            "9,_RNvCsAb_5plain5value",
            // Not a build.
            "9,runCs_all",
            "9,runCs_5plain",
            "9,main",
        ];
        for name in names {
            note_builds(name, &mut builds);
        }
        let hashes = |name: &str| builds[name].iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(hashes("plain"), ["9SNuAVELh8v", "Ab"]);
        assert_eq!(hashes("shapes"), ["gTCsNk4m3Yc"]);
        assert_eq!(hashes("core"), ["iNekjdl96nZ"]);
        assert_eq!(builds.len(), 3);
    }

    fn problem(text: &str) -> String {
        parse(text).unwrap_err().to_string()
    }

    #[test]
    fn reads_what_cargo_llvm_cov_writes() {
        let report = parse(DEFAULT).unwrap();
        let names = &report["/build/bevy/crates/shapes/names/src/lib.rs"];
        let expected = [(4, 2), (5, 2), (6, 1), (7, 0), (8, 1), (10, 2)];
        assert_eq!(*names, Lines::from(expected));
        assert_eq!(report.len(), 25);
        assert!(!report.contains_key("/build/bevy/crates/traps/src/long.rs"));
    }

    #[test]
    fn a_line_listed_twice_has_both_counts() {
        let twice = "SF:a.rs\nDA:3,0\nDA:3,7\nDA:4,7\nDA:4,0\nDA:5,0\nDA:5,0\nend_of_record\n";
        let expected = [(3, 7), (4, 7), (5, 0)];
        assert_eq!(parse(twice).unwrap()["a.rs"], Lines::from(expected));
    }

    #[test]
    fn a_file_listed_twice_is_joined() {
        let twice = "SF:a.rs\nDA:3,0\nend_of_record\nSF:a.rs\nDA:3,1\nDA:4,0\nend_of_record\n";
        let expected = [(3, 1), (4, 0)];
        assert_eq!(parse(twice).unwrap()["a.rs"], Lines::from(expected));
    }

    #[test]
    fn a_checksum_after_the_count_is_allowed() {
        let report = parse("SF:a.rs\nDA:3,18446744073709551615,abc=\nend_of_record\n").unwrap();
        assert_eq!(report["a.rs"], Lines::from([(3, u64::MAX)]));
    }

    /// The report with both kinds of line endings, whichever Git has given it.
    fn with_both_endings() -> [String; 2] {
        let unix = DEFAULT.replace("\r\n", "\n");
        let windows = unix.replace('\n', "\r\n");
        [unix, windows]
    }

    #[test]
    fn a_report_cut_off_anywhere_is_refused() {
        for report in with_both_endings() {
            // Every cut but those right after a whole file.
            for (end, _) in report.match_indices('\n') {
                let whole_file = report[..end].trim_end().ends_with("end_of_record");
                assert_eq!(parse(&report[..=end]).is_ok(), whole_file, "at {end}");
            }
        }
    }

    #[test]
    fn line_endings_do_not_matter() {
        let [unix, windows] = with_both_endings();
        assert_eq!(parse(&unix).unwrap(), parse(&windows).unwrap());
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
}
