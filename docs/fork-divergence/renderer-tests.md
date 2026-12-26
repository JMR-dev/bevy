# Renderer tests without a GPU

**Files:** `crates/bevy_inspector/src/observers.rs`.

New files that belong to this: everything in `crates/bevy_render_noop_tests/`, and `crates/bevy_render/tests/dirty_specializations.rs`.
`vulkan-device-tests.sh` and `vulkan-device-tests-skips.txt` in `.github/scripts/`, which belong to the [Vulkan backend](vulkan-backend.md), also run and count three of the crate's tests.

## What differs

- The workspace has one more crate, which isn't published. Its `crates/*` pattern picks it up.
- `ENGINE_CRATES` in `observers.rs` names it, as it names every folder of `crates/`.

## Why

Upstream runs its renderer only on a GPU, so no test of the workspace builds a camera's schedule or compiles a built-in shader.
The crate runs the whole renderer on wgpu's noop backend, which draws nothing and still validates every call.
Its tests follow upstream's code closely on purpose: a merge that breaks a shader, a pass order or a cleanup should fail them.

The atmosphere can't load on the noop backend, so three tests run it on a real device that needs no GPU: Mesa's software driver for Vulkan, lavapipe.
There Bevy makes its device as it does for a game, the driver compiles the shaders, and the Vulkan validation layer that the job installs checks the calls.
These tests run only on Linux, in CI's job `vulkan-device-tests`.

## What the tests can't see

- A pixel, and what a driver makes of a shader.
- Shader code that no scene's pipelines switch on.
- The contents of buffers: which material a mesh has, how many lights there are, the transforms, and how much an indirect draw draws.
  On a desktop GPU Bevy draws nearly all meshes indirectly, so the lists of the default device are the same with a mesh more or less.
  Only the device without optional features draws meshes directly, and there a lost mesh shows in the instances.
  Three faults of this kind were planted and passed every test, as they must:
  every mesh read the first material of its bind group, the shaders were told that there is no directional light, and no point or spot light reached the GPU's list.
- On the noop backend, whatever needs a texture format to be usable as a storage texture. The noop adapter names no use for any format.
  So the atmosphere plugin doesn't load there. `tests/software_device.rs` tests it on Mesa's software driver instead:
  one scene with its passes, shaders and environment map, the place of `render_sky` in the pass order, and what its environment map leaves behind.
  Nothing else runs on that driver. Ambient occlusion, mip generation and the texture of motion vectors take the paths of a GPU without such formats in every test.
- The atmosphere on Windows and on macOS, and with Bevy's other choices of paths: the three tests run on one driver, on Linux.
  While `vulkan-device-tests` isn't in the ruleset of the main branch, a pull request can also be merged although they fail: see [GitHub workflows](github-workflows.md).
- The passes of meshlets, of Solari and of DLSS. Their plugins aren't added.

## In a merge

- Keep both sides of the list in `observers.rs`, in alphabetical order.
  The test `the_engine_crate_list_is_sorted_and_matches_the_workspace` in `bevy_inspector` finds a missing name.
- Run `cargo test -p bevy_render_noop_tests`. It needs no GPU and takes about three minutes.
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
  A plugin that is new in that list no longer has its passes tested.
  If the atmosphere plugin leaves the list, it loads on the noop backend: move the tests of `software_device` to the other test programs, where they run on every platform.
- `software_device` needs Mesa's software driver, and its tests are ignored unless they are asked for. CI runs them with `.github/scripts/vulkan-device-tests.sh`.
  To run them alone, let the Vulkan loader see only that driver. Its file is `lvp_icd.json` on Ubuntu, and has the processor in its name on some systems:
  `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test -p bevy_render_noop_tests --test software_device -- --ignored --nocapture`.
  Once built, they take 15 to 30 seconds. They ask wgpu for an adapter that renders on the processor, so they never render on a GPU.
  Without the driver, each prints a line that starts with `SKIP:` and counts as passed.
  With `BEVY_VULKAN_DEVICE_TESTS=1`, as the script sets it, each fails instead, and the script also fails on a skip and if fewer than three tests passed.
- The list of passes in `software_device` is the one of CI's Mesa, 26.2.4. Mesa 26.3.2 gives the same.
  Bevy chooses its paths by the features and limits that a driver offers. A Mesa that offers others gives other passes, and the test fails and prints the new list.
  `runs-on: ubuntu-26.04` in `vulkan-device-tests.yml` keeps Mesa from changing with `ubuntu-latest`, but Ubuntu can update it within a release.
  Then the job fails in a pull request that has nothing to do with it. Look at what changed, as for the other lists, and replace the list in a pull request of its own.
- An error that the Vulkan validation layer reports fails these tests too: wgpu logs it as an error, and a frame fails on any logged error.
  That is by wgpu's code. No planted fault has shown it, since wgpu's own checks stopped each one first.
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
- `specialize_queue` runs one scenario against each of the six pairs of systems that specialize and queue:
  those of the main pass, the prepass, shadows, 2D meshes, and the wireframes of 3D and of 2D meshes.
  After each step, its entity has to be in the bin, or be the sorted item, that an entity gets which is spawned in the same state just now.
  A failure names the pair and the step. Usually a change reached some of the six copies and not all, or forgot one of the ways in which an entity changes.
  - "Frames without a change leave … marked" means that entities or views are specialized again in every frame.
    The numbers are those of `DirtySpecializations` and of `DirtyWireframeSpecializations` after a frame in which nothing changed.
  - "It is drawn, and … entities are still tried again" means that a kind's pending queue, such as `PendingMeshMaterialQueues`, isn't empty though nothing waits for an asset.
    Each kind names its queue in `pending`. The queues are only looked at while the entity is drawn: while it waits for a mesh or a texture, it is in its queue by design.
  - Each kind in `tests/specialize_queue/kinds.rs` lists in `replaced_by` the changes of a camera that its pipelines depend on.
    If upstream makes a pipeline depend on more or on less, the test says so: change the list.
  - The scenario finds an entity in the bins of a phase, which hold the meshes only while Bevy draws directly. So its 3D cameras have `NoIndirectDrawing`.
    With indirect drawing the meshes are in batch sets, whose contents are private to `bevy_render`, and the test stops with "holds meshes for multi-draw".
  - It holds meshes and textures back with `RenderAssetBytesPerFrame`. While that allows no bytes, Bevy sends nothing with a size to the GPU.
    If upstream sends one asset in each frame anyway, the steps about a late mesh find the entity drawn too early.
  - The wireframe kinds put `Mesh3dWireframe` and `Mesh2dWireframe` on the entity themselves, where Bevy makes them from `Wireframe` and its colors.
    If `Wireframe` is removed and inserted in one frame, Bevy's system replaces such a material by the global one, so no step does that.
  - What a pipeline is made of isn't compared, only whether two entities have the same one.
- `crates/bevy_render/tests/dirty_specializations.rs` checks the iterators of `DirtySpecializations`, which hand those systems their entities, on lists that `RenderVisibleEntitiesClass` makes.
  It uses public fields and functions only. If upstream changes them, change the test's helpers. If an iterator yields other entities, look at the six pairs of systems first.

## Goes away when

Upstream tests its renderer without a GPU itself.
