//! Which entries of the list of exceptions are accepted.

use super::*;

/// Of the sample's only function with more than 30 lines.
const HASH_OF_LONG: &str = "bab875ad1161fee44e4eb8891bfa04e05d93f49f4239044a8ab23dce815018a0";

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
fn an_entry_excuses_only_its_own_function() {
    let first = "pub fn first() -> usize {\n    log(\"first\")\n}";
    let both =
        format!("{first}\n#[cfg(unix)]\npub fn second() -> usize {{\n    log(\"second\")\n}}");
    let neighbors = |code: &str| {
        let fields = format!(
            "file = 'crates/traps/src/neighbors.rs'\nfunction = 'first'\ncode = '''\n{code}'''\n\
             count = 1\nkind = 'unreachable'\n"
        );
        check_entry_of("traps", "neighbors", &fields)
    };
    assert_accepted(&neighbors(first), "3 excepted");
    let refused = neighbors(&both);
    assert_refused(&refused, "also quotes line 10 of second");
    assert!(refused.output.contains("0 excepted"), "{}", refused.output);
}

#[test]
fn an_entry_that_no_longer_applies_says_why() {
    let corner = |code: &str, kind: &str| {
        let fields = format!(
            "file = 'crates/shapes/src/area.rs'\nfunction = 'Rectangle::corner'\n\
             code = '''\n{code}'''\ncount = 1\nkind = '{kind}'\n"
        );
        check_entry("why", &fields)
    };
    let gone = corner("_ => panic!(),", "unreachable");
    assert_refused(&gone, "no longer applies, as its code isn't there: ");
    let run = corner(
        "3 => (0.0, self.height),\n_ => unreachable!(),",
        "unreachable",
    );
    assert_refused(&run, "no longer applies, as tests run line 29: ");
    let other_kind = corner("_ => unreachable!(),", "not-compiled");
    assert_refused(
        &other_kind,
        "no longer applies, as nothing of its kind is there: ",
    );
}

#[test]
fn an_entry_can_hold_a_hash_of_long_code() {
    let long = |first_line: &str, more: &str| {
        let fields = format!(
            "file = 'crates/traps/src/long.rs'\nfunction = 'long'\ncondition = 'windows'\n\
             code = \"{first_line}\"\ncount = 1\n{more}"
        );
        check_entry_of("traps", "long", &fields)
    };
    let first_line = "pub fn long(number: usize) -> &'static str {";
    let without = long(first_line, "kind = 'not-compiled'");
    assert_refused(&without, "quotes too little of the finding at lines 5-36: ");
    let printed = without.output.split_once("(blake3 ").unwrap().1;
    let (hash, _) = printed.split_once(')').unwrap();
    assert_eq!(hash, HASH_OF_LONG);

    let kind = "kind = 'not-compiled'\nblake3 = ";
    let accepted = long(first_line, &format!("{kind}'{HASH_OF_LONG}'"));
    assert_accepted(&accepted, "1 excepted");
    let other = HASH_OF_LONG.replace('0', "1");
    let refused = long(first_line, &format!("{kind}'{other}'"));
    assert_refused(&refused, "no longer applies");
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
    let expected = "has the condition ``, but its code has `windows`";
    assert_refused(&separator(""), expected);
    let expected = "has the condition `unix`, but its code has `windows`";
    assert_refused(&separator("condition = 'unix'"), expected);

    // It is on the module around the file. Spaces don't matter.
    let canvas = "file = 'crates/shapes/src/web.rs'\nfunction = 'canvas_pixels'\n\
                  condition = 'target_arch=\"wasm32\"'\ncount = 1\nkind = 'not-compiled'\n\
                  code = '''\npub fn canvas_pixels(width: u32, height: u32) -> u32 {\n\
                  width * height\n}'''\n";
    assert_accepted(&check_entry("canvas", canvas), "1 excepted");
}
