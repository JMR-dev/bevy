#!/usr/bin/env bash
# Prints the files changed since the given commit that can affect how an example renders in a browser.
# Used by web-graphics.yml to end early if there are none. Run it from the root of the repository.
set -euo pipefail

rendering=(
  crates/bevy_anti_alias
  crates/bevy_camera
  crates/bevy_color
  crates/bevy_core_pipeline
  crates/bevy_encase_derive
  crates/bevy_extract
  crates/bevy_gizmos
  crates/bevy_gizmos_render
  crates/bevy_image
  crates/bevy_light
  crates/bevy_material
  crates/bevy_mesh
  crates/bevy_pbr
  crates/bevy_post_process
  crates/bevy_render
  crates/bevy_shader
  crates/bevy_sprite
  crates/bevy_sprite_render
  crates/bevy_text
  crates/bevy_ui
  crates/bevy_ui_render
)

# In a pathspec, `*` also matches slashes
shaders=('*.wgsl' '*.wesl')

assets=(assets crates/bevy_asset)

# The crates that start an app in a browser, draw to its canvas and log to its console
web=(
  crates/bevy_app
  crates/bevy_internal
  crates/bevy_log
  crates/bevy_platform
  crates/bevy_tasks
  crates/bevy_window
  crates/bevy_winit
  examples/wasm
)

# What builds and tests the example, and the example itself
setup=(
  .github/actions/install-playwright
  .github/actions/install-rust
  .github/actions/install-wasm-bindgen
  .github/scripts/web-graphics-changes.sh
  .github/start-wasm-example
  .github/workflows/web-graphics.yml
  Cargo.toml
  crates/bevy_dev_tools
  examples/3d/lighting.rs
  tools/build-wasm-example
)

paths=("${rendering[@]}" "${assets[@]}" "${web[@]}" "${setup[@]}")

# Fail if something here was renamed or removed, instead of no longer noticing its changes
git ls-files --error-unmatch -- "${paths[@]}" > /dev/null

# With renames, git would only name the new place of a file that moved
git diff --name-only --no-renames "$1" HEAD -- "${paths[@]}" "${shaders[@]}"
