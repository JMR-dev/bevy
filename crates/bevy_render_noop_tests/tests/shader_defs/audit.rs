//! Compares what Rust sets with what the shaders read, and both with the known cases.

use alloc::collections::BTreeSet;

use crate::scan::{DefNames, Occurrences};

/// A name that only one side has, and what that means.
pub struct OneSided {
    /// The def's name.
    pub name: &'static str,
    /// Why it is one-sided, for whoever meets it in a merge.
    pub why: &'static str,
}

/// Names that Rust puts together with `format!`, so that no literal holds one.
pub struct Built {
    /// The format strings, with `{}` where a part goes.
    pub patterns: &'static [&'static str],
    /// The literals that go there, each into each pattern.
    pub parts: &'static [&'static str],
}

/// The cases that someone has looked at.
pub struct Known {
    /// See [`Built`].
    pub built: &'static [Built],
    /// What Rust sets and no shader reads.
    pub set_never_read: &'static [OneSided],
    /// What a shader reads and Rust never sets.
    pub read_never_set: &'static [OneSided],
}

/// Returns a line for each name that only one side has and that isn't known,
/// and for each known case that no longer applies.
pub fn audit(names: &DefNames, known: &Known) -> Vec<String> {
    let mut complaints = Vec::new();
    let set = names_set(&names.set, known.built, &mut complaints);
    let read: BTreeSet<String> = names.read.keys().cloned().collect();

    let unread = set.difference(&read).map(String::as_str).collect();
    let never_read = "is set in Rust, but no shader reads it";
    complaints.extend(compare(
        never_read,
        &unread,
        known.set_never_read,
        &names.set,
    ));

    let unset = read.difference(&set).map(String::as_str).collect();
    let never_set = "is read by a shader, but Rust never sets it";
    complaints.extend(compare(
        never_set,
        &unset,
        known.read_never_set,
        &names.read,
    ));
    complaints
}

/// The names that Rust sets: its literals, with the built names in place of
/// the patterns and parts they are made of.
fn names_set(
    literals: &Occurrences,
    built: &[Built],
    complaints: &mut Vec<String>,
) -> BTreeSet<String> {
    let mut set: BTreeSet<String> = literals.keys().cloned().collect();
    for Built { patterns, parts } in built {
        let pieces = patterns.iter().chain(parts.iter());
        let missing: Vec<&str> = pieces
            .filter(|piece| !set.remove(**piece))
            .copied()
            .collect();
        if !missing.is_empty() {
            complaints.push(format!(
                "the known cases say that Rust builds names from {patterns:?} and {parts:?}, \
                but it no longer has {missing:?}"
            ));
        }
        for pattern in *patterns {
            set.extend(parts.iter().map(|part| pattern.replace("{}", part)));
        }
    }
    set
}

fn compare(
    what: &str,
    one_sided: &BTreeSet<&str>,
    known: &[OneSided],
    files: &Occurrences,
) -> Vec<String> {
    let is_known = |name: &str| known.iter().any(|case| case.name == name);
    let new = one_sided
        .iter()
        .filter(|name| !is_known(name))
        .map(|name| format!("`{name}` {what}{}", found_in(files, name)));
    let stale = known
        .iter()
        .filter(|case| !one_sided.contains(case.name))
        .map(|OneSided { name, why }| {
            format!("the known cases say that `{name}` {what} ({why}). That is no longer so")
        });
    new.chain(stale).collect()
}

