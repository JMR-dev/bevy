//! Runs the check from the command line.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "Allowed in tools."
)]

extern crate alloc;

use alloc::collections::BTreeSet;
use argh::FromArgs;
use coverage_check::{
    check::{self, CheckedFiles, Kind},
    crates::Crates,
    error::Error,
    exceptions,
    lcov::{self, Report},
    record,
};
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
};

/// Checks the test coverage of Bevy's crates. Fails on uncovered lines, on
/// code that no run compiled, and on exceptions that no longer apply.
#[derive(FromArgs)]
struct Args {
    /// an LCOV report of one build. Repeat it to join several, all made from
    /// this commit
    #[argh(option)]
    lcov: Vec<PathBuf>,

    /// the approved exceptions. By default coverage-exceptions.toml in the root
    #[argh(option)]
    exceptions: Option<PathBuf>,

    /// the root of the checkout. By default the current folder
    #[argh(option, default = "PathBuf::from(\".\")")]
    root: PathBuf,

    /// folders of the crates to check, relative to crates/, such as `bevy_ecs` or
    /// `bevy_ecs/macros`. By default all of them
    #[argh(positional)]
    crates: Vec<String>,
}

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if let Some(path) = env::var_os(record::VARIABLE) {
        return compile(Path::new(&path), &arguments);
    }
    let arguments: Vec<_> = arguments
        .iter()
        .map(|name| name.to_string_lossy())
        .collect();
    let arguments: Vec<_> = arguments.iter().map(AsRef::as_ref).collect();
    // Not `argh::from_env`, which exits with 1, the code for findings.
    let args = match Args::from_args(&["coverage-check"], &arguments) {
        Ok(args) => args,
        Err(exit) if exit.status.is_ok() => {
            println!("{}", exit.output);
            return ExitCode::SUCCESS;
        }
        Err(exit) => {
            eprintln!("{}\n--help explains the arguments.", exit.output.trim_end());
            return ExitCode::from(2);
        }
    };
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}

/// Runs rustc for Cargo, and exits like it does.
fn compile(record: &Path, command: &[OsString]) -> ExitCode {
    match record::run(record, command) {
        Ok(status) => {
            let code = status.code().and_then(|code| u8::try_from(code).ok());
            ExitCode::from(code.unwrap_or(1))
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Checks everything asked for, and returns whether all of it passed.
fn run(args: &Args) -> Result<bool, Error> {
    let all = Crates::find(&args.root)?;
    let crates = all.select(&args.crates)?;
    let default_list = args.root.join("coverage-exceptions.toml");
    let list = args.exceptions.as_ref().unwrap_or(&default_list);
    let exceptions = exceptions::read(list)?;
    let reports = read_reports(&args.lcov, &crates)?;

    let (mut files, warnings) = check::check(&args.root, &crates, reports)?;
    for warning in &warnings {
        eprintln!("warning: {warning}.");
    }
    let failures = exceptions::apply(&exceptions, &all, &crates, &mut files);

    for file in files.values() {
        for finding in &file.findings {
            println!("{}", file.describe(*finding));
        }
    }
    for failure in &failures {
        println!("{}:{failure}", list.display());
    }
    for (name, paths) in crates.iter() {
        println!("{}", summarize(name, paths, &files));
    }
    Ok(failures.is_empty() && files.values().all(|file| file.findings.is_empty()))
}

/// Reads the reports with their names.
fn read_reports(paths: &[PathBuf], crates: &Crates) -> Result<Vec<(String, Report)>, Error> {
    if paths.is_empty() {
        return Err(Error::Mismatch("no report given with --lcov".to_owned()));
    }
    let read = |path: &PathBuf| {
        let mut report = Report::new();
        lcov::read_file(path, |file| crates.locate(file), &mut report)?;
        Ok((path.display().to_string(), report))
    };
    paths.iter().map(read).collect()
}

fn summarize(name: &str, paths: &BTreeSet<String>, files: &CheckedFiles) -> String {
    let checked: Vec<_> = paths.iter().filter_map(|path| files.get(path)).collect();
    let lines: usize = checked.iter().map(|file| file.lines.len()).sum();
    let covered: usize = checked
        .iter()
        .map(|file| file.lines.values().filter(|count| **count > 0).count())
        .sum();
    let excused: usize = checked.iter().map(|file| file.excused).sum();
    let count = |kind: Kind| -> usize {
        let findings = checked.iter().flat_map(|file| &file.findings);
        findings.filter(|finding| finding.kind == kind).count()
    };
    let share = match lines {
        0 => String::new(),
        _ => format!(" ({:.1}%)", 100.0 * covered as f64 / lines as f64),
    };
    format!(
        "{}: {covered} of {lines} lines covered{share}, {} uncovered, {} not compiled, {} unclear, \
         {excused} excepted",
        name.trim_start_matches("crates/"),
        count(Kind::Unreachable),
        count(Kind::NotCompiled),
        count(Kind::Unclear),
    )
}
