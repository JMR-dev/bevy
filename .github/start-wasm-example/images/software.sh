#!/usr/bin/env bash
# Compares the images with the references for software rendering, in Playwright's container image.
# CI and every computer thus use the same browsers and the same Mesa. Arguments go to Playwright, such
# as `--project 'webgpu-*'` or `--update-snapshots`. `build.sh` has to run before.
set -euo pipefail

# mcr.microsoft.com/playwright:v1.66.1-noble. The version has to be the one in `pnpm-lock.yaml`, and
# the references have to be made again with a new one
image=mcr.microsoft.com/playwright@sha256:6e51ecafc37cbc4a35e851b5610767561f89e7f0de7d2e91032b74a24f854199

cd "$(dirname "$0")/../../.."

# What the container writes has to belong to the caller. Root in Podman's containers is the caller, but
# in Docker's it is root. Another user has no home folder there. `docker` can also be Podman's stand-in
user=()
docker_version="$(docker --version 2> /dev/null || true)"
if [[ "${docker_version}" == Docker* ]]; then
  engine=docker
  uid="$(id -u)"
  gid="$(id -g)"
  user=(--user "${uid}:${gid}" --env HOME=/tmp)
else
  engine=podman
fi

# The browsers only load files from here, so they get no network. They run on four processors, as in
# CI. With `--cpus`, they would start a thread for each processor of the computer, and SwiftShader
# hangs if those have to share the time of four
"${engine}" run --rm --init --ipc=host --network=none --memory=12g --security-opt label=disable \
  "${user[@]}" --env CI --env RENDERER=software \
  --volume "${PWD}:/bevy" --workdir /bevy/.github/start-wasm-example/images \
  "${image}" taskset --cpu-list "${PROCESSORS:-0-3}" \
  xvfb-run ../node_modules/.bin/playwright test "$@"
