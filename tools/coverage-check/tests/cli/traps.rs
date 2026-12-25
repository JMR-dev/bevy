//! Checks code whose lines suggest something wrong about how it was compiled.

use super::*;

const LIBRARY: &str = "library.lcov";

/// The findings in one file with these reports, without the file's path.
fn findings(reports: &[&str], file: &str) -> Vec<String> {
    let reports: Vec<_> = reports.iter().map(|name| fixtures().join(name)).collect();
    let (crate_name, _) = file.split_once('/').unwrap();
    let outcome = check(&reports, &temporary("traps.toml", ""), &[crate_name]);
    assert_eq!(outcome.errors, "");
    let path = format!("crates/{file}:");
    let findings = outcome.findings().into_iter();
    findings
        .filter_map(|finding| finding.strip_prefix(&path).map(str::to_owned))
        .collect()
}

#[test]
fn removed_code_proves_nothing_about_itself() {
    let expected = [
        "8-14: not compiled in with_function if feature = \"n1\": #[cfg(feature = \"n1\")]",
        "22-23: not compiled in elsewhere if feature = \"n1\": #[cfg(feature = \"n1\")]",
        "31-36: not compiled in with_test_code if feature = \"n2\": #[cfg(feature = \"n2\")]",
        "45-47: not compiled in chosen if windows: if #[cfg(windows)] {",
        "47-49: not compiled in chosen if all(not(windows), feature = \"n3\"): } else if #[cfg(feature = \"n3\")] {",
        "59-61: maybe not compiled in named if crate::cfg::sound: if {",
        "61-63: maybe not compiled in named if not(crate::cfg::sound): } else {",
        "72-74: not compiled in named_alone if not(crate::cfg::sound): } else {",
    ];
    assert_eq!(
        findings(&[DEFAULT, FEATURES], "traps/src/removed.rs"),
        expected
    );
}

#[test]
fn code_that_only_some_builds_of_a_run_have_is_unclear_if_wrapped() {
    let file = "traps/src/sometimes.rs";
    let unclear = "18-22: maybe not compiled in port if any(test, feature = \"remote\"): #[cfg(any(test, feature = \"remote\"))]";
    assert_eq!(findings(&[DEFAULT], file), [unclear]);
    let uncovered = [
        "20: uncovered in port if any(test, feature = \"remote\"): log(\"remote\");",
        "21: uncovered in port if any(test, feature = \"remote\"): port",
    ];
    assert_eq!(findings(&[LIBRARY], file), uncovered);
    assert_eq!(findings(&[DEFAULT, LIBRARY], file), uncovered);
    assert_eq!(findings(&[LIBRARY, DEFAULT], file), uncovered);
}

#[test]
fn conditions_can_hold_true_and_false() {
    let mut found = findings(&[DEFAULT], "traps/src/spelled.rs");
    found.retain(|finding| finding.contains(" in literals "));
    let expected = [
        "8-9: not compiled in literals if all(true, windows): #[cfg(all(true, windows))]",
        "10-11: not compiled in literals if all(unix, false): #[cfg(all(unix, false))]",
    ];
    assert_eq!(found, expected);
}

#[test]
fn a_feature_can_be_a_raw_string() {
    let mut found = findings(&[FEATURES], "traps/src/spelled.rs");
    found.retain(|finding| finding.contains(" in raw "));
    assert_eq!(found, [""; 0]);
    let mut found = findings(&[DEFAULT], "traps/src/spelled.rs");
    found.retain(|finding| finding.contains(" in raw "));
    let expected = ["20-22: not compiled in raw if feature = \"lines\": pub fn raw() -> usize {"];
    assert_eq!(found, expected);
}

#[test]
fn a_condition_that_a_macro_is_given_is_unknown() {
    let found = findings(&[DEFAULT], "traps/src/spelled.rs");
    let gated: Vec<_> = found
        .iter()
        .filter(|line| line.contains("gated!"))
        .collect();
    // It has lines, so it was compiled.
    assert_eq!(gated, [""; 0]);
}

