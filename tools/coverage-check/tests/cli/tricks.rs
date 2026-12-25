//! Checks the sample crate whose code reports describe wrongly.

use super::*;

/// Checks the crate with these reports and without exceptions.
pub(super) fn check_tricks(reports: &[&str]) -> Outcome {
    let reports: Vec<_> = reports.iter().map(|name| fixtures().join(name)).collect();
    check(&reports, &temporary("tricks.toml", ""), &["tricks"])
}

/// The findings in one file of the crate, without its path.
pub(super) fn findings_in(outcome: &Outcome, file: &str) -> Vec<String> {
    let path = format!("crates/tricks/src/{file}:");
    let findings = outcome.findings().into_iter();
    findings
        .filter_map(|finding| finding.strip_prefix(&path).map(str::to_owned))
        .collect()
}

#[test]
fn functions_that_need_an_impossible_value_are_not_expected() {
    let outcome = check_tricks(&[DEFAULT, FEATURES]);
    let expected = [
        "18: uncovered in <! as Count>::first: fn first(self) -> Option<u32> {",
        "19: uncovered in <! as Count>::first: None",
        "20: uncovered in <! as Count>::first: }",
        "29-31: not compiled in <! as Default>::default if windows: fn default() -> Self {",
    ];
    assert_eq!(findings_in(&outcome, "never.rs"), expected);
}

#[test]
fn functions_in_the_arguments_of_any_macro_are_found() {
    let outcome = check_tricks(&[DEFAULT, FEATURES]);
    let expected = [
        "20-22: not compiled in outer::pass!::never if all(windows, ?): fn never() -> u32 {",
        "36-38: not compiled in Greets::pass!::wave if all(windows, ?): fn wave(&self) -> u32 {",
        "50-52: not compiled in pass!::callback if all(windows, ?): pub fn callback() -> fn(u32) -> u32 {",
    ];
    assert_eq!(findings_in(&outcome, "macros.rs"), expected);
}

#[test]
fn macros_with_code_instead_of_arms_are_conditional() {
    let outcome = check_tricks(&[DEFAULT, FEATURES]);
    let mut findings = findings_in(&outcome, "arms.rs");
    findings.retain(|finding| finding.contains("counted"));
    let expected = ["26-28: not compiled in counted if crate::cfg::web: crate::cfg::web! {"];
    assert_eq!(findings, expected);
}

#[test]
fn arms_outside_of_functions_are_walked_like_other_items() {
    let outcome = check_tricks(&[DEFAULT, FEATURES]);
    let mut findings = findings_in(&outcome, "arms.rs");
    findings.retain(|finding| !finding.contains("counted"));
    let expected = [
        "5-7: not compiled in cfg_select!::NAME if windows: pub static NAME: \
         std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {",
        "15-16: not compiled in cfg_select!::name if all(not(windows), target_os = \"android\"): #[cfg(target_os = \"android\")]",
    ];
    assert_eq!(findings, expected);
}

#[test]
fn tests_that_a_macro_writes_are_test_code() {
    let outcome = check_tricks(&[DEFAULT, FEATURES]);
    assert_eq!(findings_in(&outcome, "test_macro.rs"), [""; 0]);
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
