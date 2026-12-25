//! Records which conditions held in each build of a crate, and reads that.
//!
//! Cargo calls this tool in place of rustc if `RUSTC_WORKSPACE_WRAPPER` names
//! it. It then asks rustc what holds with the arguments of that call, notes it
//! in the file that `COVERAGE_CHECK_RECORD` names, and lets rustc do its work.

use crate::error::Error;
use alloc::collections::BTreeSet;
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    process::{Command, ExitStatus},
};

/// Names the record to write to.
pub const VARIABLE: &str = "COVERAGE_CHECK_RECORD";

/// One call of rustc for a crate of the workspace.
#[derive(Debug, PartialEq, Eq)]
pub struct Build {
    /// The file that the crate starts with, as Cargo names it.
    pub root: String,
    /// All conditions that hold, such as `unix` and `feature="a"`.
    pub conditions: BTreeSet<String>,
}

/// Runs the command, a call of rustc, and records it first if it compiles a
/// crate.
pub fn run(record: &Path, command: &[OsString]) -> Result<ExitStatus, Error> {
    let Some((rustc, arguments)) = command.split_first() else {
        return Err(Error::Mismatch("Cargo gave no command to run".to_owned()));
    };
    let rustc = Path::new(rustc);
    // Cargo also asks for the version, and for facts about no real crate.
    if arguments.iter().any(|argument| argument == "--crate-name") && !asks_only(arguments) {
        let entry = describe(rustc, arguments)?;
        let file = OpenOptions::new().create(true).append(true).open(record);
        // One write for each entry, since Cargo runs several calls at a time.
        file.and_then(|mut file| file.write_all(entry.as_bytes()))
            .map_err(Error::unreadable(record))?;
    }
    let status = Command::new(rustc).args(arguments).status();
    status.map_err(Error::unreadable(rustc))
}

fn asks_only(arguments: &[OsString]) -> bool {
    let is_print = |argument: &OsString| argument.to_string_lossy().starts_with("--print");
    arguments.iter().any(is_print)
}

/// The entry for a call: the crate's first file, and a line for each condition.
fn describe(rustc: &Path, arguments: &[OsString]) -> Result<String, Error> {
    let names: Vec<_> = arguments
        .iter()
        .map(|name| name.to_string_lossy())
        .collect();
    let root = names
        .iter()
        .find(|name| name.ends_with(".rs") && !name.starts_with('-'))
        .ok_or_else(|| Error::Mismatch(format!("no source file in {}", names.join(" "))))?;
    let output = Command::new(rustc)
        .args(arguments)
        .args(["--print", "cfg"])
        .output()
        .map_err(Error::unreadable(rustc))?;
    let conditions = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || conditions.is_empty() {
        let problem = String::from_utf8_lossy(&output.stderr);
        return Err(Error::Mismatch(format!(
            "rustc can't tell what holds for {root}: {problem}"
        )));
    }
    let lines = conditions.lines().map(|line| format!("  {line}\n"));
    Ok(format!("{root}\n{}", lines.collect::<String>()))
}

/// Reads the record at `path`.
pub fn read(path: &Path) -> Result<Vec<Build>, Error> {
    let name = path.display();
    let text = fs::read_to_string(path).map_err(|error| {
        Error::Mismatch(format!(
            "{name}: {error}. A report needs a record of its builds, as the README explains"
        ))
    })?;
    parse(&name.to_string(), &text)
}

fn parse(path: &str, text: &str) -> Result<Vec<Build>, Error> {
    let mut builds: Vec<Build> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        match (line.strip_prefix("  "), builds.last_mut()) {
            (Some(condition), Some(build)) => {
                build.conditions.insert(condition.to_owned());
            }
            (Some(_), None) => {
                return Err(Error::malformed(
                    path,
                    index + 1,
                    "a condition without a build",
                ));
            }
            (None, _) => builds.push(Build {
                root: line.to_owned(),
                conditions: BTreeSet::new(),
            }),
        }
    }
    match builds.iter().find(|build| build.conditions.is_empty()) {
        Some(build) => {
            let problem = format!(
                "nothing holds for {}, so the record was cut off",
                build.root
            );
            Err(Error::malformed(path, text.lines().count(), problem))
        }
        None => Ok(builds),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_builds_with_what_holds() {
        let text = "crates/a/src/lib.rs\n  feature=\"b\"\n  unix\ncrates/a/src/lib.rs\n  test\n";
        let builds = parse("a.builds", text).unwrap();
        let conditions = |names: &[&str]| names.iter().map(ToString::to_string).collect();
        let build = |names| Build {
            root: "crates/a/src/lib.rs".to_owned(),
            conditions: conditions(names),
        };
        assert_eq!(
            builds,
            [build(&["feature=\"b\"", "unix"]), build(&["test"])]
        );
    }

    #[test]
    fn a_damaged_record_is_refused() {
        let cases = [
            ("  unix\n", "a.builds:1: a condition without a build"),
            ("a.rs\nb.rs\n  unix\n", "a.builds:3: nothing holds for a.rs"),
            ("a.rs\n  unix\nb.rs\n", "a.builds:3: nothing holds for b.rs"),
        ];
        for (text, expected) in cases {
            let error = parse("a.builds", text).unwrap_err().to_string();
            assert!(error.starts_with(expected), "{error}");
        }
    }
}
