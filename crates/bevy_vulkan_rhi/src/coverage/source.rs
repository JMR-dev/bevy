//! What the crate's own source calls, read from disk.

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::CStr;
use std::fs;
use std::path::{Path, PathBuf};

/// The ash items that hold a module's function pointers.
const LOADERS: [&str; 4] = ["Device", "Instance", "DeviceFn", "InstanceFn"];

/// The method and field names the crate's code uses, and the ash modules
/// whose functions it loads.
pub(super) struct CrateSource {
    called: BTreeSet<String>,
    loaded: BTreeSet<String>,
}

impl CrateSource {
    /// Reads every source file but tests, test support and the generated
    /// tables, which name commands without calling them.
    pub(super) fn read() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = rust_files(&root);
        assert!(files.len() > 100, "found only {} files", files.len());
        let code: Vec<String> = files
            .iter()
            .map(|path| fs::read_to_string(path).unwrap())
            .collect();
        Self::parse(&code.join("\n"))
    }

    pub(super) fn parse(source: &str) -> Self {
        let code: Vec<&str> = source.lines().map(without_comment).collect();
        let code = code.join("\n");
        Self {
            called: called_names(&code),
            loaded: loaded_modules(&code),
        }
    }

    /// Whether the code uses `command` as a method or function pointer.
    pub(super) fn calls(&self, command: &str) -> bool {
        self.called.contains(command)
    }

    /// Whether the code loads `extension`'s functions through ash.
    pub(super) fn loads(&self, extension: &CStr) -> bool {
        self.loaded.contains(&ash_module(extension))
    }
}

/// `VK_KHR_swapchain` as `khr::swapchain`.
fn ash_module(extension: &CStr) -> String {
    let name = extension.to_str().unwrap();
    let (vendor, rest) = name
        .strip_prefix("VK_")
        .and_then(|name| name.split_once('_'))
        .unwrap();
    let digit = if rest.starts_with(|first: char| first.is_ascii_digit()) {
        "_"
    } else {
        ""
    };
    alloc::format!("{}::{digit}{}", vendor.to_lowercase(), rest.to_lowercase())
}

fn is_name(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// `line` up to its `//`. Command names never follow a `//` in a string.
fn without_comment(line: &str) -> &str {
    line.split_once("//").map_or(line, |(code, _)| code)
}

/// Every name that follows a `.`, across line breaks.
fn called_names(code: &str) -> BTreeSet<String> {
    code.split('.')
        .skip(1)
        .map(|rest| {
            rest.trim_start()
                .chars()
                .take_while(|character| is_name(*character))
                .collect()
        })
        .collect()
}

/// Every `vendor::module` whose loader the code names after `ash::`.
fn loaded_modules(code: &str) -> BTreeSet<String> {
    code.split("ash::")
        .skip(1)
        .filter_map(|rest| {
            let path = rest
                .split(|character: char| !is_name(character) && character != ':')
                .next()?;
            let mut parts = path.split("::");
            let (vendor, module, item) = (parts.next()?, parts.next()?, parts.next()?);
            LOADERS
                .contains(&item)
                .then(|| alloc::format!("{vendor}::{module}"))
        })
        .collect()
}

/// Whether `path` holds the crate's own code, as opposed to tests, test
/// support, this check or the generated tables.
fn is_crate_code(path: &Path) -> bool {
    let name = path.file_stem().unwrap().to_string_lossy();
    let is_test = name.ends_with("tests") || name.contains("test_") || name.ends_with("canary");
    !is_test && name != "triangle_scene" && path.extension().is_some_and(|kind| kind == "rs")
}

/// The files under `root` that hold a crate's own code.
pub(crate) fn rust_files(root: &Path) -> Vec<PathBuf> {
    let skipped = ["generated", "coverage", "name_check"].map(String::from);
    let mut pending = vec![root.to_path_buf()];
    let mut files = Vec::new();
    // Bounded by the directories under src/, which has no symlinks.
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() && !skipped.contains(&name) {
                pending.push(path);
            } else if path.is_file() && is_crate_code(&path) {
                files.push(path);
            }
        }
    }
    files
}
