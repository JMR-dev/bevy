//! Checks the sample crate whose code reports describe wrongly.

use super::*;

/// Checks the crate with these reports and without exceptions.
fn check_tricks(reports: &[&str]) -> Outcome {
    let reports: Vec<_> = reports.iter().map(|name| fixtures().join(name)).collect();
    check(&reports, &temporary("tricks.toml", ""), &["tricks"])
}

/// The findings in one file of the crate, without its path.
fn findings_in(outcome: &Outcome, file: &str) -> Vec<String> {
    let path = format!("crates/tricks/src/{file}:");
    let findings = outcome.findings().into_iter();
    findings
        .filter_map(|finding| finding.strip_prefix(&path).map(str::to_owned))
        .collect()
}

#[test]
fn a_normal_declaration_of_a_file_wins_over_one_for_tests() {
    let outcome = check_tricks(&[DEFAULT, FEATURES]);
    assert_eq!(findings_in(&outcome, "cases.rs"), [""; 0]);
    let expected = [
        "4: uncovered in forgotten: pub fn forgotten() -> u32 {",
        "5: uncovered in forgotten: 1",
        "6: uncovered in forgotten: }",
    ];
    assert_eq!(findings_in(&outcome, "shared.rs"), expected);
}
