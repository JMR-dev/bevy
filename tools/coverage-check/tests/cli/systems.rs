//! Reports and records from one system that are checked on another.

use super::*;

/// Writes a measured report and its record as Windows would have them, or as
/// Linux would, whatever the line endings of the checkout are.
fn report_from(system: &str, name: &str) -> PathBuf {
    let read = |name: &str| {
        let text = fs::read_to_string(fixtures().join(name)).unwrap();
        text.replace("\r\n", "\n")
    };
    let (mut report, mut record) = (read(name), read(&format!("{name}.builds")));
    if system == "windows" {
        report = with_backslashes(&report, "SF:").replace("SF:\\build", "SF:D:\\a\\b c");
        record = with_backslashes(&record, "");
        report = report.replace('\n', "\r\n");
        record = record.replace('\n', "\r\n");
    }
    let name = format!("{system}-{name}");
    temporary(&format!("{name}.builds"), &record);
    temporary(&name, &report)
}

/// Turns the slashes around in lines that start with this and hold a path.
fn with_backslashes(text: &str, start: &str) -> String {
    let lines = text.lines().map(|line| {
        let is_path = line.starts_with(start) && line.ends_with(".rs");
        let line = match is_path {
            true => line.replace('/', "\\"),
            false => line.to_owned(),
        };
        line + "\n"
    });
    lines.collect()
}

#[test]
fn reports_and_records_work_on_other_systems() {
    let exceptions = temporary("systems.toml", "");
    for system in ["linux", "windows"] {
        let reports = [DEFAULT, FEATURES].map(|name| report_from(system, name));
        let outcome = check(&reports, &exceptions, &["shapes"]);
        assert_eq!(outcome.findings(), ALL_FINDINGS, "{}", outcome.errors);
    }
    let windows = fs::read_to_string(report_from("windows", DEFAULT)).unwrap();
    assert!(windows.contains("SF:D:\\a\\b c\\bevy\\crates\\shapes\\src\\area.rs\r\n"));
}

#[test]
fn line_endings_of_exceptions_do_not_matter() {
    let entry = exception(
        "Rectangle::turned",
        "\npub fn turned(&self) -> Self {\n    Self {\n        width: self.height,\n",
        1,
        "unreachable",
    );
    for entry in [entry.clone(), entry.replace('\n', "\r\n")] {
        let outcome = check_with("endings.toml", &entry);
        assert!(outcome.output.contains("3 excepted"), "{}", outcome.output);
    }
}
