//! Records which conditions held in each build of a crate, and reads that.
//!
//! Cargo calls this tool in place of rustc if `RUSTC_WORKSPACE_WRAPPER` names
//! it. It then lets rustc do its work, asks it what holds with the arguments of
//! that call, and notes it in the file that `COVERAGE_CHECK_RECORD` names.

use crate::{error::Error, lcov::Report};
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
    /// The crate's name.
    pub crate_name: String,
    /// The file that the crate starts with, as Cargo names it.
    pub root: String,
    /// All conditions that hold, such as `unix` and `feature="a"`.
    pub conditions: BTreeSet<String>,
}

/// Runs the command, a call of rustc, and records it if it compiled a crate.
pub fn run(record: &Path, command: &[OsString]) -> Result<ExitStatus, Error> {
    let Some((rustc, arguments)) = command.split_first() else {
        return Err(Error::Mismatch("Cargo gave no command to run".to_owned()));
    };
    let rustc = Path::new(rustc);
    let status = Command::new(rustc).args(arguments).status();
    let status = status.map_err(Error::unreadable(rustc))?;
    let names = names(arguments)?;
    // Cargo also asks for the version, and for facts about no real crate.
    let has = |option: &str| names.iter().any(|name| name.starts_with(option));
    if status.success() && has("--crate-name") && !has("--print") {
        let entry = describe(rustc, arguments, &names)?;
        let file = OpenOptions::new().create(true).append(true).open(record);
        // One write for each entry, since Cargo runs several calls at a time.
        file.and_then(|mut file| file.write_all(entry.as_bytes()))
            .map_err(Error::unreadable(record))?;
    }
    Ok(status)
}

/// The arguments with those from files that are given as `@path`, one in each
/// line. Cargo does that if there are too many for one call, for which Windows
/// has the lowest limit.
fn names(arguments: &[OsString]) -> Result<Vec<String>, Error> {
    let mut names = Vec::new();
    for argument in arguments {
        let name = argument.to_string_lossy();
        match name.strip_prefix('@') {
            Some(path) => {
                let text = fs::read_to_string(path).map_err(Error::unreadable(Path::new(path)))?;
                names.extend(text.lines().map(str::to_owned));
            }
            None => names.push(name.into_owned()),
        }
    }
    Ok(names)
}

/// The entry for a call: the crate's name and first file, and a line for each
/// condition.
fn describe(rustc: &Path, arguments: &[OsString], names: &[String]) -> Result<String, Error> {
    let mut names = names.iter();
    let mut from_name = names.clone().skip_while(|name| *name != "--crate-name");
    let crate_name = from_name.nth(1).map_or("", String::as_str);
    let root = names.find(|name| name.ends_with(".rs") && !name.starts_with('-'));
    let root = root.ok_or_else(|| Error::Mismatch("Cargo named no source file".to_owned()))?;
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
    Ok(format!(
        "{crate_name} {root}\n{}",
        lines.collect::<String>()
    ))
}

/// Refuses a record without all builds that the report's function names tell
/// of. It can have more, as not every build leaves functions in the report.
pub fn refuse_missing_builds(name: &str, report: &Report, record: &[Build]) -> Result<(), Error> {
    for (crate_name, hashes) in &report.builds {
        let recorded = record
            .iter()
            .filter(|build| build.crate_name == *crate_name);
        let (recorded, reported) = (recorded.count(), hashes.len());
        // Those without any aren't from this workspace, or are missed later.
        if recorded > 0 && recorded < reported {
            return Err(Error::Mismatch(format!(
                "{name} is from {reported} builds of {crate_name}, but its record has {recorded}. \
                 Measure again after `cargo llvm-cov clean`"
            )));
        }
    }
    Ok(())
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
    for line in text.lines() {
        match (line.strip_prefix("  "), builds.last_mut()) {
            (Some(condition), Some(build)) => {
                build.conditions.insert(condition.to_owned());
            }
            _ => {
                let (crate_name, root) = line.split_once(' ').unwrap_or_default();
                builds.push(Build {
                    crate_name: crate_name.to_owned(),
                    root: root.to_owned(),
                    conditions: BTreeSet::new(),
                });
            }
        }
    }
    // Something always holds, so one without conditions was cut off.
    let is_damaged = |build: &Build| build.crate_name.is_empty() || build.conditions.is_empty();
    if builds.iter().any(is_damaged) {
        let problem = format!("{path} is damaged, so measure again");
        return Err(Error::Mismatch(problem));
    }
    Ok(builds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_builds_with_what_holds() {
        let text =
            "a crates/a/src/lib.rs\n  feature=\"b\"\n  unix\na crates/a/src/lib.rs\n  test\n";
        let builds = parse("a.builds", text).unwrap();
        let conditions = |names: &[&str]| names.iter().map(ToString::to_string).collect();
        let build = |names| Build {
            crate_name: "a".to_owned(),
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
            "  unix\n",
            "a a.rs\nb b.rs\n  unix\n",
            "a a.rs\n  unix\nb b.rs\n",
            "a.rs\n  unix\n",
        ];
        for text in cases {
            let error = parse("a.builds", text).unwrap_err().to_string();
            assert_eq!(error, "a.builds is damaged, so measure again");
        }
    }
}
