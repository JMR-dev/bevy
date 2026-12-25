//! What the tool does when it can't check anything.

use super::*;

fn run(arguments: &[&str]) -> Outcome {
    let mut command = Command::new(env!("CARGO_BIN_EXE_coverage-check"));
    outcome(command.args(arguments))
}

/// Checks a checkout made of these files, which all hold one function, with a
/// report that holds this.
fn check_files(name: &str, files: &[&str], report: &str) -> Outcome {
    check_code(name, files, "fn a() {}\n", report)
}

fn check_code(name: &str, files: &[&str], code: &str, report: &str) -> Outcome {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(root.join("crates")).unwrap();
    for file in files {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, code).unwrap();
    }
    let report = temporary_report(&format!("{name}.lcov"), report);
    let exceptions = temporary(&format!("{name}.toml"), "");
    run(&[
        "--root",
        root.to_str().unwrap(),
        "--lcov",
        report.to_str().unwrap(),
        "--exceptions",
        exceptions.to_str().unwrap(),
    ])
}

#[test]
fn only_the_target_folder_of_a_crate_is_build_output() {
    let files = [
        "crates/a/Cargo.toml",
        "crates/a/src/target/mod.rs",
        "crates/a/target/debug/out.rs",
    ];
    let report = "SF:/b/crates/a/target/debug/other.rs\nend_of_record\n";
    let outcome = check_files("target-folder", &files, report);
    let expected = "crates/a/src/target/mod.rs:1: not compiled in a: fn a() {}";
    assert_eq!(outcome.findings(), [expected], "{}", outcome.errors);

    let report = "SF:/b/crates/a/src/target/gone.rs\nend_of_record\n";
    let outcome = check_files("target-folder", &files, report);
    assert_eq!(outcome.code, Some(2), "{}", outcome.output);
}

/// On Windows, a program has an eighth of the stack that it has on Linux. To
/// see this there, run the tests after `ulimit -s 1024`.
#[test]
fn nested_code_fits_on_the_stack_of_every_system() {
    let report = "SF:/b/crates/a/tests/a.rs\nend_of_record\n";
    for (open, close) in [("(", ")"), ("{", "}"), ("(|| ", ")"), ("b(", ")")] {
        // The function's own braces are one more.
        let (open, close) = (open.repeat(127), close.repeat(127));
        let code = format!("fn a() {{ {open}1{close}; }}\n");
        let outcome = check_code("nested", &["crates/a/src/lib.rs"], &code, report);
        assert_eq!(outcome.findings().len(), 1, "{}", outcome.errors);
        assert_eq!(outcome.code, Some(1), "{}", outcome.errors);
    }
}

#[test]
fn crates_can_be_named_with_backslashes() {
    let exceptions = temporary("backslashes.toml", "");
    let report = [fixtures().join(FEATURES)];
    for name in ["shapes\\names", "crates\\shapes\\names\\"] {
        let outcome = check(&report, &exceptions, &[name]);
        assert_eq!(outcome.findings(), &ALL_FINDINGS[..1], "{}", outcome.errors);
    }
}

#[test]
fn a_checkout_without_crates_is_refused() {
    let outcome = check_files("empty", &[], "SF:a.rs\nend_of_record\n");
    assert_eq!(outcome.code, Some(2), "{}", outcome.output);
    assert!(outcome.errors.contains("no crates"), "{}", outcome.errors);
}

#[test]
fn the_variable_for_recording_does_not_keep_the_tool_from_checking() {
    let run = |arguments: &[&str]| {
        let record = Path::new(env!("CARGO_TARGET_TMPDIR")).join("unused.builds");
        let mut command = Command::new(env!("CARGO_BIN_EXE_coverage-check"));
        command.env("COVERAGE_CHECK_RECORD", record);
        outcome(command.args(arguments))
    };
    let help = run(&["--help"]);
    assert_eq!(help.code, Some(0), "{}", help.errors);
    assert!(help.output.contains("--lcov"), "{}", help.output);
    let without_report = run(&[]);
    assert_eq!(without_report.code, Some(2), "{}", without_report.errors);

    // A name comes first if Cargo calls it, so this one can't be told apart.
    let name = run(&["bevy_color", "--lcov", "a.lcov"]);
    assert_eq!(name.code, Some(2), "{}", name.errors);
    let expected = "COVERAGE_CHECK_RECORD is set";
    assert!(name.errors.contains(expected), "{}", name.errors);
}

#[test]
fn wrong_arguments_differ_from_findings() {
    for arguments in [&["--lcvo", "a.lcov"][..], &["--lcov"]] {
        let outcome = run(arguments);
        assert_eq!(outcome.code, Some(2), "{}", outcome.errors);
        assert!(outcome.errors.contains(arguments[0]), "{}", outcome.errors);
    }
    let help = run(&["--help"]);
    assert_eq!(help.code, Some(0));
    assert!(help.output.contains("--lcov"), "{}", help.output);
}
