#!/usr/bin/env bash
# Compares the images with the references for software rendering, in Playwright's container image.
# CI and every computer thus use the same browsers and the same Mesa. Arguments go to Playwright, such
# as `--project 'webgpu-*'` or `--update-snapshots`. `build.sh` has to run before.
set -euo pipefail

# mcr.microsoft.com/playwright:v1.66.1-noble. The version has to be the one in `pnpm-lock.yaml`, and
# the references have to be made again with a new one
image=mcr.microsoft.com/playwright@sha256:6e51ecafc37cbc4a35e851b5610767561f89e7f0de7d2e91032b74a24f854199

cd "$(dirname "$0")/../../.."
engine="$(command -v docker || command -v podman)"

# The browsers only load files from here, so they get no network. They run on four processors, as in
# CI. With `--cpus`, they would start a thread for each processor of the computer, and SwiftShader
# hangs if those have to share the time of four
"${engine}" run --rm --init --ipc=host --network=none --memory=12g --security-opt label=disable \
  --env CI --env RENDERER=software \
  --volume "${PWD}:/bevy" --workdir /bevy/.github/start-wasm-example/images \
  "${image}" taskset --cpu-list "${PROCESSORS:-0-3}" \
  xvfb-run ../node_modules/.bin/playwright test "$@"
