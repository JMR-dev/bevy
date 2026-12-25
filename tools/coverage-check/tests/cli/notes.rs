//! What the tool can't check, and says so.

use super::*;

/// The places and macros that are noted in one crate.
fn notes(crate_name: &str) -> (Vec<String>, Outcome) {
    let exceptions = temporary("notes.toml", "");
    let outcome = check(&[fixtures().join(DEFAULT)], &exceptions, &[crate_name]);
    let notes = outcome.output.lines().filter_map(|line| {
        let (place, note) = line.split_once(": note: ")?;
        let (name, _) = note.split_once('!')?;
        Some(format!("{place} {name}"))
    });
    (notes.collect(), outcome)
}

#[test]
fn macros_that_hide_branches_or_conditions_are_noted() {
    let expected = [
        "crates/traps/src/lib.rs:23 cfg_if",
        "crates/traps/src/pick.rs:5 pick",
        "crates/traps/src/pick.rs:15 conditional",
        "crates/traps/src/spelled.rs:24 gated",
    ];
    assert_eq!(notes("traps").0, expected);
    assert_eq!(notes("plain").0, [""; 0]);
}

#[test]
fn a_note_does_not_fail() {
    let (notes, outcome) = notes("scripted");
    assert_eq!(notes, ["crates/scripted/src/lib.rs:23 pick"]);
    assert_eq!(outcome.code, Some(0), "{}", outcome.output);
}
