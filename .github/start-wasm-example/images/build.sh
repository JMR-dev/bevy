#!/usr/bin/env bash
# Builds what the browsers load, into `target/web-images`: the examples in `examples.json`, and with
# `webgl2` also the shader limits. Takes the APIs to build for as arguments, or builds for all.
set -euo pipefail

cd "$(dirname "$0")/../../.."
images=.github/start-wasm-example/images
out=target/web-images

# Each group of examples has its own config, which is part of the build. They share all else
build_group() {
  local api config
  local -a examples
  api="$(jq --raw-output .api <<< "$1")"
  config="$(jq --raw-output .config <<< "$1")"
  mapfile -t examples < <(jq --raw-output '.examples[]' <<< "$1")
  cargo run --package build-wasm-example -- \
    --api "$api" --ci-testing-config "$images/$config" --out-dir "$out/$api" --folder-per-example \
    --features free_camera,area_light_luts "${examples[@]}"
}

# Their limits depend on whether the build is optimized
build_shader_limits() {
  local profile="$1" folder="$2"
  RUSTFLAGS='--cfg getrandom_backend="wasm_js"' cargo build --profile "$profile" \
    --target wasm32-unknown-unknown --package bevy_shader --example wesl_limits
  wasm-bindgen --out-dir "$out/wesl_limits/$folder" --out-name wasm_example --target web \
    "target/wasm32-unknown-unknown/$folder/examples/wesl_limits.wasm"
}

if (($# == 0)); then
  set -- webgl2 webgpu
fi
for api in "$@"; do
  while read -r group; do
    build_group "$group"
  done < <(jq --compact-output --arg api "$api" '.[] | select(.api == $api)' "$images/examples.json")
  if [[ "$api" == webgl2 ]]; then
    build_shader_limits dev debug
    build_shader_limits release release
  fi
done
