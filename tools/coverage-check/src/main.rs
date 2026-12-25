//! Runs the check from the command line.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "Allowed in tools."
)]

extern crate alloc;

use alloc::collections::{BTreeMap, BTreeSet};
use argh::FromArgs;
use coverage_check::{
    check::{self, CheckedFiles, Kind, Measured},
    crates::Crates,
    error::Error,
    exceptions, lcov, record,
};
use std::{
    env,
    ffi::OsString,
    panic::resume_unwind,
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
};

/// As much as a main thread has on Linux.
const STACK_BYTES: usize = 8 * 1024 * 1024;

/// Checks the test coverage of Bevy's crates. Fails on uncovered lines, on
/// code that no run compiled, and on exceptions that no longer apply.
#[derive(FromArgs)]
struct Args {
    /// an LCOV report, with the record of its builds beside it, as the README
    /// explains. Repeat it to join several, all made from this commit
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
    // Cargo's first argument is the compiler. An option means that somebody
    // wants to check while the variable is still set.
    let is_compiler = |name: &OsString| !name.to_string_lossy().starts_with('-');
    if let Some(path) = env::var_os(record::VARIABLE)
        && arguments.first().is_some_and(is_compiler)
    {
        return compile(Path::new(&path), &arguments);
    }
    let arguments = arguments.iter().map(|name| name.to_string_lossy());
    let arguments: Vec<_> = arguments.collect();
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
    match run_with_enough_stack(&args) {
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
            let variable = record::VARIABLE;
            eprintln!("error: {error}. {variable} is set, so the tool runs the compiler");
            ExitCode::from(2)
        }
    }
}

/// Runs the check in a thread of its own. The main one only has 1 MiB of stack
/// on Windows, which is too little to read deeply nested code.
fn run_with_enough_stack(args: &Args) -> Result<bool, Error> {
    // Messages of panics name the thread.
    let thread = thread::Builder::new()
        .name("check".to_owned())
        .stack_size(STACK_BYTES);
    thread::scope(|scope| {
        let check = thread.spawn_scoped(scope, || run(args));
        let check =
            check.map_err(|error| Error::Mismatch(format!("can't start a thread: {error}")))?;
        check.join().unwrap_or_else(|panic| resume_unwind(panic))
    })
}

/// Checks everything asked for, and returns whether all of it passed.
fn run(args: &Args) -> Result<bool, Error> {
    let all = Crates::find(&args.root)?;
    let crates = all.select(&args.crates)?;
    let default_list = args.root.join("coverage-exceptions.toml");
    let list = args.exceptions.as_ref().unwrap_or(&default_list);
    let exceptions = exceptions::read(list)?;
    let reports = read_reports(&args.lcov, &crates)?;

    let mut files = check::check(&args.root, &crates, &reports)?;
    let failures = exceptions::apply(&exceptions, &all, &crates, &mut files);

    for file in files.values() {
        for finding in &file.findings {
            println!("{}", file.describe(*finding));
        }
    }
    for failure in &failures {
        println!("{}:{failure}", list.display());
    }
    for (path, file) in &files {
        for (line, name) in &file.source.hiding_macros {
            println!("{path}:{line}: note: {name}! has branches or conditions, so read it");
        }
    }
    for (name, paths) in crates.iter() {
        println!("{}", summarize(name, paths, &files));
    }
    Ok(failures.is_empty() && files.values().all(|file| file.findings.is_empty()))
}

/// Reads each report and the record of its builds beside it.
fn read_reports(paths: &[PathBuf], crates: &Crates) -> Result<Vec<Measured>, Error> {
    if paths.is_empty() {
        return Err(Error::Mismatch("no report given with --lcov".to_owned()));
    }
    let read = |path: &PathBuf| {
        let report = lcov::read(path, |file| crates.locate(file))?;
        let name = path.display().to_string();
        let mut builds: BTreeMap<String, Vec<_>> = BTreeMap::new();
        let record = record::read(Path::new(&format!("{name}.builds")))?;
        record::refuse_missing_builds(&name, &report, &record)?;
        for build in record {
            let root = crates.locate(&build.root).map_err(Error::Mismatch)?;
            if let Some(crate_name) = root.and_then(|root| crates.owner(&root)) {
                builds.entry(crate_name).or_default().push(build.conditions);
            }
        }
        Ok(Measured {
            name,
            report,
            builds,
        })
    };
    paths.iter().map(read).collect()
}

fn summarize(name: &str, paths: &BTreeSet<String>, files: &CheckedFiles) -> String {
    let checked: Vec<_> = paths.iter().filter_map(|path| files.get(path)).collect();
    let counts: Vec<_> = checked
        .iter()
        .flat_map(|file| file.lines.values())
        .collect();
    let lines = counts.len();
    let covered = counts.iter().filter(|count| ***count > 0).count();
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
