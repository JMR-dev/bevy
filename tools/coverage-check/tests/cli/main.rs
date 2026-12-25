//! Runs the tool on a small workspace that was really measured.

mod exceptions;
mod notes;
mod recording;
mod systems;
mod traps;
mod tricks;
mod usage;
mod wrapped;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const DEFAULT: &str = "default.lcov";
const FEATURES: &str = "features.lcov";

/// Everything the tool finds in the crate `shapes` when both reports are joined.
const ALL_FINDINGS: &[&str] = &[
    "crates/shapes/names/src/lib.rs:7: uncovered in name: 4 => \"rectangle\",",
    "crates/shapes/src/area.rs:16: uncovered in Rectangle::square: pub const fn square(side: f32) -> Self {",
    "crates/shapes/src/area.rs:17: uncovered in Rectangle::square: Self {",
    "crates/shapes/src/area.rs:18: uncovered in Rectangle::square: width: side,",
    "crates/shapes/src/area.rs:19: uncovered in Rectangle::square: height: side,",
    "crates/shapes/src/area.rs:20: uncovered in Rectangle::square: }",
    "crates/shapes/src/area.rs:21: uncovered in Rectangle::square: }",
    "crates/shapes/src/area.rs:30: uncovered in Rectangle::corner: _ => unreachable!(),",
    "crates/shapes/src/area.rs:35: uncovered in Rectangle::turned: pub fn turned(&self) -> Self {",
    "crates/shapes/src/area.rs:36: uncovered in Rectangle::turned: Self {",
    "crates/shapes/src/area.rs:37: uncovered in Rectangle::turned: width: self.height,",
    "crates/shapes/src/area.rs:38: uncovered in Rectangle::turned: height: self.width,",
    "crates/shapes/src/area.rs:39: uncovered in Rectangle::turned: }",
    "crates/shapes/src/area.rs:40: uncovered in Rectangle::turned: }",
    "crates/shapes/src/area.rs:59: uncovered in <(f32, f32) as From<Rectangle>>::from: fn from(rectangle: Rectangle) -> Self {",
    "crates/shapes/src/area.rs:60: uncovered in <(f32, f32) as From<Rectangle>>::from: (rectangle.width, rectangle.height)",
    "crates/shapes/src/area.rs:61: uncovered in <(f32, f32) as From<Rectangle>>::from: }",
    "crates/shapes/src/area.rs:69: uncovered in larger: second.area()",
    "crates/shapes/src/conditional.rs:5-7: not compiled in separator if windows: pub fn separator() -> char {",
    "crates/shapes/src/conditional.rs:24-27: not compiled in describe if target_arch = \"wasm32\": #[cfg(target_arch = \"wasm32\")]",
    "crates/shapes/src/conditional.rs:28-29: not compiled in describe if windows: #[cfg(windows)]",
    "crates/shapes/src/conditional.rs:33-34: not compiled in describe if target_os = \"android\": #[cfg(target_os = \"android\")]",
    "crates/shapes/src/generated.rs:16: uncovered in impl_sides!::corners if ?: pub fn corners(&self) -> u32 {",
    "crates/shapes/src/generated.rs:17: uncovered in impl_sides!::corners if ?: self.sides()",
    "crates/shapes/src/generated.rs:18: uncovered in impl_sides!::corners if ?: }",
    "crates/shapes/src/generated.rs:35-37: not compiled in on_the_web!::window_sides if ?: pub fn window_sides() -> u32 {",
    "crates/shapes/src/platform.rs:9-11: not compiled in canvas_title if target_arch = \"wasm32\": target_arch = \"wasm32\" => {",
    "crates/shapes/src/platform.rs:17-19: not compiled in canvas_title if windows: windows => {",
    "crates/shapes/src/platform.rs:48-51: not compiled in TITLE if windows: #[cfg(windows)]",
    "crates/shapes/src/platform.rs:60: not compiled in CLOSE_KEY if windows: pub static CLOSE_KEY: LazyLock<String> = LazyLock::new(|| String::from(\"Alt F4\"));",
    "crates/shapes/src/web.rs:4-6: not compiled in canvas_pixels if target_arch = \"wasm32\": pub fn canvas_pixels(width: u32, height: u32) -> u32 {",
];

