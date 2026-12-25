# Architecture review: render

Area: `bevy_render` and how it uses wgpu, `bevy_core_pipeline`, `bevy_post_process`, `bevy_anti_alias`. Reviewed on `main` at `edc0cc33c`. No code was changed.

## 1. Summary

- Almost all of this area is upstream code: the fork changed 3 lines in it, and upstream changed `bevy_render` 263 times in the last 12 months. Structural fixes inside these files cost more in merges than they return, so every "do it" below is additive and lives in fork-only files.
- The whole renderer builds and runs frames without a GPU on wgpu's noop backend, through an API that already exists. Nothing uses this. A fork-only test crate on it is the one change I would start today (point 1).
- Pass order per camera rests on pairwise system constraints plus a shared atomic that the scheduler cannot see. Four pairs of built-in passes that flip the same target have no order today, and the documented way to add an effect adds more (point 2).
- Render-world state derived from a component is cleaned up by hand per feature. Upstream fixed about 25 such leaks in 12 months, and a probe finds 11 leftover components today (point 3).
- wgpu is the renderer's API, not a layer under it. Do not abstract it. The existing seam for another backend is wgpu's `custom` feature plus `RenderCreation::Manual` (point 4).
- The camera schedule runs once per view, including each shadow cube face (point 5). Pipeline ids do not survive device recovery (point 6). Several parts are written twice (point 7).
- Well built: little `unsafe`, deterministic command-buffer order, extraction, the allocators and their tests.

## 2. How it is built now

Sizes in Rust lines: `bevy_render` 39,700 in 75 files, `bevy_core_pipeline` 8,400, `bevy_post_process` 4,500, `bevy_anti_alias` 2,900. `bevy_extract` (2,100, area `app`) creates the render sub-app.

One frame:

1. **Setup.** `RenderPlugin::build` starts device creation and adds the render sub-app only if a wgpu backend exists (`crates/bevy_render/src/lib.rs:396-406`). The device arrives through `FutureRenderResources` and is unpacked in `finish` (`lib.rs:496-510`, `crates/bevy_render/src/settings.rs:206-240`). The sub-app's update schedule is the private `RenderRecovery` (`lib.rs:464-468`).
2. **Extract.** The extract closure runs the device error state machine, syncs entities, then runs `ExtractSchedule` with the main world swapped in as a resource (`crates/bevy_extract/src/extract_plugin.rs:83-94`, `136-147`; `crates/bevy_render/src/error_handler.rs:189-236`). Its commands are applied later, on the render thread (`extract_plugin.rs:113-120`).
3. **Render schedule.** 20 `RenderSystems` sets, chained weakly (`lib.rs:188-241`, `329-374`): prepare assets, create and prepare views, specialize, queue, sort, prepare buffers and bind groups, render, clean up.
4. **Render set.** `PipelineCache::process_pipeline_queue_system`, then `render_system` (`lib.rs:469-477`), which runs the `RenderGraph` schedule (`crates/bevy_render/src/renderer/mod.rs:47-77`, `82-150`). The name is historic: the render graph was replaced by systems in January 2026 (upstream #22144).
5. **Per view.** `camera_driver` runs one schedule per view, `Core3d` or `Core2d`, with the view in the `CurrentView` resource (`crates/bevy_core_pipeline/src/schedule.rs:136-248`). A pass is a plain system with a `ViewQuery` and a `RenderContext` (`crates/bevy_render/src/renderer/render_context.rs:243-300`, `327-407`). Example: `crates/bevy_core_pipeline/src/core_3d/main_opaque_pass_3d_node.rs:21-113`.
6. **Submit.** Each pass system's encoder is a `Deferred` buffer. When the camera schedule ends, the buffers are appended to `PendingCommandBuffers` in system order (`render_context.rs:214-238`). `submit_pending_command_buffers` finishes them in parallel, restores the order and submits (`schedule.rs:270-284`, `render_context.rs:127-158`). `render_system` then copies screenshots and readbacks and presents (`renderer/mod.rs:96-149`).

Data that passes draw from:

- Phases are resources keyed by view: `ViewBinnedRenderPhases<T>` and `ViewSortedRenderPhases<T>` (`crates/bevy_render/src/render_phase/mod.rs:91`, `1678`), filled in the queue sets, batched in `crates/bevy_render/src/batching/`.
- A view's color target is `ViewTarget`: two textures and an atomic index that says which is current (`crates/bevy_render/src/view/mod.rs:808-816`).
- `PipelineCache` turns `bevy_material` descriptors into wgpu pipelines, usually on a task (`crates/bevy_render/src/render_resource/pipeline_cache.rs:219-233`, `536-656`). Shader preprocessing is `bevy_shader::ShaderCache`, generic over module and device type (`pipeline_cache.rs:222`).
- wgpu types reach every crate through 111 re-exports (`crates/bevy_render/src/render_resource/mod.rs:37-68`) and through wrappers that `Deref` to the wgpu object (`render_resource/buffer.rs:46-47`, `render_resource/texture.rs:59-60`).

The fork's only change here: `pipeline_cache.rs:911-915`, which retries a pipeline when the shader compiler is unavailable.

## 3. Points

Several claims below come from a throwaway probe that I built outside the repository and did not commit. It starts Bevy's default plugins on wgpu's noop backend, inspects the camera schedules and runs frames. Its recipe is in point 1. Where a number comes from the probe, the text says so.

### Point 1. The renderer is never run in a test, although it runs without a GPU

**Problem.** The render sub-app exists only when a real adapter was found (`crates/bevy_render/src/lib.rs:396-406`). Automatic creation switches the noop backend off (`crates/bevy_render/src/renderer/mod.rs:242-245`) and panics without an adapter (`renderer/mod.rs:325`). So no test in the workspace builds the `Render` schedule or a camera schedule:

- `bevy_render` has 74 tests. They cover data structures: 24 in `view/composition.rs`, 10 in `mesh/allocator.rs`, 7 in `storage.rs`, 5 each in `slab_allocator.rs` and `gpu_component_array_buffer.rs`.
- `bevy_core_pipeline` has 1 test, `bevy_post_process` 4, `bevy_anti_alias` 0.
- The one check of render schedules, `tests/ecs/ambiguity_detection.rs:1-5`, says of itself that it is "secretly an example" because it needs rendering.
- A noop device helper exists but is private and test-only (`crates/bevy_render/src/test_utils.rs:15-39`, `lib.rs:93-94`). Only allocator and storage tests use it.

**What it costs today.** The upstream fixes cited in points 2 and 3 were found by running examples or apps by hand; their descriptions say so (upstream #25622: "tested as part of a larger app"; #24907: a toggle added to an example). On this campaign's machines, GPU tests are ignored, so a change to render code cannot be checked at all.

**What I verified.** Through `RenderCreation::Manual` (`crates/bevy_render/src/settings.rs:244-272`) a noop device can be handed to `RenderPlugin`. With the default plugins for render, core pipeline, post-processing, anti-aliasing, PBR, sprites, UI and gizmos, no window, pipelined rendering disabled and synchronous pipeline compilation:

- the render sub-app and all its schedules build;
- a 3D camera that targets an image runs 12 frames with a mesh, a light, bloom, depth of field, motion blur, FXAA, SMAA, sharpening and three prepasses;
- 31 pipelines reach `CachedPipelineState::Ok`, so their shaders pass naga;
- there is no wgpu validation error and no panic.

Two traps cost me a run each. The noop adapter's own limits make `encase` panic in `DynamicUniformBuffer` ("Alignment must be at least 32"; the alignment comes from `crates/bevy_render/src/render_resource/uniform_buffer.rs:282`), so request `wgpu::Limits::default()`. Requesting every adapter feature makes Bevy choose paths that the noop adapter then rejects (a storage texture of format `R32Float` for the depth pyramid), so request only what is needed; `RG11B10UFLOAT_RENDERABLE` is enough for bloom. Under these limits the SSAO and atmosphere plugins log that they do not load, so they are not covered.

**What I would do instead.** A fork-only crate, for example `crates/bevy_render_noop_tests`, with no change to Bevy's files:

1. A helper `noop_render_creation()` that builds instance, adapter, device and queue as above and returns `RenderCreation`. It depends on `wgpu` with the `noop` feature, as `bevy_render`'s dev-dependencies already do (`crates/bevy_render/Cargo.toml:127-128`).
2. A helper `headless_app()` that returns an `App` with the default plugins configured as above, and a helper that spawns a camera with an image target.
3. First tests: every schedule of the render sub-app initializes; N frames run with zero wgpu errors; every queued pipeline ends in `Ok`. Read errors through a `RenderErrorHandler` that records them (`crates/bevy_render/src/error_handler.rs:46-49`).
4. Then the two invariant tests of points 2 and 3.

**Size and risk.** About 300 lines in one new crate. The workspace already takes every directory under `crates/` as a member, so no existing file changes. No public API or behavior changes. Risk: the noop backend validates through wgpu-core but draws nothing, so these tests check schedules, lifetimes, resource creation and shader validity, not pixels. A wgpu upgrade may change what the noop adapter reports; the helper is the one place to adjust.

**Effect on merges.** None on Bevy's files. The crate reads public API of `bevy_render` (`lib.rs` changed 43 times in 12 months, `settings.rs` 12), so expect to fix the helper a few times a year. It also turns each upstream merge into something that can be checked on a machine without a GPU.

**Recommendation.** Do it. Sure.

### Point 2. Pass order on a view's target is implied, and the scheduler cannot see it

**Problem.** Three facts combine:

1. `ViewTarget` keeps two main textures and an `Arc<AtomicUsize>` that selects the current one. `post_process_write(&self)` flips it and returns source and destination (`crates/bevy_render/src/view/mod.rs:808-816`, `1058-1077`). Every other accessor reads it (`view/mod.rs:931-992`).
2. The flip happens when a pass system runs on the CPU. The GPU order is the system order in the built schedule, because encoders are appended when the schedule ends (`crates/bevy_render/src/renderer/render_context.rs:214-238`; buffers are applied in index order, `crates/bevy_ecs/src/schedule/executor/multi_threaded.rs:764-787`). The camera schedules keep the default executor, which is the multi-threaded one off wasm (`crates/bevy_core_pipeline/src/schedule.rs:57-73`, `crates/bevy_ecs/src/schedule/executor/mod.rs:48-65`). Two pass systems without an ordering constraint may run in either order or at once, since they only read ECS data. If they run in the opposite order to their position in the schedule, the earlier one on the GPU reads the texture that the other has not written yet.
3. Order is given pair by pair, by naming another crate's function: `fxaa.after(tonemapping)` (`crates/bevy_anti_alias/src/fxaa/mod.rs:103-110`), `cas.after(fxaa).after(smaa)` (`crates/bevy_anti_alias/src/contrast_adaptive_sharpening/mod.rs:134-145`), `depth_of_field.after(bloom).before(tonemapping)` (`crates/bevy_post_process/src/dof/mod.rs:257`). The shared vocabulary is only four sets per schedule (`schedule.rs:49-55`) plus `tonemapping` and `upscaling`. Sibling crates cannot name each other: `bevy_ui_render` does not depend on `bevy_anti_alias`, nor `bevy_anti_alias` on `bevy_post_process`.

Nothing reports a missing pair. The ambiguity check sees no conflict, because these systems hold only shared access. The probe confirms it: the scheduler reports 0 conflicting pairs in `Core3d` and `Core2d`.

**What it costs today.**

- Upstream #24066, "Fix flickering when combining CAS with SMAA": the fix adds `.after(smaa)`.
- Upstream #25622: `copy_deferred_lighting_id` could read an incomplete G-buffer, because another crate's prepass in the same set had no order against it. The fix moves it out of the set (`crates/bevy_core_pipeline/src/core_3d/mod.rs:156-161`).
- Upstream #24225 had to make `fxaa` and `smaa` public so that a third-party pass could be ordered against them.
- Open today, from the probe: in both `Core2d` and `Core3d`, these pairs have no ordering path, and all four systems call `post_process_write`: `fxaa` and `smaa`; `fxaa` and `blur_regions_pass`; `smaa` and `blur_regions_pass`; `cas` and `blur_regions_pass` (`crates/bevy_ui_render/src/blur.rs:232-243`, `827`, `862`). FXAA with SMAA is an unusual pair. Backdrop blur with any anti-aliasing is not.
- Open today, from the probe with `AutoExposurePlugin` and two `FullscreenMaterial` types added: `FullscreenMaterial`, the documented way to add an effect, defaults to "in `PostProcess`, before `tonemapping`" (`crates/bevy_core_pipeline/src/fullscreen_material.rs:93-100`, flip at `310`). The probe finds each one unordered against `bloom`, `motion_blur`, `depth_of_field`, the effect stack and the other material. `auto_exposure` reads the current texture (`crates/bevy_post_process/src/auto_exposure/mod.rs:81-86`, `171`) and is unordered against `motion_blur`, `depth_of_field`, the effect stack and both materials. That is 14 more pairs in which at least one side flips the target.

I did not reproduce a wrong image: the noop backend draws nothing. That an unordered pair of flipping passes can run out of order is inferred from the code above and matches the flicker upstream fixed.

One more dependency on distant code. The four sets are chained weakly (`schedule.rs:69`, `108`). A weak edge is dropped unless the two systems conflict, and a system counts as conflicting when the earlier one has a deferred buffer (`crates/bevy_ecs/src/schedule/schedule.rs:1448-1485`, `1556-1577`). So the set order holds for passes only because `RenderContext` contains a `Deferred`. In the probe all 29 systems that read `ViewTarget` in `Core3d` have one, and no weak edge is dropped. A pass that records through another route in an early set would lose its set order without notice.

**What I would do instead.**

1. With the harness of point 1, add a test: in each camera schedule, every two systems whose access reads `ViewTarget` must have an ordering path. Compute the paths as the scheduler does, from `Schedule::graph()`; the probe does this in about 120 lines. Keep an allow-list for pairs that are harmless, with one line of reason each. In `Core3d` the probe lists 25 unordered pairs: the 4 above, and 21 between prepass systems, shadow passes and `msaa_writeback`. Prepass and shadow systems count as readers only because they take `&World`; they do not use the color target, so these 21 go on the list.
2. Rule for fork code: a pass that touches the view target states a strict order against both neighbors, and its registration sits next to the allow-list.
3. Fix the open pairs only when the fork ships the combination. For backdrop blur the smallest change is in `crates/bevy_ui_render/src/blur.rs:232-243`: run the pass after the `PostProcess` set and before `ui_pass`, which is in the same crate. It leaves the pair with `render_debug_overlay` open, since `blur_regions_pass` is private.

A real cure would give `bevy_core_pipeline` finer sets (before tonemapping, anti-aliasing, sharpening, overlays) and make every pass join one. That is a change to every effect crate and belongs upstream.

**Size and risk.** Step 1: about 150 lines of test, no risk, no API change. Step 3: 4 lines in one upstream file plus a divergence entry; behavior changes only for cameras that use blur regions.

**Effect on merges.** Steps 1 and 2: none; the test will flag pairs that upstream adds, which is the intent. Step 3 touches `blur.rs`, changed twice in 12 months. The files that define order change often: `schedule.rs` 12 times, `view/mod.rs` 36, `render_context.rs` 15, `smaa/mod.rs` 13.

**Recommendation.** Do steps 1 and 2. Do step 3 later, when needed. Sure about the diagnosis; fairly sure the allow-list will need a few more entries once more plugins are in the test.

### Point 3. The lifetime of derived render-world state is kept by hand

**Problem.** The render world keeps entities and their components between frames. When a main-world component is removed, exactly the components listed in `SyncComponent::Target` are removed from the render entity (`crates/bevy_extract/src/sync_component.rs:48-54`, `63-79`). Everything that later systems derive is not in that list unless someone adds it: pipeline ids, bind groups, textures, uniform indices. Examples:

- `Bloom` lists `(Self, BloomUniforms)` (`crates/bevy_post_process/src/bloom/settings.rs:223-224`); its prepare systems add five more components.
- `Skybox` lists four by hand (`crates/bevy_core_pipeline/src/skybox/mod.rs:62-64`).
- Other code sweeps by query (`crates/bevy_core_pipeline/src/core_3d/mod.rs:678-682`, `797-801`), or keys a resource by entity and must retain it against a live query.

Two id spaces share the type `Entity`: main-world and render-world. `MainEntity` exists as a newtype, but removal events arrive as plain `Entity`.

**What it costs today.** In 12 months upstream merged about 25 fixes whose subject is render-world state that was stale, leaked or never cleaned up, counting `bevy_pbr`, `bevy_sprite_render` and `bevy_ui_render`. A sample:

- Upstream #24389: the skybox stayed after `Skybox` was removed, because the sync plugin was lost in a refactoring.
- Upstream #26400: auto exposure stayed applied after removal; main-world ids were looked up in a table keyed by render-world ids.
- Upstream #24907: stale components after removing a `FullscreenMaterial`.
- Upstream #24606, #24884, #23555, #25867: the same for background motion vectors, atmosphere, occlusion culling, transmission.
- Upstream #26569, #25727: render targets and shadow views that leaked.

The probe shows it is not finished. It adds FXAA, SMAA, sharpening, bloom, depth of field, motion blur and three prepasses to a camera, runs 4 frames, removes them, runs 4 more, and compares the render entity's components with the state before. 11 components remain that were not there before: `BloomTexture`, `BloomBindGroups`, `BloomDownsamplingPipelineIds`, `UpsamplingPipelineIds`, `DynamicUniformIndex<BloomUniforms>`, `CameraFxaaPipeline`, `MotionBlurPipelineId`, `SmaaInfoUniformOffset` and the `DynamicUniformIndex` of the sharpening, depth-of-field and motion-blur uniforms. Two more, `Hdr` and `TonemappingPass`, remain correctly: they are required components and stay in the main world.

Today these 11 are inert, because each pass also queries its source component (for bloom, `crates/bevy_post_process/src/bloom/mod.rs:88-98`). They keep a texture and bind groups alive until the camera is despawned. A pass that runs on what was left behind keeps drawing the effect; that happened in upstream #24389 and #26400.

**What I would do instead.**

1. With the harness of point 1, a generic test: for each feature component on a camera, add it, run frames, remove it, run frames, and require that the render entity's component set equals the baseline. Keep an allow-list for what is intended (`Hdr`, `TonemappingPass`) and for known upstream leftovers (the 11 above), so that new ones fail. The probe does this in about 60 lines with `World::inspect_entity`.
2. Extend the same test to mesh entities and lights when the fork touches them.
3. Rule for fork code: one extracted component per feature; every component derived from it is in `Target`; a resource keyed by entity is keyed by `MainEntity` and retained against a query each frame.

Fixing the 11 means adding them to five `Target` lists in upstream files. The gain is a texture's worth of memory per camera after an effect is switched off.

**Size and risk.** Test: about 150 lines, no risk, no API change. Fixing upstream lists: about 10 lines in 5 files, low risk.

**Effect on merges.** The test: none. The fixes touch files changed 7 to 13 times in 12 months each, for small gain.

**Recommendation.** Do the test and the rule. Leave the upstream lists. Sure.

### Point 4. wgpu is the renderer's API, not a backend under it

**Problem.** There is no boundary between Bevy's renderer and wgpu:

- `bevy_render::render_resource` re-exports 111 wgpu items under its own path (`crates/bevy_render/src/render_resource/mod.rs:37-68`).
- The wrappers `Buffer`, `Texture`, `TextureView`, `Sampler` and `BindGroup` `Deref` to the wgpu type (`render_resource/buffer.rs:46-47`, `render_resource/texture.rs:59-60`, `119-120`, `172-173`, `render_resource/bind_group.rs:91`). `RenderDevice::wgpu_device()` is public (`crates/bevy_render/src/renderer/render_device.rs:273`).
- `RenderContext::command_encoder()` returns wgpu's encoder (`crates/bevy_render/src/renderer/render_context.rs:269-272`). It is called 119 times in 7 crates; the tracked wrapper `begin_tracked_render_pass` 27 times. There are 47 `RenderPassDescriptor` literals in 9 crates.
- By a rough text count, 11 of 72 files in `bevy_render/src` (about 2,000 of 37,400 lines) mention no GPU type. Phases, batching, view and camera extraction and the asset plumbing are all written against wgpu types.

**What it costs today.** Upstream upgraded wgpu four times in 12 months, and each upgrade edits many crates: 28 (92 files in 20 crates, #22265), 29 (48 files in 19 crates, #23277), 30 (38 files in 18 crates, #24841), 31 (71 files in 23 crates, #26734). For the fork this is merge volume wherever fork code names wgpu types. It also means that a second backend cannot be put under `bevy_render` by implementing a trait of Bevy's: there is none. `bevy_vulkan` today draws beside `bevy_render` and depends only on the neutral crates (`crates/bevy_vulkan/src/lib.rs:6-9`).

**What I would do instead.** Not an abstraction layer inside `bevy_render`: it would touch nearly every file of the four crates and of `bevy_pbr`, and conflict with every upstream merge from then on.

Two seams already exist and need no change to Bevy's files:

1. *Below wgpu's API.* wgpu 31 has a `custom` feature: `Instance::from_custom`, `Adapter::from_custom`, `Device::from_custom` and `Queue::from_custom` wrap any implementation of its dispatch traits (wgpu 31.0.1, `src/dispatch.rs`: 31 traits with 183 methods; `DeviceInterface` has 34, `RenderPassInterface` 30). `RenderCreation::Manual` accepts such objects (`crates/bevy_render/src/settings.rs:244-272`); the probe used the same entry for the noop device. The default path uses only wgpu's public API: `as_hal` appears only in `bevy_solari`, and `wgpu::hal` only behind the `raw_vulkan_init` feature. So `bevy_vulkan_rhi` could serve the unchanged renderer by implementing those traits. Inferred, not tried: a custom backend bypasses wgpu-core, so it must do its own validation, resource state tracking and WGSL translation.
2. *Beside `bevy_render`.* What `bevy_vulkan` does now: its own renderer on `bevy_extract`, `bevy_material`, `bevy_mesh`, `bevy_shader`, `bevy_camera`. It shares no phases, batching or passes with `bevy_render`.

Steps for seam 1, when the fork wants Bevy's renderer on its own backend: (a) enable `wgpu/custom` in a fork-only crate; (b) implement instance, adapter, device, queue, buffer and texture until the probe's "schedules build" test passes on it; (c) add command encoder and render pass until one camera renders; (d) compare images with the wgpu Vulkan backend.

**Size and risk.** Seam 1 is large: several thousand lines in a fork-only crate. The risk is in matching wgpu's semantics, not in merges. No public API of Bevy changes.

**Effect on merges.** None on Bevy's files for either seam. Seam 1 follows wgpu's dispatch traits, which may change with each major wgpu version; upstream took four in 12 months.

**Recommendation.** Leave `bevy_render`'s use of wgpu as it is. Do seam 1 later, starting with steps (a) and (b) as a spike. Sure about not abstracting; moderately sure that seam 1 is the cheaper way to reuse the renderer.

### Point 5. The camera schedule runs once per view, including every shadow cube face

**Problem.** `camera_driver` runs a whole schedule for each root view, one after another (`crates/bevy_core_pipeline/src/schedule.rs:141-152`, `183-240`). Each face of a point light's shadow cube and each spot light is such a view and names `Core3d` as its schedule (`crates/bevy_pbr/src/render/light.rs:2243`, `2337`). In that run nearly every system finds that its `ViewQuery` does not match and is skipped (`crates/bevy_render/src/renderer/render_context.rs:397-399`), but the executor still visits all of them.

**What it costs today.** Measured with the probe: optimized build, 4 cores, noop backend, 40 systems in `Core3d`.

| Scene | `Core3d` runs per frame | Time per frame |
| --- | --- | --- |
| 1 camera | 1 | 3.1 ms |
| 1 camera and 100 views that no pass applies to | 101 | 16.4 ms |
| 1 camera and 400 such views | 401 | 52.5 ms |
| 1 camera and 16 shadowed point lights | 97 | 19.2 ms |
| 1 camera and 32 shadowed point lights | 193 | 35.2 ms |

A run in which every pass is skipped costs 0.12 to 0.13 ms here. A shadow cube face costs about 0.17 ms, so about three quarters of it is the schedule run and not the shadow pass. One shadowed point light costs about 1 ms of CPU per frame on this machine. Absolute numbers will be lower on a desktop; the proportion is the point. The cost grows with every system that any crate adds to `Core3d`.

Upstream knows the area: #23713 made point and spot shadow maps render once and not once per camera, and the description of #24957 says encoding is still parallel only for systems that can run in parallel, "a bit worse than what we used to have".

**What I would do instead.** Give views that are not cameras their own small schedule: a `ShadowView` schedule that holds only the shadow passes and the preprocessing they need, named in `RootNonCameraView` where `Core3d` is named now. Steps: (1) with the harness, record which systems of `Core3d` actually run for a shadow view; (2) register those in the new schedule with the same relative order; (3) switch the two lines in `light.rs`; (4) compare the encoder count and order per frame before and after.

**Size and risk.** About 60 lines in `bevy_pbr` (area `materials`) and 2 in `light.rs`. Medium risk: the indirect-parameter and preprocessing systems are ordered against prepass systems by name (`crates/bevy_pbr/src/render/gpu_preprocess.rs:541-578`). Behavior should not change; the label that `RootNonCameraView` carries is public.

**Effect on merges.** `light.rs` changed 60 times in 12 months and `crates/bevy_pbr/src/lib.rs` is busy as well. This would conflict regularly.

**Recommendation.** Leave it, and measure first in a scene the fork cares about. For fork code: do not add systems to `Core3d` that only some views need without knowing this cost. Sure about the measurement; whether it matters depends on light counts.

### Point 6. Pipeline ids and other GPU-derived state do not survive device recovery

**Problem.** After a device error the handler may ask for recovery. Then a new `PipelineCache` replaces the old one (`crates/bevy_render/src/settings.rs:231-234`) and `RenderStartup` runs again (`crates/bevy_render/src/error_handler.rs:198-201`). A `CachedRenderPipelineId` is a bare index into the cache's vector (`crates/bevy_material/src/descriptor.rs:192`; `crates/bevy_render/src/render_resource/pipeline_cache.rs:440`). An id from before recovery either reads as "queued" forever or names whatever pipeline has that index in the new cache (`pipeline_cache.rs:294-299`, `374-383`). The second case is inferred from the code; I did not run a recovery.

So every place that keeps an id across frames needs its own reset, and there are two ways to create a GPU resource with nothing to tell them apart: `init_resource`, which is not redone, and `init_gpu_resource`, which is (`crates/bevy_render/src/lib.rs:250-273`).

**What it costs today.** Upstream is migrating piece by piece: `init_gpu_resource` appears about 140 times across 10 crates, and single fixes keep coming, for example #23458, which clears one component on recovery (`crates/bevy_core_pipeline/src/upscaling/mod.rs:36`, `45`). Two caches of specialized pipelines still use plain `init_resource` (`crates/bevy_ui_render/src/blur.rs:226`, `crates/bevy_dev_tools/src/infinite_grid.rs:69`). The commit that introduced recovery says it "does not exactly work well" yet (#22761). The default policy is to quit on any error (`error_handler.rs:69-84`), so nothing is lost unless an app opts in.

**What I would do instead.** Upstream's cure would be a generation in the id, checked on lookup. For the fork: (1) keep the default policy and do not offer `Recover` to users yet; (2) in fork code create GPU resources only with `init_gpu_resource` or in `RenderStartup`, and derive pipeline ids each frame or clear them in `RenderStartup`; (3) later, a harness test that swaps in a second noop device and requires that no id from before resolves to a pipeline.

**Size and risk.** Rules only. The test is about 100 lines once the harness exists, and needs a way to trigger recovery from a test, which I did not check.

**Effect on merges.** None. Upstream changes these files often (`pipeline_cache.rs` 18 times, `settings.rs` 12 in 12 months) and is likely to change this design.

**Recommendation.** Leave it to upstream and follow the rules. Fairly sure.

### Point 7. Several parts are written twice

**Problem and cost.**

- `render_asset.rs` (590 lines) and `erased_render_asset.rs` (476 lines) are two copies of one mechanism. After renaming, 220 lines differ. Of the 7 upstream commits to the first in 12 months, 6 also changed the second.
- `PipelineCache` has three functions of 60 to 140 lines for render, compute and mesh pipelines. They repeat the layout lookup, the shader lookup and the task wrapper (`crates/bevy_render/src/render_resource/pipeline_cache.rs:536`, `658`, `720`).
- Every phase item type repeats about 35 lines of `PhaseItem` accessors (`crates/bevy_core_pipeline/src/core_3d/mod.rs:240-273`, `317-351`, `395-429`).
- There are 13 kinds of CPU-to-GPU buffer, most of them in wide use: `RawBufferVec` 69 uses outside its module, `DynamicUniformBuffer` 38, `StorageBuffer` 34, `UninitBufferVec` 32, `AtomicSparseBufferVec` 29, `UniformBuffer` 29, and more (`crates/bevy_render/src/render_resource/buffer_vec.rs:40`, `270`, `491`, `689`, `823`).
- The frame driver is split between two crates. `bevy_render` owns `PendingCommandBuffers` and the `Submit` set, but the only system that drains the queue each frame is in `bevy_core_pipeline` (`crates/bevy_core_pipeline/src/schedule.rs:270-284`, registered at `crates/bevy_core_pipeline/src/lib.rs:64-72`). With `bevy_render` alone, nothing submits the encoders recorded through `RenderContext` unless the app adds a system that does. That follows from the code; I did not run it.

**What I would do instead.** Nothing in these files. A macro for the phase items or one generic pipeline-creation function would each save about 200 lines and conflict with upstream for as long as the fork lives.

For fork code: (1) a change to one of the two render-asset files goes into both; (2) a fork renderer that uses `bevy_render` without `bevy_core_pipeline` adds its own submit system in `RenderGraphSystems::Submit`; (3) choose a buffer type by what the neighboring code uses.

**Size, risk, merges.** Not applicable. These files change upstream 6 to 20 times a year each.

**Recommendation.** Leave it. Sure.

## 4. Looked at and fine

- **`unsafe`.** 25 uses in 11 files of the area; `bevy_core_pipeline` and `bevy_post_process` forbid it (`crates/bevy_core_pipeline/src/lib.rs:2`). The `Send`/`Sync` wrapper asserts at compile time that the wrapped type already is both (`crates/bevy_render/src/renderer/wgpu_wrapper.rs:44-53`). `ViewQuery` registers the same access it uses (`crates/bevy_render/src/renderer/render_context.rs:350-407`). One reason does depend on distant code: creating the surface from the raw window handle assumes the main thread (`crates/bevy_render/src/renderer/mod.rs:266-267`), which holds because plugin `build` runs there.
- **Command-buffer order.** Encoders finish in parallel and are sorted back by index (`render_context.rs:127-158`). Given the system order, the GPU order is deterministic.
- **Extraction.** The world swap and deferred command application are small and tested (`crates/bevy_extract/src/extract_plugin.rs:136-147`, tests from line 149). Being generic over the sub-app label is what lets `bevy_vulkan` reuse it.
- **Error state machine.** Four states and one function (`crates/bevy_render/src/error_handler.rs:100-111`, `189-236`). The render schedules run only in the `Ready` state (`crates/bevy_render/src/lib.rs:467`, `513-515`).
- **Allocators.** `slab_allocator.rs` and `mesh/allocator.rs` have unit tests on the noop device, and the multidraw batch set has a randomized test against a simple model (`crates/bevy_render/src/render_phase/mod.rs:2369`).
- **Schedules in place of the render graph.** Ordering, run conditions and tracing come from the ECS, and a pass is 60 to 110 lines. The weakness is point 2, not the idea.
- **Pipelined rendering.** The sub-app moves through a channel, and shutdown pumps the main-thread executor so that it cannot deadlock (`crates/bevy_render/src/pipelined_rendering.rs:67-98`).
- **Weak set order in `Render`.** By my model of the scheduler, which ignores run conditions, about 3,500 of 4,800 system pairs that the `RenderSystems` chain would order are left free to run in parallel. That is intended (upstream #25128). It does mean that for fork systems, set membership orders them only against systems they conflict with.

## 5. Not checked

- The insides of `batching/gpu_preprocessing.rs` (3,196 lines), `material_bind_groups.rs` (2,968 lines) and the `AsBindGroup` derive (1,858 lines). I read their structure only.
- Surface and color-space negotiation in `view/window/mod.rs`, screenshots, GPU readback, diagnostics, frame pacing.
- DLSS and `raw_vulkan_init` (features off), wasm and WebGL paths, the content of the shaders.
- Anything that needs pixels. All experiments ran on the noop backend, so no image was compared, and the flicker of point 2 was not reproduced.
- Plugins outside the probe's set: Solari, meshlets, dev tools. SSAO and atmosphere did not load on the noop device. I did not check their pass ordering.
- The timing in point 5 comes from one machine with 4 cores and a trivial scene.
- The examples that serve as GPU tests (`tests/ecs/ambiguity_detection.rs`, `tests/3d/`, `tests/window/`) were not run; they need a GPU or a window.
- Render recovery was not triggered; point 6 is from reading.
