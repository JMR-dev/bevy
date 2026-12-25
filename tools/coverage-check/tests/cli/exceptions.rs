//! Which entries of the list of exceptions are accepted.

use super::*;

/// Checks the crate `shapes` with one entry, given as its fields in TOML.
fn check_entry(name: &str, fields: &str) -> Outcome {
    let entry = format!("[[exception]]\nreason = \"A test.\"\n{fields}");
    let outcome = check_with(&format!("{name}.toml"), &entry);
    assert_eq!(outcome.errors, "");
    outcome
}

fn assert_accepted(outcome: &Outcome, excused: &str) {
    let refused = outcome.output.contains(": exception in ");
    assert!(
        !refused && outcome.output.contains(excused),
        "{}",
        outcome.output
    );
}

fn assert_refused(outcome: &Outcome, why: &str) {
    assert!(outcome.output.contains(why), "{why}: {}", outcome.output);
    assert!(!outcome.output.contains("1 excepted"), "{}", outcome.output);
    assert_eq!(outcome.code, Some(1));
}

#[test]
fn an_entry_holds_the_condition_of_its_code() {
    // The condition is on the function itself.
    let separator = |condition: &str| {
        check_entry(
            "separator",
            &format!(
                "file = 'crates/shapes/src/conditional.rs'\nfunction = 'separator'\n{condition}\n\
                 code = '''\npub fn separator() -> char {{\n'\\\\'\n}}'''\ncount = 1\n\
                 kind = 'not-compiled'\n"
            ),
        )
    };
    assert_accepted(&separator("condition = 'windows'"), "1 excepted");
    let expected = "is for code without a condition, but this is only compiled if windows";
    assert_refused(&separator(""), expected);
    let expected = "is for code if unix, but this is only compiled if windows";
    assert_refused(&separator("condition = 'unix'"), expected);

    // It is on the module around the file. Spaces don't matter.
    let canvas = "file = 'crates/shapes/src/web.rs'\nfunction = 'canvas_pixels'\n\
                  condition = 'target_arch=\"wasm32\"'\ncount = 1\nkind = 'not-compiled'\n\
                  code = '''\npub fn canvas_pixels(width: u32, height: u32) -> u32 {\n\
                  width * height\n}'''\n";
    assert_accepted(&check_entry("canvas", canvas), "1 excepted");
}