struct Outcome {
    code: Option<i32>,
    output: String,
    errors: String,
}

impl Outcome {
    /// The lines that name a finding.
    fn findings(&self) -> Vec<&str> {
        let is_finding =
            |line: &&str| line.contains(": uncovered in ") || line.contains("not compiled in ");
        self.output.lines().filter(is_finding).collect()
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Writes a file for one test, below the folder that Cargo gives to tests.
fn temporary(name: &str, content: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, content).unwrap();
    path
}

/// Writes a report for one test, with the record of the one without features.
fn temporary_report(name: &str, content: &str) -> PathBuf {
    let record = fs::read_to_string(fixtures().join("default.lcov.builds")).unwrap();
    temporary(&format!("{name}.builds"), &record);
    temporary(name, content)
}

fn check(reports: &[PathBuf], exceptions: &Path, crates: &[&str]) -> Outcome {
    let mut command = Command::new(env!("CARGO_BIN_EXE_coverage-check"));
    command.arg("--root").arg(fixtures().join("sample"));
    command.arg("--exceptions").arg(exceptions);
    for report in reports {
        command.arg("--lcov").arg(report);
    }
    outcome(command.args(crates))
}

fn outcome(command: &mut Command) -> Outcome {
    let output = command.output().unwrap();
    Outcome {
        code: output.status.code(),
        output: String::from_utf8(output.stdout).unwrap(),
        errors: String::from_utf8(output.stderr).unwrap(),
    }
}

/// Checks the crate `shapes` with both reports and these exceptions.
fn check_with(name: &str, exceptions: &str) -> Outcome {
    let exceptions = temporary(name, exceptions);
    let reports = [DEFAULT, FEATURES].map(|report| fixtures().join(report));
    check(&reports, &exceptions, &["shapes"])
}

#[test]
fn names_every_uncovered_line_and_all_code_that_was_not_compiled() {
    let outcome = check_with("none.toml", "");
    assert_eq!(outcome.findings(), ALL_FINDINGS, "{}", outcome.errors);
    assert_eq!(outcome.code, Some(1));
}

#[test]
fn joins_reports_by_line() {
    let exceptions = temporary("join.toml", "");
    let rounded = "crates/shapes/src/conditional.rs:17-19: not compiled in rounded if \
                   feature = \"rounding\": pub fn rounded(length: f32) -> f32 {";
    let one = check(&[fixtures().join(DEFAULT)], &exceptions, &["shapes"]);
    assert!(one.findings().contains(&rounded));

    // Either order, since the line is missing from one report only.
    for names in [[DEFAULT, FEATURES], [FEATURES, DEFAULT]] {
        let reports = names.map(|name| fixtures().join(name));
        let both = check(&reports, &exceptions, &["shapes"]);
        assert_eq!(both.findings(), ALL_FINDINGS);
    }
}

#[test]
fn a_line_counts_if_any_report_ran_it() {
    let exceptions = temporary("any.toml", "");
    let report = fs::read_to_string(fixtures().join(DEFAULT)).unwrap();
    // As if another run had asked for a rectangle's name.
    let other = temporary_report("other.lcov", &report.replace("DA:7,0", "DA:7,1"));
    let reports = [other, fixtures().join(DEFAULT)];
    let outcome = check(&reports, &exceptions, &["shapes/names"]);
    assert_eq!(outcome.findings(), [""; 0], "{}", outcome.errors);
    assert_eq!(outcome.code, Some(0));
}

#[test]
fn checks_only_the_crates_it_is_told_to() {
    let exceptions = temporary("crates.toml", "");
    let report = [fixtures().join(FEATURES)];
    let inner = check(&report, &exceptions, &["shapes/names"]);
    assert_eq!(inner.findings(), &ALL_FINDINGS[..1]);

    // A crate's folder includes the crates inside it.
    let outer = check(&report, &exceptions, &["shapes"]);
    assert_eq!(outer.findings(), ALL_FINDINGS);

    let unknown = check(&report, &exceptions, &["shape"]);
    assert_eq!(unknown.code, Some(2));
    assert!(
        unknown.errors.contains("crates/shape"),
        "{}",
        unknown.errors
    );
}

#[test]
fn summarizes_each_crate_without_its_tests() {
    let outcome = check_with("summary.toml", "");
    let expected = [
        "shapes: 45 of 65 lines covered (69.2%), 20 uncovered, 10 not compiled, 0 unclear, \
         0 excepted",
        "shapes/names: 5 of 6 lines covered (83.3%), 1 uncovered, 0 not compiled, 0 unclear, \
         0 excepted",
    ];
    for line in expected {
        assert!(
            outcome.output.lines().any(|found| found == line),
            "{}",
            outcome.output
        );
    }
}

#[test]
fn exceptions_excuse_exactly_what_they_quote() {
    let outcome = check_with(
        "excuse.toml",
        r#"
[[exception]]
file = "crates/shapes/src/area.rs"
function = "Rectangle::corner"
code = "_ => unreachable!(),"
count = 1
kind = "unreachable"
reason = "The remainder of a division by 4 is below 4."

[[exception]]
file = "crates/shapes/src/area.rs"
function = "Rectangle::turned"
code = """
pub fn turned(&self) -> Self {
    Self {
        width: self.height,
        height: self.width,
    }
}
"""
count = 1
kind = "unreachable"
reason = "Several lines in a row can be quoted at once."

[[exception]]
file = "crates/shapes/src/web.rs"
function = "canvas_pixels"
condition = 'target_arch = "wasm32"'
code = """
pub fn canvas_pixels(width: u32, height: u32) -> u32 {
    width * height
}
"""
count = 1
kind = "not-compiled"
reason = "Only the web has a canvas."
"#,
    );
    let excused = |line: &&str| {
        line.contains("Rectangle::corner")
            || line.contains("Rectangle::turned")
            || line.contains("canvas_pixels")
    };
    let left: Vec<_> = ALL_FINDINGS
        .iter()
        .copied()
        .filter(|line| !excused(line))
        .collect();
    assert_eq!(outcome.findings(), left, "{}", outcome.errors);
    assert!(
        !outcome.output.contains(": exception in "),
        "{}",
        outcome.output
    );
    assert!(
        outcome
            .output
            .contains("9 not compiled, 0 unclear, 8 excepted"),
        "{}",
        outcome.output
    );
}

#[test]
fn an_exception_quotes_all_of_what_was_not_compiled() {
    let attempt = |function: &str, code: &str| {
        let entry = exception(function, code, 1, "not-compiled") + "condition = 'windows'\n";
        check_with("whole.toml", &entry.replace("area.rs", "conditional.rs"))
    };
    let parts = [
        ("describe", "#[cfg(windows)]", "28-29"),
        ("separator", "pub fn separator() -> char {\n'\\\\'", "5-7"),
    ];
    for (function, code, lines) in parts {
        let outcome = attempt(function, code);
        let expected = format!("quotes too little of the finding at lines {lines}: ");
        assert!(outcome.output.contains(&expected), "{}", outcome.output);
        assert!(outcome.output.contains("0 excepted"), "{}", outcome.output);
    }
    let whole = "#[cfg(windows)]\ntext.push_str(\" on Windows\");";
    let outcome = attempt("describe", whole);
    assert!(
        !outcome.output.contains(": exception in "),
        "{}",
        outcome.output
    );
    assert!(outcome.output.contains("1 excepted"), "{}", outcome.output);
}

/// One exception for the fixture, with these fields changed.
fn exception(function: &str, code: &str, count: usize, kind: &str) -> String {
    format!(
        "[[exception]]\nfile = \"crates/shapes/src/area.rs\"\nfunction = \"{function}\"\n\
         code = '''{code}'''\ncount = {count}\nkind = \"{kind}\"\nreason = \"A test.\"\n"
    )
}

#[test]
fn an_exception_that_no_longer_applies_fails() {
    let unreachable = "_ => unreachable!(),";
    let stale = [
        (
            "the function was renamed",
            exception("Rectangle::edge", unreachable, 1, "unreachable"),
        ),
        (
            "the code changed",
            exception("Rectangle::corner", "_ => panic!(),", 1, "unreachable"),
        ),
        (
            "a test covers the line",
            exception("Rectangle::corner", "0 => (0.0, 0.0),", 1, "unreachable"),
        ),
        (
            "the code is compiled now",
            exception("Rectangle::corner", unreachable, 1, "not-compiled"),
        ),
        (
            "tests aren't checked",
            exception(
                "tests::expect_positive",
                "panic!(\"this line of a test is never run\");",
                1,
                "unreachable",
            ),
        ),
        (
            "it repeats another",
            exception("Rectangle::corner", unreachable, 1, "unreachable").repeat(2),
        ),
    ];
    for (why, exceptions) in stale {
        let outcome = check_with("stale.toml", &exceptions);
        assert!(
            outcome.output.contains("no longer applies"),
            "{why}: {}",
            outcome.output
        );
        assert_eq!(outcome.code, Some(1), "{why}");
    }
}

#[test]
fn an_exception_for_a_missing_file_fails_if_its_crate_is_checked() {
    let entry = exception("canvas", "}", 1, "unreachable").replace("area.rs", "gone.rs");
    let exceptions = temporary("gone.toml", &entry);
    let report = [fixtures().join(FEATURES)];
    let checked = check(&report, &exceptions, &["shapes"]);
    assert!(
        checked.output.contains("no longer applies"),
        "{}",
        checked.output
    );
    let other = check(&report, &exceptions, &["shapes/names"]);
    assert!(
        !other.output.contains("no longer applies"),
        "{}",
        other.output
    );
}

#[test]
fn an_exception_for_no_crate_fails_whatever_is_checked() {
    let report = [fixtures().join(FEATURES)];
    for file in ["crates/gone/src/lib.rs", "crate/shapes/src/area.rs"] {
        let entry = exception("corner", "}", 1, "unreachable");
        let entry = entry.replace("crates/shapes/src/area.rs", file);
        let exceptions = temporary("orphan.toml", &entry);
        let outcome = check(&report, &exceptions, &["shapes/names"]);
        assert!(
            outcome.output.contains("is in no crate"),
            "{}",
            outcome.output
        );
        assert_eq!(outcome.code, Some(1));
    }
}

#[test]
fn an_exception_with_the_wrong_count_fails() {
    let entry = exception(
        "Rectangle::corner",
        "_ => unreachable!(),",
        2,
        "unreachable",
    );
    let outcome = check_with("count.toml", &entry);
    assert!(
        outcome
            .output
            .contains("expected 2 times, found 1 (line 30)"),
        "{}",
        outcome.output
    );
    assert_eq!(outcome.code, Some(1));
}

#[test]
fn malformed_input_is_named_by_file_and_line() {
    let good = fixtures().join(DEFAULT);
    let none = temporary("fine.toml", "");
    let broken = temporary(
        "broken.lcov",
        "SF:/build/bevy/crates/shapes/src/area.rs\nDA:x,1\n",
    );
    let outcome = check(&[broken], &none, &[]);
    assert_eq!(outcome.code, Some(2));
    assert!(
        outcome.errors.contains("broken.lcov:2: "),
        "{}",
        outcome.errors
    );

    let vague = exception("Rectangle::corner", "}", 1, "whatever");
    let outcome = check(&[good], &temporary("vague.toml", &vague), &[]);
    assert_eq!(outcome.code, Some(2));
    assert!(
        outcome.errors.contains("vague.toml:6: "),
        "{}",
        outcome.errors
    );
}

#[test]
fn a_report_from_another_commit_is_refused() {
    let none = temporary("commit.toml", "");
    let report = fs::read_to_string(fixtures().join(DEFAULT)).unwrap();

    let renamed = report.replace("src/area.rs", "src/surface.rs");
    let outcome = check(&[temporary_report("renamed.lcov", &renamed)], &none, &[]);
    assert_eq!(outcome.code, Some(2));
    assert!(outcome.errors.contains("surface.rs"), "{}", outcome.errors);

    let longer = report.replace("DA:91,1", "DA:910,1");
    let outcome = check(&[temporary_report("longer.lcov", &longer)], &none, &[]);
    assert_eq!(outcome.code, Some(2));
    assert!(
        outcome.errors.contains("area.rs has 92 lines"),
        "{}",
        outcome.errors
    );
}
