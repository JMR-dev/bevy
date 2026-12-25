#!/usr/bin/env bash
# Prints the files changed since the given commit that can affect what examples render in a browser.
# Those are all files except the ones known to be harmless, since the examples use most crates.
# Used by web-graphics.yml to end early if there are none. Run it from the root of the repository.
set -euo pipefail

everything_but_harmless=(
  .
  # Rust code only includes Markdown as documentation. `*` also matches slashes here
  ':(exclude)*.md'
  ':(exclude).github/workflows'
  ':(exclude)_release-content'
  ':(exclude)benches'
  # Nothing outside these two crates depends on them
  ':(exclude)crates/bevy_vulkan'
  ':(exclude)crates/bevy_vulkan_rhi'
  ':(exclude)docs'
  ':(exclude)docs-rs'
  ':(exclude)docs-template'
  ':(exclude)examples'
)

# What does matter in those folders
exceptions=(
  # Cargo chooses the versions of dependencies for the whole workspace
  '*Cargo.toml'
  .github/workflows/web-graphics.yml
  # The folders of the examples in `.github/start-wasm-example/images/examples.json`
  examples/3d
  examples/gltf
  examples/shader
  examples/testbed
  examples/helpers
)

# With renames, git would only name the new place of a file that moved
{
  git diff --name-only --no-renames "$1" HEAD -- "${everything_but_harmless[@]}"
  git diff --name-only --no-renames "$1" HEAD -- "${exceptions[@]}"
} | sort --unique
