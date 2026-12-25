//! Finds the crates of a checkout and the source files to check in each.

use crate::error::Error;
use alloc::collections::{BTreeMap, BTreeSet};
use std::{fs, path::Path};

/// The folder that all checked crates are in.
const CRATES: &str = "crates/";

/// Folders that `cargo-llvm-cov` leaves out wherever they are.
const UNMEASURED: &[&str] = &["tests", "examples", "benches"];

/// What isn't measured next to a crate's manifest: what Cargo builds, and the
/// build script. Further inside, these are names like any other.
const NOT_OF_CRATE: &[&str] = &["target", "build.rs"];

/// The source files of each crate. Crates and files go by their path in the
/// repository, with `/` on every system.
#[derive(Clone, Debug)]
pub struct Crates(BTreeMap<String, BTreeSet<String>>);

impl Crates {
    /// Finds every crate below `crates/`, those inside other crates too.
    ///
    /// A folder right below `crates/` counts as one even without a manifest,
    /// so that no source file is passed over.
    pub fn find(root: &Path) -> Result<Self, Error> {
        let mut crates = BTreeMap::new();
        let mut files = Vec::new();
        let mut folders = vec![CRATES.trim_end_matches('/').to_owned()];
        while let Some(folder) = folders.pop() {
            read_folder(root, &folder, &mut folders, &mut files)?;
            if is_crate(root, &folder) {
                crates.insert(folder, BTreeSet::new());
            }
        }
        if crates.is_empty() {
            let folder = root.join(CRATES);
            let problem = format!("there are no crates in {}", folder.display());
            return Err(Error::Mismatch(problem));
        }
        let mut crates = Self(crates);
        for file in files {
            if let Some(owner) = crates.owner(&file) {
                crates.0.entry(owner).or_default().insert(file);
            }
        }
        Ok(crates)
    }

    /// Keeps the crates in the folders named, given relative to `crates/`,
    /// with those inside them. Keeps all crates without a name.
    pub fn select(&self, names: &[String]) -> Result<Self, Error> {
        let mut selected = self.clone();
        if names.is_empty() {
            return Ok(selected);
        }
        let folders: Vec<_> = names.iter().map(|name| to_folder(name)).collect();
        if let Some(unknown) = folders.iter().find(|folder| !self.0.contains_key(*folder)) {
            return Err(Error::Mismatch(format!("there is no crate at {unknown}")));
        }
        selected
            .0
            .retain(|name, _| folders.iter().any(|folder| is_within(name, folder)));
        Ok(selected)
    }

    /// The crates with their files, in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &BTreeSet<String>)> {
        self.0.iter().map(|(name, files)| (name.as_str(), files))
    }

    /// Whether the file is, or would be, in one of these crates.
    pub fn has_folder_of(&self, file: &str) -> bool {
        self.owner(file).is_some()
    }

    /// The path in the repository of a file that a report names, which may
    /// come from another checkout or system. `None` if it isn't in one of
    /// these crates, and an error if it is but doesn't exist.
    pub fn locate(&self, reported: &str) -> Result<Option<String>, String> {
        let reported = reported.replace('\\', "/");
        let candidates = reported
            .match_indices(CRATES)
            .filter(|(start, _)| *start == 0 || reported[..*start].ends_with('/'))
            .map(|(start, _)| &reported[start..]);
        let mut missing = None;
        for candidate in candidates {
            let Some(owner) = self.owner(candidate) else {
                continue;
            };
            if self.0[&owner].contains(candidate) {
                return Ok(Some(candidate.to_owned()));
            }
            if !is_unmeasured(&owner, candidate) {
                missing = Some(candidate);
            }
        }
        missing.map_or(Ok(None), |path| {
            Err(if path.ends_with(".rs") {
                format!("there is no {path} here, so the report is from another commit")
            } else {
                format!("{path} has code but doesn't end in `.rs`, so it can't be checked")
            })
        })
    }

    /// The innermost crate whose folder the file is in.
    pub fn owner(&self, file: &str) -> Option<String> {
        let folders = file.match_indices('/').map(|(end, _)| &file[..end]);
        folders
            .rev()
            .find(|folder| self.0.contains_key(*folder))
            .map(str::to_owned)
    }
}

fn is_crate(root: &Path, folder: &str) -> bool {
    let is_right_below_crates = folder.matches('/').count() == 1;
    is_right_below_crates || root.join(folder).join("Cargo.toml").is_file()
}

