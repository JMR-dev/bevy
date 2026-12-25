#!/usr/bin/env bash
# Prints the files changed since the given commit that can affect how an example runs in a browser.
# Those are all files except the ones known to be harmless, since the example uses most crates.
# Used by web-graphics.yml to end early if there are none. Run it from the root of the repository.
set -euo pipefail

everything_but_harmless=(
  .
  # Rust code only includes Markdown as documentation. `*` also matches slashes here
  ':(exclude)*.md'
  ':(exclude).github/workflows'
  ':(exclude)_release-content'
  ':(exclude)benches'
  # The example doesn't depend on these two, nor does any other crate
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
  examples/3d/lighting.rs
  examples/helpers
  examples/wasm
)

# With renames, git would only name the new place of a file that moved
{
  git diff --name-only --no-renames "$1" HEAD -- "${everything_but_harmless[@]}"
  git diff --name-only --no-renames "$1" HEAD -- "${exceptions[@]}"
} | sort --unique
