//! Checks the feature and extension names the crates ask a device for
//! against the generated tables. A lookup by a name no table has answers
//! "off" without a word.
//!
//! [`source`] reads the names from this crate's own source and from
//! `bevy_vulkan`'s, in three places: the arguments of the lookups by name,
//! the constants, which hold the names of rules, and the refusals that
//! name what a call lacks.
//!
//! A lookup's argument has to be a string, or the variable of a closure or
//! of a `for` loop that goes through an array of strings written there or
//! through a constant, whose strings are checked as every constant's are.
//! Any other argument fails the check, since its names would escape it:
//! a parameter's are written at the function's callers, and a local
//! variable or a `match` can hold what was built at run time.

mod lexer;
mod source;
mod variable;

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use self::source::{Found, Names};
use crate::capabilities::generated::CORE_FEATURE_MEMBERS;
use crate::capabilities::registry::{extensions, feature_structs};

/// Features of extensions newer than ash 0.38. No device here can have
/// one on, but a rule may name one to refuse what needs it.
const NEWER_THAN_ASH: [&str; 1] = ["presentModeFifoLatestReady"];

/// The constants whose one-word strings aren't names to look up:
/// environment variables, a layer and a file's first bytes.
const OTHER_CONSTANTS: [&str; 6] = [
    "ADAPTER_NAME_ENV",
    "MAGIC",
    "PRESENT_MODE_ENV",
    "PRESENT_TIMING_ENV",
    "VALIDATION_EXTRA_ENV",
    "VALIDATION_LAYER",
];

/// Every feature the generated tables list, by its member's name.
fn features() -> BTreeSet<&'static str> {
    let in_structs = feature_structs().flat_map(|info| info.members.iter().copied());
    CORE_FEATURE_MEMBERS
        .iter()
        .copied()
        .chain(in_structs)
        .collect()
}

/// Every instance and device extension the generated tables list.
fn extension_names() -> BTreeSet<&'static str> {
    extensions()
        .map(|info| info.name.to_str().unwrap())
        .collect()
}

/// The feature names a lookup may be given.
fn known_features() -> BTreeSet<&'static str> {
    let mut known = features();
    known.extend(NEWER_THAN_ASH);
    known
}

/// The names a lookup of features and extensions may be given.
fn known_names() -> BTreeSet<&'static str> {
    let mut known = known_features();
    known.extend(extension_names());
    known
}

/// Those of `found` that `known` lacks, each with its place.
fn unknown<'a>(found: impl IntoIterator<Item = &'a Found>, known: &BTreeSet<&str>) -> Vec<String> {
    found
        .into_iter()
        .filter(|found| !known.contains(found.name.as_str()))
        .map(|found| alloc::format!("{}: {}", found.place, found.name))
        .collect()
}

/// The names of `found`, without their places.
fn read(found: &[Found]) -> Vec<String> {
    found.iter().map(|found| found.name.clone()).collect()
}

#[test]
fn names_asked_of_a_feature_set_are_features() {
    let names = Names::read();
    assert!(!names.features_asked.is_empty());
    let unknown = unknown(&names.features_asked, &known_features());
    assert!(unknown.is_empty(), "not features:\n{}", unknown.join("\n"));
}

#[test]
fn names_asked_of_a_device_are_features_or_extensions() {
    let names = Names::read();
    let unknown = unknown(&names.asked, &known_names());
    assert!(
        unknown.is_empty(),
        "neither features nor extensions:\n{}",
        unknown.join("\n")
    );
}

#[test]
fn every_lookup_has_an_argument_that_can_be_read() {
    let unreadable = Names::read().unreadable;
    assert!(
        unreadable.is_empty(),
        "pass these lookups a string, or the variable of a closure or a loop \
         that goes through a constant or an array of strings:\n{}",
        unreadable.join("\n")
    );
}

#[test]
fn constants_that_lookups_go_through_are_checked() {
    let names = Names::read();
    assert!(!names.gone_through.is_empty());
    let checked: BTreeSet<&str> = names
        .constants
        .iter()
        .map(|(constant, _)| constant.as_str())
        .filter(|constant| !OTHER_CONSTANTS.contains(constant))
        .collect();
    let unchecked = unknown(&names.gone_through, &checked);
    assert!(
        unchecked.is_empty(),
        "no names are checked in these constants:\n{}",
        unchecked.join("\n")
    );
}

#[test]
fn names_in_constants_are_features_or_extensions() {
    let names = Names::read();
    let named = names
        .constants
        .iter()
        .filter(|(constant, _)| !OTHER_CONSTANTS.contains(&constant.as_str()))
        .map(|(_, found)| found);
    assert!(named.clone().count() > 0);
    let unknown = unknown(named, &known_names());
    assert!(
        unknown.is_empty(),
        "neither features nor extensions, nor in OTHER_CONSTANTS:\n{}",
        unknown.join("\n")
    );
}

