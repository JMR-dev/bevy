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

## What the tests can't see

- A pixel, and what a driver makes of a shader.
- Shader code that no scene's pipelines switch on.
- The contents of buffers: which material a mesh has, how many lights there are, the transforms, and how much an indirect draw draws.
  On a desktop GPU Bevy draws nearly all meshes indirectly, so the lists of the default device are the same with a mesh more or less.
  Only the device without optional features draws meshes directly, and there a lost mesh shows in the instances.
  Three faults of this kind were planted and passed every test, as they must:
  every mesh read the first material of its bind group, the shaders were told that there is no directional light, and no point or spot light reached the GPU's list.
- Whatever needs a texture format to be usable as a storage texture. The noop adapter names no use for any format.
  So the atmosphere plugin never loads, and none of its passes or shaders are tested.
  Ambient occlusion, mip generation and the texture of motion vectors take the paths of a GPU without such formats.
  Only a stand-in for wgpu's adapter could change that, and the crate has none.
- The passes of meshlets, of Solari and of DLSS. Their plugins aren't added.

## In a merge

- Keep both sides of the list in `observers.rs`, in alphabetical order.
  The test `the_engine_crate_list_is_sorted_and_matches_the_workspace` in `bevy_inspector` finds a missing name.
- Run `cargo test -p bevy_render_noop_tests`. It needs no GPU and takes about two minutes.
- A failure of `renderer` or `faults` is a fault in the merged renderer, or a change to the API that the crate's `src/` uses: `RenderCreation::manual` and `PipelineCache::pipelines`.
- A frame also fails when the asset server announces a load that failed.
  For a built-in file, that usually means that a plugin asks for it and no longer embeds it.
- `renderer` compares the passes of each scene, the number of draws in each, and the instances of its direct draws, with the lists in `tests/renderer/expected.rs`.
  The failing test prints the new list. A pass that is gone, or that draws less, needs a reason before the list is replaced.
  A direct draw without vertices or instances, and a dispatch of no work group, don't count as draws.
  An indirect draw counts as one, whatever it draws: its counts are in a buffer on the GPU.
- The crate reads passes and draws from the lines that wgpu logs when it encodes a command buffer, in `src/frame_log.rs`.
  If a new wgpu words them differently, every scene fails. The failure says so first if no pass was logged, or if passes were logged and no draw in any of them.
  It can't say so if only one kind of draw is worded differently: then the scenes with that kind fail with fewer draws.
- `renderer` also names the plugins that give up on each device, by the warning in which each says "not loaded".
  A plugin that is new in that list no longer has its passes tested. If the atmosphere plugin leaves the list, the limit above is gone: add a scene for it.
- The lists have to be the same on every platform. Bevy binds materials bindlessly if the device allows enough samplers for a slab of them, and a slab is smaller on macOS than elsewhere.
  So the default device allows enough for either size, and `renderer` checks that it binds `StandardMaterial` bindlessly and that the minimal device doesn't.
  A new choice by a constant that differs by platform needs the same care.
- `pass_order` compares the camera schedules with what `tests/pass_order/known.rs` records, and uses `ScheduleBuildPass` for it:
  the order in which the passes on a view target run, and the pairs among them that have no order.
  The failing test prints the order as it is now. Look at each pass that moved before the recorded order is replaced.
  A new pass usually needs an order, not a line in the list of pairs. A listed pair that got an order fails the test too: take its line out.
- `leftover_state` compares what stays in the render world, when a camera loses a feature, with a list in the test.
  A listed leftover that is gone fails the test too.
- `shader_defs` compares the def names of Rust and of the shaders with the list in `tests/shader_defs/known.rs`.
  A listed name that is gone, or that got its other side, fails the test too.

## Goes away when

Upstream tests its renderer without a GPU itself.