#[test]
fn an_expression_can_hold_its_condition_inside() {
    let expected = [
        "8-11: not compiled in statements if windows: {",
        "12-15: not compiled in statements if windows: match log(\"removed\") {",
        "16-19: not compiled in statements if windows: unsafe {",
        "20-23: not compiled in statements if windows: loop {",
        "24-26: not compiled in statements if windows: while log(\"removed\") > 0 {",
        "27-29: not compiled in statements if windows: for _ in 0..log(\"removed\") {",
    ];
    assert_eq!(findings(&[DEFAULT], "traps/src/inner.rs"), expected);
}

#[test]
fn functions_of_items_inside_an_expression_can_be_wrapped() {
    let file = "traps/src/local.rs";
    let condition = "if any(test, feature = \"remote\"): pub fn never() -> usize {";
    let unclear = [
        format!("11-13: maybe not compiled in with_items::local::never {condition}"),
        format!(
            "17-19: maybe not compiled in with_items::crate::silent::Nothing::never {condition}"
        ),
    ];
    assert_eq!(findings(&[DEFAULT], file), unclear);
    // Without the other build, the report tells that nothing ran them.
    for reports in [&[LIBRARY][..], &[LIBRARY, DEFAULT], &[DEFAULT, LIBRARY]] {
        let found = findings(reports, file);
        assert!(found.iter().all(|line| line.contains(": uncovered in ")));
        assert_eq!(found.len(), 6, "{found:?}");
    }
}

#[test]
fn compiled_code_needs_no_lines() {
    let file = "traps/src/silent.rs";
    assert_eq!(findings(&[FEATURES], file), [""; 0]);
    let without = [
        "11-12: not compiled in silent if feature = \"lines\": #[cfg(feature = \"lines\")]",
        "13-16: not compiled in silent if feature = \"lines\": #[cfg(feature = \"lines\")]",
        "23-24: not compiled in after_panic if feature = \"lines\": #[cfg(feature = \"lines\")]",
    ];
    assert_eq!(findings(&[DEFAULT], file), without);
    assert_eq!(findings(&[DEFAULT, FEATURES], file), [""; 0]);
}

#[test]
fn what_a_build_script_sets_counts_only_for_its_crate() {
    let expected = ["10-11: not compiled in value if special: #[cfg(special)]"];
    assert_eq!(findings(&[DEFAULT], "plain/src/lib.rs"), expected);
    assert_eq!(findings(&[DEFAULT], "scripted/src/lib.rs"), [""; 0]);
    // The script itself runs, but no report has its lines.
    assert_eq!(findings(&[DEFAULT], "scripted/build.rs"), [""; 0]);
}

#[test]
fn a_record_that_lacks_one_of_the_builds_is_refused() {
    let exceptions = temporary("late.toml", "");
    let outcome = check(&[fixtures().join("late.lcov")], &exceptions, &["traps"]);
    assert_eq!(outcome.code, Some(2), "{}", outcome.output);
    let expected = "late.lcov is from 2 builds of traps, but its record has 1";
    assert!(outcome.errors.contains(expected), "{}", outcome.errors);
}

#[test]
fn a_report_needs_a_record_of_its_builds() {
    let exceptions = temporary("record.toml", "");
    let text = fs::read_to_string(fixtures().join(DEFAULT)).unwrap();
    // No test writes a record for this one.
    let report = [temporary("never-recorded.lcov", &text)];
    let missing = check(&report, &exceptions, &["plain"]);
    assert_eq!(missing.code, Some(2));
    assert!(
        missing.errors.contains("never-recorded.lcov.builds"),
        "{}",
        missing.errors
    );

    let report = [temporary("unrecorded.lcov", &text)];
    let builds = fs::read_to_string(fixtures().join("default.lcov.builds")).unwrap();
    let mut is_other = true;
    let others = builds.split_inclusive('\n').filter(|line| {
        is_other = match line.starts_with("  ") {
            true => is_other,
            false => !line.starts_with("plain "),
        };
        is_other
    });
    temporary("unrecorded.lcov.builds", &others.collect::<String>());
    let incomplete = check(&report, &exceptions, &["plain"]);
    assert_eq!(incomplete.code, Some(2));
    assert!(
        incomplete.errors.contains("no build of crates/plain"),
        "{}",
        incomplete.errors
    );
}