#[test]
fn names_in_refusals_are_features_or_extensions() {
    let names = Names::read();
    assert!(!names.reported.is_empty());
    let unknown = unknown(&names.reported, &known_names());
    assert!(
        unknown.is_empty(),
        "neither features nor extensions:\n{}",
        unknown.join("\n")
    );
}

#[test]
fn exceptions_are_needed() {
    let (features, known) = (features(), known_names());
    for name in NEWER_THAN_ASH {
        assert!(!features.contains(name), "the tables list {name} now");
    }
    let names = Names::read();
    for constant in OTHER_CONSTANTS {
        let own = names.constants.iter().filter(|(name, _)| name == constant);
        let unknown = unknown(own.map(|(_, found)| found), &known);
        assert!(!unknown.is_empty(), "{constant} holds only names");
    }
}

#[test]
fn reads_names_where_they_are_written() {
    let source = r#"
        // device.is_on("inAComment")
        const TABLE: [(u32, &str); 2] = [(1, "geometryShader"), (2, "two words")];
        fn check<const N: usize>(device: &Device, name: &str) -> Result<(), Error> {
            let on = device.enabled_features().is_on("rayQuery");
            if on || is_on("VK_KHR_swapchain") {
                return Err(Error::FeatureNotEnabled("wideLines"));
            }
            Err(Error::NeedsExtension(name))
        }
        #[cfg(test)]
        mod tests {
            const OFF: &str = "notAFeature";
        }
    "#;
    let mut names = Names::default();
    names.parse("file.rs", source);
    assert_eq!(read(&names.features_asked), ["rayQuery"]);
    assert_eq!(read(&names.asked), ["VK_KHR_swapchain"]);
    assert_eq!(read(&names.reported), ["wideLines"]);
    assert_eq!(names.constants.len(), 1);
    assert_eq!(names.constants[0].0, "TABLE");
    assert_eq!(names.constants[0].1.name, "geometryShader");
    assert_eq!(names.constants[0].1.place, "file.rs:3");
    assert_eq!(names.unreadable, [] as [&str; 0]);
}

#[test]
fn reads_the_names_a_closure_or_a_loop_goes_through() {
    let source = r#"
        fn check(features: &FeatureSet) -> bool {
            let mut all = ["rayQuery", "micromap"].iter().all(|name| features.is_on(name));
            for (_, name) in &TABLE {
                if !features.is_on(name) {
                    return false;
                }
            }
            for name in ["wideLines"] {
                all = all && is_on(name);
            }
            all && rules::NAMES.iter().copied().any(move |name| features.is_on(*name))
        }
    "#;
    let mut names = Names::default();
    names.parse("file.rs", source);
    assert_eq!(read(&names.features_asked), ["rayQuery", "micromap"]);
    assert_eq!(read(&names.asked), ["wideLines"]);
    assert_eq!(read(&names.gone_through), ["TABLE", "NAMES"]);
    assert_eq!(names.gone_through[0].place, "file.rs:4");
    assert_eq!(names.unreadable, [] as [&str; 0]);
}

/// Lookups of names that are written where the check doesn't read, or
/// nowhere.
const UNREADABLE: [&str; 17] = [
    "features.is_on(&built)",
    "features.is_on(parameter.trim())",
    "features.is_on(parameter)",
    r#"let local = "rayQuery"; features.is_on(local)"#,
    "match parameter { name => features.is_on(name) }",
    r#"let check = |name: &str| features.is_on(name); check("rayQuery")"#,
    "each(|name| features.is_on(name))",
    "parameters.iter().all(|name| features.is_on(name))",
    "listed().iter().all(|name| features.is_on(name))",
    "self.names.iter().all(|name| features.is_on(name))",
    r#"table["rayQuery"].iter().all(|name| features.is_on(name))"#,
    r#"["rayQuery", parameter].iter().all(|name| features.is_on(name))"#,
    r#"NAMES.iter().chain(["rayQuery"]).all(|name| features.is_on(name))"#,
    "NAMES.iter().all(|name| { let name = longer(name); features.is_on(name) })",
    "for name in parameters { features.is_on(name); }",
    "for name in NAMES.iter().chain(parameters) { features.is_on(name); }",
    "for name in NAMES { if let Some(name) = longer(name) { features.is_on(name); } }",
];

#[test]
fn an_argument_that_cannot_be_read_is_listed() {
    for lookup in UNREADABLE {
        let source =
            alloc::format!("fn check(features: &FeatureSet, parameter: &str) {{ {lookup} }}");
        let mut names = Names::default();
        names.parse("file.rs", &source);
        assert_eq!(names.unreadable, ["file.rs:1"], "{lookup}");
        assert!(names.features_asked.is_empty(), "{lookup}");
        assert!(names.asked.is_empty(), "{lookup}");
        assert!(names.gone_through.is_empty(), "{lookup}");
    }
}
