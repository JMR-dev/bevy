//! Runs the tool in place of rustc, as Cargo does.

use super::*;
use std::{env, ffi::OsString};

/// A crate in a checkout of its own.
struct Sample {
    root: PathBuf,
    record: PathBuf,
}

impl Sample {
    fn new(name: &str, code: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(root.join("crates/a/src")).unwrap();
        fs::write(root.join("crates/a/src/lib.rs"), code).unwrap();
        // Empty, as entries are appended.
        let record = temporary(&format!("{name}.lcov.builds"), "");
        Self { root, record }
    }

    /// The arguments that Cargo would give rustc, with paths of this system.
    fn arguments(&self) -> Vec<String> {
        let source: PathBuf = ["crates", "a", "src", "lib.rs"].iter().collect();
        let source = source.to_str().unwrap();
        let options = "--crate-name a --edition=2024 --crate-type lib --emit=metadata";
        let options = options.split(' ').chain([source, "--out-dir", "."]);
        let options = options.chain(["--cfg", "feature=\"b\""]);
        options.map(str::to_owned).collect()
    }

    /// Lets the tool compile with these arguments.
    fn compile(&self, arguments: &[String]) -> Outcome {
        let rustc = env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_coverage-check"));
        command.current_dir(&self.root);
        command.env("COVERAGE_CHECK_RECORD", &self.record);
        outcome(command.arg(rustc).args(arguments))
    }

    /// Checks the crate with a report of its second line.
    fn check(&self, name: &str) -> Outcome {
        let text = "SF:/b/crates/a/src/lib.rs\nDA:2,1\nend_of_record\n";
        let report = temporary(&format!("{name}.lcov"), text);
        let mut command = Command::new(env!("CARGO_BIN_EXE_coverage-check"));
        command
            .arg("--root")
            .arg(&self.root)
            .arg("--lcov")
            .arg(report);
        command
            .arg("--exceptions")
            .arg(temporary("recording.toml", ""));
        outcome(&mut command)
    }
}

const CODE: &str =
    "#[cfg(feature = \"b\")]\npub fn b() {}\n#[cfg(feature = \"c\")]\npub fn c() {}\n";

#[test]
fn a_record_of_rustc_tells_what_was_compiled() {
    let sample = Sample::new("recorded", CODE);
    let compiled = sample.compile(&sample.arguments());
    assert_eq!(compiled.code, Some(0), "{}", compiled.errors);
    assert!(sample.root.join("liba.rmeta").exists());
    let outcome = sample.check("recorded");
    let expected = "crates/a/src/lib.rs:4: not compiled in c if feature = \"c\": pub fn c() {}";
    assert_eq!(outcome.findings(), [expected], "{}", outcome.errors);
}

/// Cargo does that if there are too many for one call, which is soon the case
/// on Windows.
#[test]
fn arguments_can_be_in_a_file() {
    let sample = Sample::new("argument-file", CODE);
    let file = temporary("arguments.txt", &sample.arguments().join("\n"));
    let compiled = sample.compile(&[format!("@{}", file.to_str().unwrap())]);
    assert_eq!(compiled.code, Some(0), "{}", compiled.errors);
    let record = fs::read_to_string(&sample.record).unwrap();
    assert!(record.starts_with("a crates"), "{record}");
    assert!(record.contains("\n  feature=\"b\"\n"), "{record}");
}

#[test]
fn errors_of_rustc_are_passed_on() {
    let sample = Sample::new("broken", "fn a( {}\n");
    let compiled = sample.compile(&sample.arguments());
    assert_eq!(compiled.code, Some(1), "{}", compiled.errors);
    assert!(compiled.errors.contains("lib.rs"), "{}", compiled.errors);
}
