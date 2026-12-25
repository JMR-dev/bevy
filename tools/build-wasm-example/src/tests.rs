use std::{fs, path::Path};

use clap::{error::ErrorKind, Parser};

use crate::Args;

fn parse(options: &[&str]) -> Result<Args, ErrorKind> {
    let command = ["build-wasm-example", "2d_shapes"];
    Args::try_parse_from(command.iter().chain(options)).map_err(|error| error.kind())
}

#[test]
fn embeds_no_config_by_default() {
    assert_eq!(parse(&[]).unwrap().ci_testing_config(), None);
}

#[test]
fn frames_become_a_config_that_exits() {
    let args = parse(&["--frames", "25"]).unwrap();

    assert_eq!(
        args.ci_testing_config().as_deref(),
        Some("(events: [(25, AppExit)])")
    );
}

#[test]
fn embeds_the_given_config_file() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../.github/example-run/testbed_2d.ron"
    );
    let args = parse(&["--ci-testing-config", path]).unwrap();

    assert_eq!(
        args.ci_testing_config(),
        Some(fs::read_to_string(path).unwrap())
    );
}

#[test]
fn refuses_both_frames_and_a_config_file() {
    let error = parse(&["--frames", "25", "--ci-testing-config", "config.ron"]).unwrap_err();

    assert_eq!(error, ErrorKind::ArgumentConflict);
}

// `example-showcase` moves the files from there
#[test]
fn writes_to_the_folder_of_the_web_page_by_default() {
    let args = parse(&["--test"]).unwrap();

    assert_eq!(args.out_dir, Path::new("examples/wasm/target"));
}

#[test]
fn refuses_to_test_files_the_web_page_does_not_load() {
    let error = parse(&["--test", "--out-dir", "elsewhere"]).unwrap_err();

    assert_eq!(error, ErrorKind::ArgumentConflict);
}

#[test]
fn several_examples_can_have_folders_of_their_own() {
    let folder = |options: &[&str]| parse(options).unwrap().out_dir_of("lighting");

    assert_eq!(folder(&["--out-dir", "out"]), Path::new("out"));
    assert_eq!(
        folder(&["--out-dir", "out", "--folder-per-example"]),
        Path::new("out/lighting")
    );
}

#[test]
fn refuses_to_test_folders_the_web_page_does_not_load() {
    let error = parse(&["--test", "--folder-per-example"]).unwrap_err();

    assert_eq!(error, ErrorKind::ArgumentConflict);
}