fn found_in(files: &Occurrences, name: &str) -> String {
    let Some(files) = files.get(name) else {
        return String::new();
    };
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    format!(": {}", files.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING_KNOWN: Known = Known {
        built: &[],
        set_never_read: &[],
        read_never_set: &[],
    };

    fn names(read: &[&str], set: &[&str]) -> DefNames {
        let side = |names: &[&str], file: &str| {
            names
                .iter()
                .map(|name| ((*name).to_owned(), BTreeSet::from([file.to_owned()])))
                .collect()
        };
        DefNames {
            read: side(read, "mesh.wesl"),
            set: side(set, "mesh.rs"),
        }
    }

    #[test]
    fn names_that_both_sides_have_are_fine() {
        let names = names(&["SKINNED", "MORPH_TARGETS"], &["MORPH_TARGETS", "SKINNED"]);
        assert_eq!(audit(&names, &NOTHING_KNOWN), Vec::<String>::new());
    }

    #[test]
    fn a_misspelled_name_is_reported_on_both_sides() {
        let names = names(&["SKINNED"], &["SKINED"]);
        let complaints = audit(&names, &NOTHING_KNOWN);
        let expected = [
            "`SKINED` is set in Rust, but no shader reads it: mesh.rs",
            "`SKINNED` is read by a shader, but Rust never sets it: mesh.wesl",
        ];
        assert_eq!(complaints, expected);
    }

    #[test]
    fn a_known_case_is_accepted_until_it_no_longer_applies() {
        const KNOWN: Known = Known {
            built: &[],
            set_never_read: &[OneSided {
                name: "MESH_PIPELINE",
                why: "a marker",
            }],
            read_never_set: &[OneSided {
                name: "DEBUG_SLICES",
                why: "switched on by hand",
            }],
        };
        let one_sided = names(&["DEBUG_SLICES"], &["MESH_PIPELINE"]);
        assert_eq!(audit(&one_sided, &KNOWN), Vec::<String>::new());

        let both_sided = names(&["DEBUG_SLICES", "MESH_PIPELINE"], &["MESH_PIPELINE"]);
        let complaints = audit(&both_sided, &KNOWN);
        let expected = "the known cases say that `MESH_PIPELINE` is set in Rust, \
            but no shader reads it (a marker). That is no longer so";
        assert_eq!(complaints, [expected]);

        let gone = names(&[], &["MESH_PIPELINE"]);
        let complaints = audit(&gone, &KNOWN);
        let expected = "the known cases say that `DEBUG_SLICES` is read by a shader, \
            but Rust never sets it (switched on by hand). That is no longer so";
        assert_eq!(complaints, [expected]);
    }

    #[test]
    fn built_names_stand_for_their_pattern_and_parts() {
        const KNOWN: Known = Known {
            built: &[Built {
                patterns: &["EDGE_{}", "MIN_{}"],
                parts: &["LOW", "HIGH"],
            }],
            set_never_read: &[],
            read_never_set: &[],
        };
        let read = ["EDGE_LOW", "EDGE_HIGH", "MIN_LOW", "MIN_HIGH"];
        let agreeing = names(&read, &["EDGE_{}", "MIN_{}", "LOW", "HIGH"]);
        assert_eq!(audit(&agreeing, &KNOWN), Vec::<String>::new());

        let renamed_part = names(&read, &["EDGE_{}", "MIN_{}", "LOW", "TALL"]);
        let complaints = audit(&renamed_part, &KNOWN);
        let expected = [
            "the known cases say that Rust builds names from [\"EDGE_{}\", \"MIN_{}\"] \
                and [\"LOW\", \"HIGH\"], but it no longer has [\"HIGH\"]",
            "`TALL` is set in Rust, but no shader reads it: mesh.rs",
        ];
        assert_eq!(complaints, expected);

        let renamed_read = ["EDGE_LOW", "EDGE_TALL", "MIN_LOW", "MIN_HIGH"];
        let renamed_read = names(&renamed_read, &["EDGE_{}", "MIN_{}", "LOW", "HIGH"]);
        let complaints = audit(&renamed_read, &KNOWN);
        let expected = [
            "`EDGE_HIGH` is set in Rust, but no shader reads it",
            "`EDGE_TALL` is read by a shader, but Rust never sets it: mesh.wesl",
        ];
        assert_eq!(complaints, expected);
    }
}