/// Accepts `bevy_ecs/macros` as well as `crates/bevy_ecs/macros/`.
fn to_folder(name: &str) -> String {
    let name = name.trim_end_matches('/');
    format!("{CRATES}{}", name.strip_prefix(CRATES).unwrap_or(name))
}

fn is_within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn is_unmeasured(owner: &str, path: &str) -> bool {
    let mut not_of_crate = NOT_OF_CRATE.iter();
    not_of_crate.any(|name| is_within(path, &format!("{owner}/{name}")))
        || path.split('/').any(|part| UNMEASURED.contains(&part))
}

/// Sorts what is in one folder into further folders and Rust files. Links
/// aren't followed, so this ends.
fn read_folder(
    root: &Path,
    folder: &str,
    folders: &mut Vec<String>,
    files: &mut Vec<String>,
) -> Result<(), Error> {
    let path = root.join(folder);
    let has_manifest = path.join("Cargo.toml").is_file();
    for entry in fs::read_dir(&path).map_err(Error::unreadable(&path))? {
        let entry = entry.map_err(Error::unreadable(&path))?;
        let kind = entry.file_type().map_err(Error::unreadable(&path))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let inner = format!("{folder}/{name}");
        if has_manifest && NOT_OF_CRATE.contains(&name.as_str()) {
            continue;
        }
        if kind.is_dir() && !UNMEASURED.contains(&name.as_str()) {
            folders.push(inner);
        } else if kind.is_file() && name.ends_with(".rs") {
            files.push(inner);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Crates {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample");
        Crates::find(&root).unwrap()
    }

    fn names(crates: &Crates) -> Vec<&str> {
        crates.iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn a_file_belongs_to_the_innermost_crate() {
        let crates = sample();
        assert_eq!(
            names(&crates),
            [
                "crates/plain",
                "crates/scripted",
                "crates/shapes",
                "crates/shapes/names",
                "crates/traps",
                "crates/tricks"
            ]
        );
        let inner = &crates.0["crates/shapes/names"];
        assert_eq!(
            inner.iter().collect::<Vec<_>>(),
            ["crates/shapes/names/src/lib.rs"]
        );
        assert!(crates.0["crates/shapes"].contains("crates/shapes/src/area.rs"));
        assert!(!crates.0["crates/shapes"].contains("crates/shapes/names/src/lib.rs"));
    }

    #[test]
    fn crates_can_be_named_with_or_without_the_folder() {
        for name in [
            "shapes/names",
            "crates/shapes/names",
            "crates/shapes/names/",
        ] {
            let selected = sample().select(&[name.to_owned()]).unwrap();
            assert_eq!(names(&selected), ["crates/shapes/names"]);
        }
    }

    #[test]
    fn finds_reported_files_of_any_checkout() {
        let expected = Ok(Some("crates/shapes/src/area.rs".to_owned()));
        for path in [
            "crates/shapes/src/area.rs",
            "/build/bevy/crates/shapes/src/area.rs",
            "/build/crates/bevy/crates/shapes/src/area.rs",
            r"D:\a\bevy\bevy\crates\shapes\src\area.rs",
        ] {
            assert_eq!(sample().locate(path), expected, "{path}");
        }
    }

    #[test]
    fn files_outside_the_crates_are_skipped() {
        let selected = sample().select(&["shapes/names".to_owned()]).unwrap();
        for path in [
            "/build/bevy/tools/ci/src/main.rs",
            "/build/bevy/mycrates/shapes/names/src/lib.rs",
            "/build/bevy/crates/shapes/src/area.rs",
            "/build/bevy/crates/shapes/names/tests/all.rs",
        ] {
            assert_eq!(selected.locate(path), Ok(None), "{path}");
        }
    }

    #[test]
    fn a_reported_file_that_does_not_exist_is_an_error() {
        let result = sample().locate("/build/bevy/crates/shapes/src/gone.rs");
        assert!(result.unwrap_err().contains("crates/shapes/src/gone.rs"));
    }

    #[test]
    fn code_included_from_another_kind_of_file_is_not_blamed_on_the_commit() {
        let result = sample().locate("/build/bevy/crates/shapes/src/table.in");
        let problem = result.unwrap_err();
        assert!(!problem.contains("commit"), "{problem}");
        assert!(problem.contains("crates/shapes/src/table.in"), "{problem}");
        assert!(problem.contains("`.rs`"), "{problem}");
    }
}
