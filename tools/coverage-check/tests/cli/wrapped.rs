//! Conditional code inside expressions, whose lines a report marks even if
//! the code was removed.

use super::{tricks::*, *};

/// What isn't compiled off Windows, whatever the features.
const NEVER_COMPILED: &[&str] = &[
    "37-40: not compiled in values: #[cfg(windows)]",
    "52-54: not compiled in selected: windows => {",
    "64-65: not compiled in added: #[cfg(windows)]",
    "74-75: not compiled in squared: #[cfg(windows)]",
    "99-100: not compiled in settings: #[cfg(windows)]",
    "108-109: not compiled in endings: #[cfg(windows)]",
    "128-129: not compiled in branching: #[cfg(windows)]",
    "146: not compiled in shade: pub fn shade() {}",
];

fn with_never_compiled(others: &[&str]) -> Vec<String> {
    let mut expected: Vec<_> = NEVER_COMPILED.iter().chain(others).collect();
    let line = |finding: &&&str| -> usize {
        let digits = finding.split(|character: char| !character.is_ascii_digit());
        digits.into_iter().next().unwrap().parse().unwrap()
    };
    expected.sort_by_key(line);
    expected
        .into_iter()
        .map(|finding| (*finding).to_owned())
        .collect()
}

#[test]
fn removed_code_is_found_though_its_lines_have_counts() {
    let outcome = check_tricks(&[DEFAULT]);
    let expected = with_never_compiled(&[
        "25-29: not compiled in port: #[cfg(feature = \"remote\")]",
        "97-98: not compiled in settings: #[cfg(feature = \"remote\")]",
        "140-142: not compiled in settles: pub fn settles() {",
    ]);
    assert_eq!(findings_in(&outcome, "wrapped.rs"), expected);
}

#[test]
fn a_build_without_the_code_does_not_cover_it_for_another() {
    let expected = with_never_compiled(&[
        "27: uncovered in port: log(\"remote\");",
        "28: uncovered in port: port",
    ]);
    for reports in [[DEFAULT, FEATURES], [FEATURES, DEFAULT]] {
        let outcome = check_tricks(&reports);
        assert_eq!(findings_in(&outcome, "wrapped.rs"), expected);
    }
}

#[test]
fn a_report_of_several_builds_leaves_what_they_differ_in_unclear() {
    let outcome = check_tricks(&["merged.lcov"]);
    let expected = with_never_compiled(&[
        "25-29: maybe not compiled in port: #[cfg(feature = \"remote\")]",
        "97-98: maybe not compiled in settings: #[cfg(feature = \"remote\")]",
    ]);
    assert_eq!(findings_in(&outcome, "wrapped.rs"), expected);
}

#[test]
fn unclear_code_needs_an_exception_of_its_own_kind() {
    let entry = |kind: &str| {
        let code = "#[cfg(any(test, feature = \"remote\"))]\nSource::Remote(port) => {\n\
                    log(\"remote\");\nport\n}";
        let entry = exception("port", code, 1, kind);
        entry.replace("shapes/src/area.rs", "traps/src/sometimes.rs")
    };
    let report = [fixtures().join(DEFAULT)];
    let excused = temporary("unclear.toml", &entry("unclear"));
    let outcome = check(&report, &excused, &["traps"]);
    assert!(
        outcome.output.contains("2 unclear, 1 excepted"),
        "{}",
        outcome.output
    );
    let refused = temporary("unclear.toml", &entry("not-compiled"));
    let outcome = check(&report, &refused, &["traps"]);
    assert!(
        outcome.output.contains("no longer applies"),
        "{}",
        outcome.output
    );
}
