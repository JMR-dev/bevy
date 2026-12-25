//! What the tool does when it can't check anything.

use super::*;

fn run(arguments: &[&str]) -> Outcome {
    let mut command = Command::new(env!("CARGO_BIN_EXE_coverage-check"));
    outcome(command.args(arguments))
}

#[test]
fn a_checkout_without_crates_is_refused() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("empty");
    fs::create_dir_all(root.join("crates")).unwrap();
    let report = fixtures().join(DEFAULT);
    let exceptions = temporary("empty.toml", "");
    let outcome = run(&[
        "--root",
        root.to_str().unwrap(),
        "--lcov",
        report.to_str().unwrap(),
        "--exceptions",
        exceptions.to_str().unwrap(),
    ]);
    assert_eq!(outcome.code, Some(2), "{}", outcome.output);
    assert!(outcome.errors.contains("no crates"), "{}", outcome.errors);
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
