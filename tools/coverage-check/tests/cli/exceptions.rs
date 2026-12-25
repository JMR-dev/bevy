//! Which entries of the list of exceptions are accepted.

use super::*;

/// Checks a crate with one entry, given as its fields in TOML.
fn check_entry_of(crate_name: &str, name: &str, fields: &str) -> Outcome {
    let entry = format!("[[exception]]\nreason = \"A test.\"\n{fields}");
    let exceptions = temporary(&format!("{name}.toml"), &entry);
    let reports = [DEFAULT, FEATURES].map(|report| fixtures().join(report));
    let outcome = check(&reports, &exceptions, &[crate_name]);
    assert_eq!(outcome.errors, "");
    outcome
}

fn check_entry(name: &str, fields: &str) -> Outcome {
    check_entry_of("shapes", name, fields)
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
fn code_that_occurs_more_often_needs_the_lines_before_it() {
    let brace = |more: &str| {
        let fields = format!(
            "file = 'crates/traps/src/repeated.rs'\nfunction = 'adds'\ncode = '}}'\n\
             kind = 'unreachable'\n{more}"
        );
        check_entry_of("traps", "repeated", &fields)
    };
    // The first and last one are run, but this one could move there.
    assert_refused(&brace("count = 1"), "found 3 (line 8, 11, 13)");
    assert_accepted(&brace("count = 1\nafter = 'sum += 1;'"), "1 excepted");
    assert_refused(
        &brace("count = 1\nafter = 'sum += value;'"),
        "no longer applies",
    );
    let two_lines = "count = 1\nafter = '''\nif value > 0 {\nsum += 1;\n'''";
    assert_accepted(&brace(two_lines), "1 excepted");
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
