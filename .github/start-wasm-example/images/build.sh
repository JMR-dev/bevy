#!/usr/bin/env bash
# Builds what the browsers load, into `target/web-images`: the examples in `examples.json`, and with
# `webgl2` also the shader limits. Takes the APIs to build for as arguments, or builds for all.
# If `EXAMPLES` has names of examples, separated by spaces, it builds only those.
set -euo pipefail

cd "$(dirname "$0")/../../.."
images=.github/start-wasm-example/images
out=target/web-images

# A new version of a dependency can change the images, so these builds don't use the lockfile of the
# workspace, which isn't in git. Cargo changes this one only as far as a manifest needs it
lockfile="${images}/Cargo.lock"
export CARGO_RESOLVER_LOCKFILE_PATH="${PWD}/${lockfile}"

# Each group of examples has its own config, which is part of the build. They share all else
build_group() {
  local api config names
  local -a examples
  api="$(jq --raw-output .api <<< "$1")"
  config="$(jq --raw-output .config <<< "$1")"
  names="$(jq --raw-output '.examples | join(" ")' <<< "$1")"
  read -r -a examples <<< "${names}"
  cargo run --package build-wasm-example -- \
    --api "${api}" --ci-testing-config "${images}/${config}" \
    --out-dir "${out}/${api}" --folder-per-example \
    --features free_camera,area_light_luts "${examples[@]}"
}

# Their limits depend on whether the build is optimized
build_shader_limits() {
  local profile="$1" folder="$2"
  RUSTFLAGS='--cfg getrandom_backend="wasm_js"' cargo build --profile "${profile}" \
    --target wasm32-unknown-unknown --package bevy_shader --example wesl_limits
  wasm-bindgen --out-dir "${out}/wesl_limits/${folder}" --out-name wasm_example --target web \
    "target/wasm32-unknown-unknown/${folder}/examples/wesl_limits.wasm"
}

if (($# == 0)); then
  set -- webgl2 webgpu
fi
for api in "$@"; do
  groups="$(jq --compact-output --arg api "${api}" --arg names "${EXAMPLES:-}" \
    --from-file "${images}/groups.jq" "${images}/examples.json")"
  while read -r group; do
    build_group "${group}"
  done <<< "${groups:?there are no examples for ${api}}"
  if [[ "${api}" == webgl2 && -z "${EXAMPLES:-}" ]]; then
    build_shader_limits dev debug
    build_shader_limits release release
  fi
done

if ! git diff --quiet -- "${lockfile}"; then
  echo "The manifests need other dependencies than ${lockfile} had. Commit its changes, too" >&2
fi
