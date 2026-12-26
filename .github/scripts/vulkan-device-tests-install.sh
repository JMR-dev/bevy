#!/usr/bin/env bash
# =============================================================================
# Script: vulkan-device-tests-install.sh
# Description: Installs what the job of vulkan-device-tests.yml needs beside
#              Rust: the Vulkan loader of a later Ubuntu, Mesa's software
#              driver, and the validation layer of the Vulkan SDK. The layer
#              goes to $RUNNER_TEMP/vulkan, where the workflow keeps it in a
#              cache. If its two files are there already, the SDK, which is
#              large and often slow to come, isn't downloaded. Every file is
#              checked against its checksum before it is used, the layer's
#              also when they come from the cache.
# Usage: vulkan-device-tests-install.sh
#   Needs sudo for apt-get, and these variables, which the workflow sets:
#   RUNNER_TEMP, VULKAN_VERSION, LOADER_SHA256, SDK_SHA256,
#   LAYER_LIBRARY_SHA256 and LAYER_MANIFEST_SHA256.
# =============================================================================
set -euo pipefail

readonly FOLDER="${RUNNER_TEMP:?}/vulkan"
readonly VERSION="${VULKAN_VERSION:?}"
readonly LOADER_SHA256="${LOADER_SHA256:?}"
readonly SDK_SHA256="${SDK_SHA256:?}"
readonly LAYER_LIBRARY_SHA256="${LAYER_LIBRARY_SHA256:?}"
readonly LAYER_MANIFEST_SHA256="${LAYER_MANIFEST_SHA256:?}"

readonly LOADER_URL="https://launchpad.net/ubuntu/+archive/primary/+files/libvulkan1_${VERSION}-1_amd64.deb"
readonly SDK_URL="https://sdk.lunarg.com/sdk/download/${VERSION}/linux/vulkansdk-linux-x86_64-${VERSION}.tar.xz"
# Where the layer's files are in the SDK, below the folder of the processor
readonly LAYER_LIBRARY="lib/libVkLayer_khronos_validation.so"
readonly LAYER_MANIFEST="share/vulkan/explicit_layer.d/VkLayer_khronos_validation.json"

#######################################
# How: Download a file, and say so first: the time of that line in the job's
#   log shows how long the download took.
# Parameters:
#   $1 - URL
#   $2 - file to write
# Returns:
#   0 - downloaded; curl's status otherwise
# Stdout: the URL
# Stderr: curl's errors
#######################################
function download() {
  echo "Downloading $1"
  curl --fail --silent --show-error --location --retry 3 --output "$2" "$1"
}

#######################################
# How: Compare a file with its SHA-256 checksum.
# Parameters:
#   $1 - checksum
#   $2 - file
# Returns:
#   0 - the file has the checksum; 1 otherwise
# Stdout: the file's name and the verdict
# Stderr: sha256sum's warnings
#######################################
function check() {
  echo "$1  $2" | sha256sum --check --strict
}

#######################################
# How: Download the SDK, check it, and take the layer's two files out of it.
#   Their checksums are printed for the day that the workflow gets a new
#   version: they are of a checked SDK, so they can go into the workflow.
# Parameters: none
# Returns:
#   0 - the files are there; the failing command's status otherwise
# Stdout: what was downloaded and checked, and the files' checksums
# Stderr: errors of curl, sha256sum and tar
#######################################
function fetch_layer() {
  download "${SDK_URL}" sdk.tar.xz
  check "${SDK_SHA256}" sdk.tar.xz
  tar --extract --file sdk.tar.xz --strip-components 2 --wildcards '*/x86_64/*khronos_validation*'
  sha256sum "${LAYER_LIBRARY}" "${LAYER_MANIFEST}"
}

#######################################
# How: Check the layer's two files, wherever they came from, and say what to
#   do if one isn't what the workflow expects.
# Parameters:
#   $1 - where the files came from: cache or SDK
# Returns:
#   0 - both files have their checksums; 1 otherwise
# Stdout: the files' names and the verdicts
# Stderr: an error with what to do
#######################################
function check_layer() {
  local expected
  expected="$(printf '%s  %s\n' \
    "${LAYER_LIBRARY_SHA256}" "${LAYER_LIBRARY}" \
    "${LAYER_MANIFEST_SHA256}" "${LAYER_MANIFEST}")"
  if sha256sum --check --strict <<< "${expected}"; then
    return 0
  fi
  if [[ "$1" == cache ]]; then
    echo "::error::The validation layer from the cache isn't the one of the Vulkan SDK." \
      "Delete the cache of this version, and find out what saved it" >&2
  else
    echo "::error::The validation layer of this SDK has other checksums than the workflow." \
      "If the SDK's version is new, put the two checksums above into the workflow" >&2
  fi
  return 1
}

#######################################
# How: Install the loader that was downloaded, and Mesa's drivers from Ubuntu.
# Parameters: none
# Returns:
#   0 - installed; apt-get's status otherwise
# Stdout: apt-get's output, and the two versions
# Stderr: apt-get's errors
#######################################
function install_packages() {
  sudo apt-get install --yes --no-install-recommends ./libvulkan1.deb mesa-vulkan-drivers
  # The skips to expect depend on these versions
  dpkg-query --show libvulkan1 mesa-vulkan-drivers
}

#######################################
# How: Get the loader, get the layer unless the cache had it, check both, and
#   install.
# Parameters: none
# Returns:
#   0 - everything is installed and has its checksum; 1 or the failing
#   command's status otherwise
# Stdout: what was downloaded, checked and installed
# Stderr: errors
#######################################
function main() {
  mkdir -p "${FOLDER}"
  cd "${FOLDER}"
  download "${LOADER_URL}" libvulkan1.deb
  check "${LOADER_SHA256}" libvulkan1.deb

  local source=cache
  if [[ ! -f "${LAYER_LIBRARY}" || ! -f "${LAYER_MANIFEST}" ]]; then
    source=SDK
    fetch_layer
  fi
  echo "The validation layer is from the ${source}"
  check_layer "${source}"

  install_packages
}

main "$@"
