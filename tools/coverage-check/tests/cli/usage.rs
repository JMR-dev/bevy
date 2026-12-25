//! What the tool does when it can't check anything.

use super::*;

fn run(arguments: &[&str]) -> Outcome {
    let mut command = Command::new(env!("CARGO_BIN_EXE_coverage-check"));
    outcome(command.args(arguments))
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
