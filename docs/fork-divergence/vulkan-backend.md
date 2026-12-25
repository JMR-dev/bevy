# Vulkan backend

**Files:** `crates/bevy_inspector/src/observers.rs`, `typos.toml`.

New files that belong to this: everything in `crates/bevy_vulkan/` and `crates/bevy_vulkan_rhi/`.

## What differs

- The workspace has two more crates. Its `crates/*` pattern picks them up, so the root `Cargo.toml` doesn't name them.
- Lists of all crates name them too. So far that is `ENGINE_CRATES` in `observers.rs`.
- The spelling check allows two terms from Vulkan.

## Why

They render through `ash` instead of wgpu. No other crate depends on them.

## In a merge

- Keep both sides of the lists, in alphabetical order.
  The test `the_engine_crate_list_is_sorted_and_matches_the_workspace` in `bevy_inspector` finds a missing name.
- `bevy_vulkan` uses `bevy_shader`, `bevy_material`, `bevy_mesh`, `bevy_extract` and `bevy_window`, so changes to their public API can break it.
- CI skips the tests that need a Vulkan device. Run them with `cargo test -p bevy_vulkan_rhi -p bevy_vulkan -- --include-ignored`.
