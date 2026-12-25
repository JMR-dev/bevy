//! Reads all source files of the crates, and what has to hold for each.

use crate::{condition::Condition, crates::Crates, error::Error, source::Source};
use alloc::collections::{BTreeMap, BTreeSet};
use std::{fs, path::Path};

/// Source files by their path in the repository.
pub type Sources = BTreeMap<String, Source>;

/// In how many ways modules can lead to one file. More would mean that they
/// lead in circles, which Rust refuses.
const MOST_WAYS: usize = 16;

/// Parses all files of the crates, and leaves out those with test code only.
pub fn read(root: &Path, crates: &Crates) -> Result<Sources, Error> {
    let mut sources = BTreeMap::new();
    for path in crates.iter().flat_map(|(_, files)| files) {
        let full = root.join(path);
        let text = fs::read_to_string(&full).map_err(Error::unreadable(&full))?;
        sources.insert(path.clone(), Source::parse(path, &text)?);
    }
    for (path, condition) in file_conditions(&sources) {
        if condition.needs_test() {
            sources.remove(&path);
        } else if let Some(source) = sources.get_mut(&path) {
            source.require(&condition);
        }
    }
    Ok(sources)
}

/// What has to hold for each file, from the modules that lead to it. Files that
/// nothing declares, such as a crate's `lib.rs`, are always compiled.
fn file_conditions(sources: &Sources) -> BTreeMap<String, Condition> {
    let modules = |source: &Source| -> Vec<(String, Condition)> {
        let modules = source.modules.iter();
        modules
            .flat_map(|module| module.files.iter().map(|file| (file, &module.condition)))
            .filter(|(file, _)| sources.contains_key(*file))
            .map(|(file, condition)| (file.clone(), condition.clone()))
            .collect()
    };
    let declared = sources.values().flat_map(&modules);
    let declared: BTreeSet<_> = declared.map(|(file, _)| file).collect();
    let undeclared = sources.keys().filter(|path| !declared.contains(*path));
    let mut open: Vec<_> = undeclared
        .map(|path| (path.clone(), Condition::ALWAYS))
        .collect();
    let mut ways: BTreeMap<String, Vec<Condition>> = BTreeMap::new();
    while let Some((path, condition)) = open.pop() {
        let known = ways.entry(path.clone()).or_default();
        if known.contains(&condition) || known.len() == MOST_WAYS {
            continue;
        }
        known.push(condition.clone());
        for (file, inner) in modules(&sources[&path]) {
            open.push((file, Condition::all(vec![condition.clone(), inner])));
        }
    }
    ways.into_iter()
        .map(|(path, mut ways)| match ways.len() {
            1 => (path, ways.remove(0)),
            _ if ways.contains(&Condition::ALWAYS) => (path, Condition::ALWAYS),
            _ => (path, Condition::Any(ways)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The conditions of these files, given with their content.
    fn conditions(files: &[(&str, &str)]) -> Vec<String> {
        let parse = |(path, text): &(&str, &str)| {
            let source = Source::parse(path, text).unwrap();
            ((*path).to_owned(), source)
        };
        let sources = files.iter().map(parse).collect();
        let conditions = file_conditions(&sources).into_iter();
        conditions
            .map(|(path, condition)| format!("{path}: {condition}"))
            .collect()
    }

    #[test]
    fn a_file_needs_what_all_modules_around_it_need() {
        let files = [
            (
                "a/lib.rs",
                "mod b; #[cfg(unix)] mod c; #[cfg(test)] mod f { mod g; }",
            ),
            ("a/b.rs", ""),
            ("a/c.rs", "#[cfg(windows)] mod d;"),
            ("a/c/d.rs", ""),
            ("a/f/g.rs", ""),
            ("a/undeclared.rs", ""),
        ];
        let expected = [
            "a/b.rs: all()",
            "a/c.rs: unix",
            "a/c/d.rs: all(unix, windows)",
            "a/f/g.rs: test",
            "a/lib.rs: all()",
            "a/undeclared.rs: all()",
        ];
        assert_eq!(conditions(&files), expected);
    }

    #[test]
    fn one_of_several_declarations_is_enough() {
        let text = "#[cfg(test)] #[path = \"b.rs\"] mod c; mod b;
                    #[cfg(test)] #[path = \"web.rs\"] mod f;
                    cfg_select! { unix => { mod web; } _ => {} }";
        let files = [("a/lib.rs", text), ("a/b.rs", ""), ("a/web.rs", "")];
        let found = conditions(&files);
        assert_eq!(found[0], "a/b.rs: all()");
        assert_eq!(found[2], "a/web.rs: any(unix, test)");
    }

    #[test]
    fn modules_in_a_circle_come_to_an_end() {
        let files = [
            ("a/lib.rs", "#[path = \"b.rs\"] mod b;"),
            ("a/b.rs", "#[cfg(unix)] #[path = \"b.rs\"] mod b;"),
        ];
        assert_eq!(conditions(&files)[0], "a/b.rs: all()");
    }
}
