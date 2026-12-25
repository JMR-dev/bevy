#!/usr/bin/env bash
# =============================================================================
# Script: miri-tests.sh
# Description: Runs tests under Miri for ci.yml, which starts it on several
#              runners. Together, these run every test:
#              unit  one part of bevy_ecs's unit tests. Miri interprets a
#                    program on one processor, so this starts one process for
#                    each, and shares the part's tests out among them
#              rest  bevy_ecs's documentation tests, any other tests of it, and
#                    everything of bevy_ptr. Each documentation test is a
#                    program of its own, so cargo already runs several at a time
# Usage: miri-tests.sh unit <part> <parts>
#        miri-tests.sh rest
#   Parts count from 0. Run it from the root of the repository, with a nightly
#   toolchain that has Miri. To run a single test for troubleshooting, use
#     MIRIFLAGS=-Zmiri-disable-isolation cargo miri test -p bevy_ecs --lib -- --exact <name>
# =============================================================================
set -euo pipefail

# -Zrandomize-layout makes sure we dont rely on the layout of anything that might change
export RUSTFLAGS=-Zrandomize-layout
# https://github.com/rust-lang/miri#miri--z-flags-and-environment-variables
# -Zmiri-disable-isolation is needed because our executor uses `fastrand` which accesses system time.
export MIRIFLAGS=-Zmiri-disable-isolation

readonly ECS_TESTS=(cargo miri test -p bevy_ecs --features bevy_utils/debug)

LOGS="$(mktemp --directory)"
readonly LOGS
trap 'rm -rf "${LOGS}"' EXIT

#######################################
# How: Pick every <parts>th name, beginning with the one at <part>. Tests of a
#   module follow each other and take about as long, so this spreads them, and
#   a new test needs no change here.
# Parameters:
#   $1 - part, from 0
#   $2 - number of parts
# Stdin: names, one per line
# Returns: 0
# Stdout: the part's names, one per line
# Stderr: none
#######################################
function every_nth() {
  awk -v part="$1" -v parts="$2" '(NR - 1) % parts == part'
}

#######################################
# How: Run the named unit tests in one Miri process.
# Parameters:
#   $1 - the process's number, which starts each of its lines
#   $2... - names of tests
# Returns:
#   0 - all of them ran and passed
# Stdout: the test runner's output
# Stderr: an error if the process finished another number of tests
#######################################
function run_process() {
  local process="$1"
  shift
  local log="${LOGS}/${process}"
  "${ECS_TESTS[@]}" --lib -- --exact "$@" 2>&1 \
    | sed --unbuffered "s/^/[${process}] /" \
    | tee "${log}"
  # The runner's last line. It says how many it runs before it starts, so that
  # isn't enough: a process can end early without an error
  local result passed ignored
  result="$(sed --quiet 's/.* test result: ok\. \([0-9]*\) passed; 0 failed; \([0-9]*\) ignored;.*/\1 \2/p' "${log}")"
  read -r passed ignored <<< "${result}"
  local finished=$((${passed:-0} + ${ignored:-0}))
  if ((finished != $#)); then
    echo "::error::process ${process} was given $# tests, but finished ${finished}" >&2
    return 1
  fi
}

#######################################
# How: List the unit tests, start a process for each processor, and wait for
#   all of them.
# Parameters:
#   $1 - part, from 0
#   $2 - number of parts
# Returns:
#   0 - every test of the part passed
# Stdout: how many tests there are and are in this part, then the processes'
#   output
# Stderr: errors
#######################################
function run_unit_tests() {
  local part="$1"
  local parts="$2"
  if ! ((part >= 0 && part < parts)); then
    echo "::error::there is no part ${part} of ${parts}" >&2
    return 1
  fi

  # Miri compiles other tests than a normal build, so it has to list them
  "${ECS_TESTS[@]}" --lib -- --list > "${LOGS}/list"
  sed --quiet 's/: test$//p' "${LOGS}/list" > "${LOGS}/all"
  every_nth "${part}" "${parts}" < "${LOGS}/all" > "${LOGS}/part"
  wc --lines "${LOGS}/all" "${LOGS}/part"

  local processes
  processes="$(nproc)"
  local pids=()
  local process names
  for ((process = 0; process < processes; process++)); do
    every_nth "${process}" "${processes}" < "${LOGS}/part" > "${LOGS}/names"
    mapfile -t names < "${LOGS}/names"
    # Without a name, the test runner would run every test
    if ((${#names[@]} > 0)); then
      run_process "${process}" "${names[@]}" &
      pids+=("$!")
    fi
  done

  # Without processes there were no tests, which can only be a mistake
  local failed=$((${#pids[@]} == 0))
  local pid
  for pid in "${pids[@]}"; do
    wait "${pid}" || failed=1
  done
  return "${failed}"
}

#######################################
# How: Run what isn't a unit test of bevy_ecs. Cargo refuses `--test '*'` for a
#   crate without such tests, as bevy_ecs is today, but not for both crates.
# Parameters: none
# Returns:
#   0 - all tests passed
# Stdout: the tests' output
# Stderr: errors
#######################################
function run_other_tests() {
  local both=("${ECS_TESTS[@]}" -p bevy_ptr)
  cargo miri test -p bevy_ptr --lib
  "${both[@]}" --test '*'
  "${both[@]}" --doc
}

#######################################
# How: Run what the first argument names.
# Parameters: the script's arguments
# Returns:
#   0 - the tests passed; 2 - wrong arguments
# Stdout: the tests' output
# Stderr: errors
#######################################
function main() {
  case "${1:-}" in
    unit) run_unit_tests "$2" "$3" ;;
    rest) run_other_tests ;;
    *)
      echo "Usage: ${0##*/} unit <part> <parts> | rest" >&2
      return 2
      ;;
  esac
}

main "$@"
