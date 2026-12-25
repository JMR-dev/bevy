#!/usr/bin/env bash
# =============================================================================
# Script: measure.sh
# Description: Measures the workspace in sample/ and writes the reports that
#              the tests of coverage-check read. Run it after a change there.
# Usage: tools/coverage-check/tests/fixtures/measure.sh
#   Works on a copy below the repository's target folder, since cargo-llvm-cov
#   leaves out everything in a folder called "tests". Replaces default.lcov,
#   features.lcov and merged.lcov next to this script. The copy's path is
#   replaced by /build/bevy, so that the reports don't depend on where they
#   were made.
# =============================================================================
set -euo pipefail

FIXTURES="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly FIXTURES
readonly COPY="${FIXTURES}/../../../../target/coverage-fixture"
readonly FEATURES="shapes/rounding,tricks/remote"

#######################################
# How: Run the copy's tests, keeping what earlier runs measured.
# Parameters:
#   $1 - the copy, as an absolute path
#   $@ - further arguments for cargo llvm-cov
# Returns:
#   0 - all passed; the failing command's status otherwise
# Stdout: the tests' output
# Stderr: cargo's messages
#######################################
function run_tests() {
  local copy="$1"
  shift
  cargo llvm-cov --no-report --workspace \
    --manifest-path "${copy}/Cargo.toml" "$@"
}

#######################################
# How: Report all runs since the last cleaning, without the copy's real path.
# Parameters:
#   $1 - the copy, as an absolute path
#   $2 - name of the report
# Globals:
#   FIXTURES (read)
# Returns:
#   0 - written; the failing command's status otherwise
# Stdout: none
# Stderr: cargo's messages
#######################################
function write_report() {
  cargo llvm-cov report --manifest-path "$1/Cargo.toml" --lcov \
    --output-path "$1/report.lcov"
  sed "s|$1|/build/bevy|" "$1/report.lcov" > "${FIXTURES}/$2"
}

#######################################
# How: Copy the workspace, and measure it with its features and without, each
#      in a report of its own, and then both in one.
# Globals:
#   COPY, FEATURES, FIXTURES (read)
# Returns:
#   0 - measured; the failing command's status otherwise
# Stdout: the tests' output
# Stderr: cargo's messages
#######################################
function main() {
  mkdir -p "${COPY}"
  cp -r "${FIXTURES}/sample/." "${COPY}/"
  local copy
  copy="$(cd "${COPY}" && pwd)"
  cargo llvm-cov clean --workspace --manifest-path "${copy}/Cargo.toml"
  run_tests "${copy}" --features "${FEATURES}"
  write_report "${copy}" features.lcov
  cargo llvm-cov clean --workspace --manifest-path "${copy}/Cargo.toml"
  run_tests "${copy}"
  write_report "${copy}" default.lcov
  run_tests "${copy}" --features "${FEATURES}"
  write_report "${copy}" merged.lcov
}

main
