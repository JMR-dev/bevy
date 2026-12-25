#!/usr/bin/env bash
# =============================================================================
# Script: vulkan-device-tests.sh
# Description: Runs the tests of the Vulkan crates that need a device, on Mesa's
#              software driver, and fails if one skips itself that
#              vulkan-device-tests-skips.txt doesn't list. Such a test counts as
#              passed, so without this check nobody would notice that the driver
#              or the tests' own search for features lost something. Also
#              fails if fewer tests ran than the same file asks for.
#              On Mesa's software driver it also runs the renderer's tests
#              that need a real device, those of the atmosphere.
# Usage: vulkan-device-tests.sh
#   Run it from the root of the repository. VK_DRIVER_FILES can name another
#   driver than Mesa's software one. The renderer's tests are left out then:
#   they never run on a GPU.
# =============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly SCRIPT_DIR
readonly EXPECTED_SKIPS="${SCRIPT_DIR}/vulkan-device-tests-skips.txt"
readonly PACKAGES=(bevy_vulkan_rhi bevy_vulkan)
# Its device tests are in a test program of their own, and only for a driver
# that renders on the processor
readonly RENDERER_PACKAGE=bevy_render_noop_tests
readonly RENDERER_TESTS=software_device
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
# How: Check that at least the listed number of tests passed in each package, by
#   the line that the test runner ends with.
# Parameters:
#   $@ - the packages whose tests ran
# Globals:
#   LOGS (read), where each package has a log of its name
# Returns:
#   0 - enough tests passed; 1 otherwise
# Stdout: none
# Stderr: an error if there were too few, or if no number is listed
#######################################
function check_counts() {
  local package minimum passed
  for package in "$@"; do
    minimum="$(sed --quiet "s/^MINIMUM: ${package}: //p" "${EXPECTED_SKIPS}")"
    passed="$(sed --quiet 's/^test result: ok\. \([0-9]*\) passed;.*/\1/p' "${LOGS}/${package}")"
    if [[ -z "${minimum}" ]] || ((${passed:-0} < minimum)); then
      echo "::error::${passed:-0} device tests of ${package} passed, but ${EXPECTED_SKIPS##*/}" \
        "asks for at least ${minimum:-(no number)}. Find out why the others did not run. Only if they" \
        "were removed on purpose, change the MINIMUM there" >&2
      return 1
    fi
  done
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
# How: Run the ignored tests of one test program of a package, and keep the
#   output for the checks.
# Parameters:
#   $1 - package
#   $2 - the option that names the test program, such as --lib
# Globals:
#   LOGS (read), where the package gets a log of its name
# Returns:
#   0 - all tests passed or skipped themselves; cargo's status otherwise
# Stdout: the test runner's output
# Stderr: the compiler's output and errors
#######################################
function run_device_tests() {
  # The other tests are part of ci.yml
  cargo test -p "$1" "$2" -- --ignored --nocapture | tee "${LOGS}/$1"
  cat "${LOGS}/$1" >> "${LOGS}/tests"
}

#######################################
# How: Run the tests of each package, then check their number and the skips.
# Parameters: none
# Returns:
#   0 - enough tests ran, and all passed or skipped themselves as expected
# Stdout: the test runner's output and the differences in skips
# Stderr: the compiler's output and errors
#######################################
function main() {
  choose_driver
  # Without a device, the tests fail instead of skipping themselves
  export BEVY_VULKAN_DEVICE_TESTS=1
  local packages=("${PACKAGES[@]}")
  local package
  for package in "${PACKAGES[@]}"; do
    run_device_tests "${package}" --lib
  done
  if [[ "${VK_DRIVER_FILES}" == *lvp_icd* ]]; then
    run_device_tests "${RENDERER_PACKAGE}" "--test=${RENDERER_TESTS}"
    packages+=("${RENDERER_PACKAGE}")
  else
    echo "Left out the tests of ${RENDERER_PACKAGE}: they are for Mesa's software driver alone"
  fi
  check_counts "${packages[@]}"
  check_skips "${LOGS}/tests"
}

main "$@"
