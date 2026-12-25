# Renderer tests without a GPU

**Files:** `crates/bevy_inspector/src/observers.rs`.

New files that belong to this: everything in `crates/bevy_render_noop_tests/`.

## What differs

- The workspace has one more crate, which isn't published. Its `crates/*` pattern picks it up.
- `ENGINE_CRATES` in `observers.rs` names it, as it names every folder of `crates/`.

## Why

Upstream runs its renderer only on a GPU, so no test of the workspace builds a camera's schedule or compiles a built-in shader.
The crate runs the whole renderer on wgpu's noop backend, which draws nothing and still validates every call.
Its tests follow upstream's code closely on purpose: a merge that breaks a shader, a pass order or a cleanup should fail them.

## In a merge

- Keep both sides of the list in `observers.rs`, in alphabetical order.
  The test `the_engine_crate_list_is_sorted_and_matches_the_workspace` in `bevy_inspector` finds a missing name.
- Run `cargo test -p bevy_render_noop_tests`. It needs no GPU and takes about two minutes.
- A failure of `renderer` or `faults` is a fault in the merged renderer, or a change to the API that the crate's `src/` uses: `RenderCreation::manual` and `PipelineCache::pipelines`.
- `renderer` compares the passes of each scene, and the number of draws in each, with the lists in `tests/renderer/expected.rs`.
  The failing test prints the new list. A pass that is gone, or that draws less, needs a reason before the list is replaced.
- The crate reads passes and draws from the lines that wgpu logs when it encodes a command buffer, in `src/frame_log.rs`.
  If a new wgpu words them differently, every scene fails and says that no pass was logged.
- `pass_order` compares the camera schedules with a list of pairs of passes that have no order, and uses `ScheduleBuildPass` for it.
  A new pass usually needs an order, not a line in the list. A listed pair that got an order fails the test too: take its line out.
- `leftover_state` compares what stays in the render world, when a camera loses a feature, with a list in the test.
  A listed leftover that is gone fails the test too.
- `shader_defs` compares the def names of Rust and of the shaders with the list in `tests/shader_defs/known.rs`.
  A listed name that is gone, or that got its other side, fails the test too.

## Goes away when

Upstream tests its renderer without a GPU itself.
