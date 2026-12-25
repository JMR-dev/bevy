#!/usr/bin/env bash
# =============================================================================
# Script: vulkan-device-tests.sh
# Description: Runs the tests of the Vulkan crates that need a device, on Mesa's
#              software driver, and fails if one skips itself that
#              vulkan-device-tests-skips.txt doesn't list. Such a test counts as
#              passed, so without this check nobody would notice that the driver
#              or the tests' own search for features lost something.
# Usage: vulkan-device-tests.sh
#   Run it from the root of the repository. VK_DRIVER_FILES can name another
#   driver than Mesa's software one.
# =============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly SCRIPT_DIR
readonly EXPECTED_SKIPS="${SCRIPT_DIR}/vulkan-device-tests-skips.txt"
readonly PACKAGES=(bevy_vulkan_rhi bevy_vulkan)
# GitHub shows this file on the page of the run
readonly SUMMARY="${GITHUB_STEP_SUMMARY:-/dev/null}"

LOGS="$(mktemp --directory)"
readonly LOGS
trap 'rm -rf "${LOGS}"' EXIT

#######################################
# How: Let the Vulkan loader see only Mesa's software driver, unless the caller
#   chose one. The driver's file has the processor in its name on some systems.
# Parameters: none
# Returns:
#   0 - VK_DRIVER_FILES is set; 1 if there is no such driver
# Stdout: none
# Stderr: a message if there is no such driver
#######################################
function choose_driver() {
  if [[ -n "${VK_DRIVER_FILES:-}" ]]; then
    return 0
  fi
  local file
  for file in /usr/share/vulkan/icd.d/lvp_icd{.json,."$(uname -m)".json}; do
    if [[ -f "${file}" ]]; then
      export VK_DRIVER_FILES="${file}"
      return 0
    fi
  done
  echo "::error::Mesa's software driver isn't installed" >&2
  return 1
}

#######################################
# How: Print a title and the lines of a file, also on the run's page, where the
#   indentation makes them a code block. Prints nothing if the file is empty.
# Parameters:
#   $1 - title
#   $2 - file
# Returns: 0
# Stdout: the title and the lines
# Stderr: none
#######################################
function report() {
  if [[ -s "$2" ]]; then
    {
      printf '%s\n\n' "$1"
      sed 's/^/    /' "$2"
      printf '\n'
    } | tee -a "${SUMMARY}"
  fi
}

#######################################
# How: Compare the tests that skipped themselves with those expected to.
# Parameters:
#   $1 - log of the tests
# Returns:
#   0 - no unexpected skip; 1 otherwise
# Stdout: unexpected skips, and expected ones that didn't happen
# Stderr: an error if there was an unexpected skip
#######################################
function check_skips() {
  # The test runner can print the start of a line before the test's own output
  sed --quiet 's/^.*\(SKIP: \)/\1/p' "$1" | sort --unique > "${LOGS}/found"
  sed --quiet '/^SKIP: /p' "${EXPECTED_SKIPS}" | sort --unique > "${LOGS}/expected"
  comm -13 "${LOGS}/expected" "${LOGS}/found" > "${LOGS}/unexpected"
  comm -23 "${LOGS}/expected" "${LOGS}/found" > "${LOGS}/gone"

  local list=".github/scripts/${EXPECTED_SKIPS##*/}"
  report "Skips that ${list} doesn't list:" "${LOGS}/unexpected"
  report "Skips that ${list} lists, but that didn't happen:" "${LOGS}/gone"
  if [[ -s "${LOGS}/unexpected" ]]; then
    echo "::error::tests skipped themselves that ${EXPECTED_SKIPS##*/} doesn't list" >&2
    return 1
  fi
}

#######################################
# How: Run the tests of each package, then check the skips of all.
# Parameters: none
# Returns:
#   0 - all tests passed, or skipped themselves as expected
# Stdout: the test runner's output and the differences in skips
# Stderr: the compiler's output and errors
#######################################
function main() {
  choose_driver
  # Without a device, the tests fail instead of skipping themselves
  export BEVY_VULKAN_DEVICE_TESTS=1
  local package
  for package in "${PACKAGES[@]}"; do
    # The other tests are part of ci.yml
    cargo test -p "${package}" --lib -- --ignored --nocapture | tee -a "${LOGS}/tests"
  done
  check_skips "${LOGS}/tests"
}

main "$@"
