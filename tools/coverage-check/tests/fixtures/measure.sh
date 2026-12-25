#!/usr/bin/env bash
# =============================================================================
# Script: measure.sh
# Description: Measures the workspace in sample/ and writes the reports that
#              the tests of coverage-check read. Run it after a change there.
# Usage: tools/coverage-check/tests/fixtures/measure.sh
#   Works on a copy below the repository's target folder, since cargo-llvm-cov
#   leaves out everything in a folder called "tests". Replaces default.lcov
#   and rounding.lcov next to this script. The copy's path is replaced by
#   /build/bevy, so that the reports don't depend on where they were made.
# =============================================================================
set -euo pipefail

FIXTURES="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly FIXTURES
readonly COPY="${FIXTURES}/../../../../target/coverage-fixture"

#######################################
# How: Run the copy's tests, and write a report without the copy's real path.
# Parameters:
#   $1 - the copy, as an absolute path
#   $2 - name of the report
#   $@ - further arguments for cargo llvm-cov
# Globals:
#   FIXTURES (read)
# Returns:
#   0 - written; the failing command's status otherwise
# Stdout: the tests' output
# Stderr: cargo's messages
#######################################
function measure() {
  local copy="$1"
  local report="$2"
  shift 2
  cargo llvm-cov --manifest-path "${copy}/Cargo.toml" --workspace --lcov \
    --output-path "${copy}/report.lcov" "$@"
  sed "s|${copy}|/build/bevy|" "${copy}/report.lcov" > "${FIXTURES}/${report}"
}

#######################################
# How: Copy the workspace, and measure it without and with its feature.
# Globals:
#   COPY, FIXTURES (read)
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
  measure "${copy}" default.lcov
  measure "${copy}" rounding.lcov --features shapes/rounding
}

main
