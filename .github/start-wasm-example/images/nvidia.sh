#!/usr/bin/env bash
# Compares the images with the references for an NVIDIA GPU, in the browsers that
# `pnpm exec playwright install chromium firefox` puts on this computer. CI has no GPU, so only this
# finds changes there. Arguments go to Playwright, as in `software.sh`. `build.sh` has to run before.
set -euo pipefail

cd "$(dirname "$0")"
RENDERER=nvidia ../node_modules/.bin/playwright test "$@"
