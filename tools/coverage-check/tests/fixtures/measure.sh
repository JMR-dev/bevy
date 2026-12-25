#!/usr/bin/env bash
# =============================================================================
# Script: measure.sh
# Description: Measures the workspace in sample/ and writes the reports and
#              records that the tests of coverage-check read. Run it after a
#              change there.
# Usage: tools/coverage-check/tests/fixtures/measure.sh
#   Works on a copy below the repository's target folder, since cargo-llvm-cov
#   leaves out everything in a folder called "tests". Replaces the files
#   *.lcov and *.lcov.builds next to this script. The copy's path is replaced
#   by /build/bevy, so that the reports don't depend on where they were made.
# =============================================================================
set -euo pipefail

FIXTURES="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPOSITORY="$(cd "${FIXTURES}/../../../.." && pwd)"
readonly FIXTURES REPOSITORY
readonly COPY="${REPOSITORY}/target/coverage-fixture"
readonly FEATURES="shapes/rounding,tricks/remote,traps/lines"

#######################################
# How: Run the copy's tests, record the builds, and keep earlier results.
# Parameters:
#   $1 - name of the report that the record belongs to
#   $@ - further arguments for cargo llvm-cov
# Globals:
#   COPY, FIXTURES, REPOSITORY (read)
# Returns:
#   0 - all passed; the failing command's status otherwise
# Stdout: the tests' output
# Stderr: cargo's messages
#######################################
function run_tests() {
  local report="$1"
  shift
  RUSTC_WORKSPACE_WRAPPER="${REPOSITORY}/target/debug/coverage-check" \
    COVERAGE_CHECK_RECORD="${FIXTURES}/${report}.builds" \
    cargo llvm-cov --no-report --manifest-path "${COPY}/Cargo.toml" "$@"
}

#######################################
# How: Report all runs since the last cleaning, without the copy's real path.
# Parameters:
#   $1 - name of the report
# Globals:
#   COPY, FIXTURES (read)
# Returns:
#   0 - written; the failing command's status otherwise
# Stdout: none
# Stderr: cargo's messages
#######################################
function write_report() {
  cargo llvm-cov report --manifest-path "${COPY}/Cargo.toml" --lcov \
    --output-path "${COPY}/report.lcov"
  sed "s|${COPY}|/build/bevy|" "${COPY}/report.lcov" > "${FIXTURES}/$1"
}

#######################################
# How: Measure once, from a clean start.
# Parameters:
#   $1 - name of the report
#   $@ - further arguments for cargo llvm-cov
# Globals:
#   COPY (read)
# Returns:
#   0 - measured; the failing command's status otherwise
# Stdout: the tests' output
# Stderr: cargo's messages
#######################################
function measure() {
  cargo llvm-cov clean --workspace --manifest-path "${COPY}/Cargo.toml"
  run_tests "$@"
  write_report "$1"
}

#######################################
# How: Copy the workspace, and measure it with its features, without tests
#      outside of the library, and without features. Then measure it once more
#      with features, without cleaning, for a report of several builds. The
#      last record lacks a build, since Cargo had it from the run before.
# Globals:
#   COPY, FEATURES, FIXTURES, REPOSITORY (read)
# Returns:
#   0 - measured; the failing command's status otherwise
# Stdout: the tests' output
# Stderr: cargo's messages
#######################################
function main() {
  cargo build --package coverage-check --manifest-path "${REPOSITORY}/Cargo.toml"
  mkdir -p "${COPY}"
  cp -r "${FIXTURES}/sample/." "${COPY}/"
  rm -f "${FIXTURES}"/*.lcov "${FIXTURES}"/*.lcov.builds
  measure features.lcov --workspace --features "${FEATURES}"
  measure library.lcov --package traps --lib
  measure default.lcov --workspace
  cp "${FIXTURES}/default.lcov.builds" "${FIXTURES}/merged.lcov.builds"
  run_tests merged.lcov --workspace --features "${FEATURES}"
  write_report merged.lcov
  cargo llvm-cov clean --workspace --manifest-path "${COPY}/Cargo.toml"
  run_tests earlier.lcov --package traps --test all
  rm "${FIXTURES}/earlier.lcov.builds"
  run_tests late.lcov --package traps
  write_report late.lcov
}

main
