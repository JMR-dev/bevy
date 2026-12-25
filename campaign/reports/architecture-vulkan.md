# Architecture review: vulkan

Area: `crates/bevy_vulkan_rhi` (the RHI), `crates/bevy_vulkan` (the plugin), and how they could one day serve Bevy's own renderer beside wgpu. Reviewed on `main` at `edc0cc33c`. No code was changed. "Checked" below means I opened the file or ran the command myself; what I only infer is marked.

## 1. Summary

- The RHI is well made in the small: tables generated from `vk.xml`, rules as pure functions, 861 tests that pass without a GPU in 0.1 s, `unsafe` allowed file by file. Its problems are of scope and of fit, not of craft.
- The plugin doesn't draw through the RHI. Its frame uses raw `ash` calls, a second pipeline type and a second lifetime rule. Outside tests, nothing constructs the RHI's queue timeline, command pool, allocator or staging ring. Port the triangle onto them first (point 1).
- "Beside wgpu" can only mean working on wgpu's own device, as upstream's DLSS and Solari code do. A second backend under `RenderDevice` is out of reach for a fork that keeps merging. The RHI can't use a device it didn't open (point 2).
- The RHI promises that safe functions refuse invalid calls, and it wraps every command ash binds. That promise has no end: 135 of 570 commit subjects say "refuse", and 91 of 400 fixes touched only modules that a first renderer wouldn't call. Stop growing it and split it into two tiers (point 3).
- Smaller: string lookups and allocations per recorded command (4), the plugin's tests need Wayland libraries because of one example (5), the plugin half-supports several devices (6), two copies of the big-stack compile thread (7).
- Order I'd take: 1, 5, decide 2, then 3, 4, and build 2 last.

## 2. How it is built now

Both crates exist only in this fork and are `publish = false`. Nothing depends on them: `bevy_internal` doesn't include them, and the only other mention is a list of names in `crates/bevy_inspector/src/observers.rs:237-238`. All 570 non-merge commits that touch them are dated 2026-12-20 to 2026-12-24: 400 `fix`, 81 `feat`, 40 `test`, 32 `docs`, 13 `refactor`, 4 others.

### `bevy_vulkan_rhi`

About 57k lines of code in 327 files, 6.5k lines of generated tables, 52k lines of tests. It depends on `ash 0.38`, `ash-window`, `gpu-allocator 0.28`, `blake3`, `raw-window-handle`, `thiserror` and `tracing`, and on no Bevy crate (`crates/bevy_vulkan_rhi/Cargo.toml:12-22`, `src/lib.rs:8-9`).

1. **What a device can do.** `tools/generate_tables.py:1-16` turns a pinned `vk.xml` into tables of extensions, feature structs, formats and commands under `src/capabilities/generated/`. `FeatureSet` holds features as lists of `VkBool32` (`capabilities/feature_set.rs:35-40`). `resolve_extensions` (`capabilities/resolver.rs:63`) and `validate_request` (`device_request.rs:115`) decide, without calling Vulkan, what to enable.
2. **Instance and device.** `InstanceShared::new` (`instance.rs:73`), then `DeviceShared::new` or `new_with` (`device/open.rs:45-95`) lists the physical devices, picks one and opens it. Each queue sits behind its own mutex (`device/queue.rs:18-23`, `:72`).
3. **Objects.** Each is an `Arc` that holds its parent: `MemoryAllocator` (`memory/mod.rs:174`), `Buffer` (`buffer.rs:54`), `Image` (`image/mod.rs:191`), set layouts, descriptor sets (which keep what is written into them, `descriptor/set.rs:24-35`), `Pipeline` (`pipeline/graphics.rs:132`). Dropping the last `Arc` destroys the Vulkan object at once (`buffer.rs:244-251`).
4. **Recording and submitting.** `QueueTimeline::new` claims a queue (`commands/timeline.rs:93-98`). `CommandPool::new(&timeline)` then `begin()` gives a `CommandRecorder` (`commands/pool.rs:57`, `:106`; `commands/recorder.rs:47`), with some 180 public methods (counted roughly) spread over 56 `impl` blocks in 54 files. `finish()` gives a `CommandList`, `timeline.submit(lists, waits, signals)` submits it (`commands/timeline.rs:181-243`), and the lists, with every `Arc` they recorded, are dropped by `maintain()` once the timeline semaphore has passed their value (`commands/timeline.rs:334-361`).
5. **Barriers.** `barrier::memory_masks` and `image_masks` derive stage and access masks and layouts from sets of `Access` (`barrier/mod.rs:71`, `:87`). The caller says what the last access was; the RHI doesn't track image layouts.
6. **Checks.** 61 `*_rules.rs` files (10.7k lines) hold Vulkan's rules as pure functions. Functions that touch the device are tested by 551 `#[ignore]`d tests that open a headless device and fail on any validation-layer error (`test_support.rs:341-357`).
7. **Presenting.** `WindowSurface` (`surface.rs:48`), `Swapchain` with `unsafe` `acquire` and `present` (`swapchain/mod.rs:58`, `swapchain/present.rs:24`, `:68`), and `FrameSync` (`frame.rs:28`).

### `bevy_vulkan`

About 7.4k lines with tests.

1. `VulkanPlugin::build` adds a sub-app through upstream's generic `ExtractPlugin::<VulkanApp>` with its own schedule (`src/lib.rs:103-133`, `:150-200`). `finish` makes the instance (`src/lib.rs:202-227`). The crate says not to add it together with `RenderPlugin` (`src/lib.rs:8-10`).
2. Extraction copies each window's raw handles and size (`src/extract.rs:14-36`) and feeds shader asset changes into `VulkanShaderCache` (`src/extract.rs:39-68`), which wraps upstream's generic `bevy_shader::ShaderCache` (`src/shader.rs:78-96`). Its loader has naga validate and rewrite every shader to SPIR-V on a thread with a large stack (`src/shader_translation.rs:61-171`).
3. Each frame: drop lost surfaces, make window state (the first window opens the device, `src/window.rs:179-191`), build swapchains, build the pipeline, then `render_windows` (`src/lib.rs:183-198`), which acquires, records, submits and presents (`src/render.rs:177-241`).
4. Not on the frame's path: `src/adapter/*` (wgpu-types descriptors to Vulkan descriptions), `PipelineBuilder` (`src/pipeline_builder.rs:79`), `interface_check`, `binding_check`.

No data flows between these crates and the wgpu renderer.

## 3. Points

### 1. The plugin draws beside the RHI, not through it

**Problem.** The frame that runs is still the one from the first spike commit (`dc6b93206`), and each of its parts has a second, better version in the RHI that only tests use.

- Recording: `record_frame` takes an `&ash::Device` and a raw command buffer (`crates/bevy_vulkan/src/commands.rs:24-43`), writes its two barriers by hand (`:87-119`) and draws with raw calls (`:136-168`). The RHI has `CommandRecorder`, `image_barrier` with derived masks (`crates/bevy_vulkan_rhi/src/commands/barrier_commands.rs:104-139`) and `Access::Acquired` and `Access::Present` for exactly this case (`barrier/access.rs:86-91`).
- Submitting: a raw `queue_submit2` (`crates/bevy_vulkan/src/commands.rs:46-83`) instead of `QueueTimeline::submit`.
- Pipeline: `TrianglePipeline` fills `vk::GraphicsPipelineCreateInfo` itself (`crates/bevy_vulkan/src/pipeline.rs:29-53`, `:117-174`). The RHI has `Pipeline::graphics`, and the plugin has `PipelineBuilder::render` on top of it (`src/pipeline_builder.rs:129-213`), which only `src/pipeline_builder_tests.rs:91` constructs. Of the twelve public conversion functions in `src/adapter/`, four are called outside their own tests, all from `PipelineBuilder`.
- Pacing: `FrameSync` has its own timeline semaphore and command pools (`crates/bevy_vulkan_rhi/src/frame.rs:28-37`), which is what `QueueTimeline` and `CommandPool` are. `FrameSync::begin` is `unsafe`, and its contract (`frame.rs:81-90`) is about code in another crate: what `submit_frame` waits on and signals (`crates/bevy_vulkan/src/commands.rs:53-64`) and that `render_window` calls `mark_submitted` right after it (`src/render.rs:222-223`).
- Lifetime: what the frame uses waits for the whole device before it is destroyed. `FrameSync`, `Swapchain` and `TrianglePipeline` call `is_done_with` in `Drop` (`frame.rs:171-177`, `swapchain/mod.rs:228-237`, `crates/bevy_vulkan/src/pipeline.rs:99-106`), which locks every queue and calls `vkDeviceWaitIdle` (`device/maintain.rs:77-79`, `device/mod.rs:258-264`). Objects on the RHI's own path are kept by the submission that uses them instead.
- Outside tests, no code in either crate calls `QueueTimeline::new`, `CommandPool::new`, `MemoryAllocator::new` or `StagingRing::new` (grep over both crates; the one `CommandPool::new` hit is the test-only `commands/gate.rs:44`). Even the RHI's swapchain test records its barriers and clear with raw calls through `recorder.raw()` (`swapchain/device_tests.rs:86-90`, `:112-150`).

**What it costs today.**

- Nothing shows that the recorder, the timeline, retention and the derived barriers fit a frame loop together. Each is tested alone. Mistakes in their shape will show only when a renderer is built on them, when they cost most to change.
- `FrameSync` needed fixes of its own while a second mechanism for the same job sat beside it: `307c0b7d5` (make beginning a frame unsafe), `e50f01e69` (stop callers replacing the frame timeline), `a3ca4562b` (let a frame fail between its acquire and its submission). `frame.rs`, `commands.rs` and `pipeline.rs` took 13 commits between them.
- Every swapchain rebuild waits for the whole device: `prepare_swapchains` drops the old swapchain on each resize step (`crates/bevy_vulkan/src/window.rs:214-231`). With one triangle that is cheap. With transfer or compute queues busy it would stall the window (inferred, not measured).
- A test that can't be written today: one that draws a frame through the plugin and checks that a resource is kept until its submission ends, since the plugin's frame retains nothing.

**What I'd do.**

1. Record today's behavior first: the example's scripted checks (`crates/bevy_vulkan/examples/triangle.rs:7-12`) and the headless tests in `src/render.rs:329-472` must pass unchanged at the end.
2. Give the sub-app one resource per device that holds the `QueueTimeline` for `QueueRole::Graphics`, made where the device is opened (`src/window.rs:184-190`).
3. Replace `FrameSync` in `VulkanWindowState` with a small ring in the plugin: two `CommandPool`s, an image-available semaphore each, and the `Submission` each last made. Pace with `timeline.wait(submission, timeout)` and `pool.reset()`.
4. Rewrite `record_frame` on `CommandRecorder`: `image_barrier` from `Access::Acquired` to `ColorAttachmentWrite`, `begin_rendering`, `bind_pipeline`, `set_viewports`, `set_scissors`, `draw`, `end_rendering`, `image_barrier` to `Access::Present`, `finish`. Submit with `QueueTimeline::submit`.
5. Build the triangle with `Pipeline::graphics` through `PipelineBuilder`, so that path runs every frame. Delete `TrianglePipeline`.
6. Call `device.maintain(budget)` once a frame.
7. Let a retired swapchain wait for the last submission that drew into it and for its present fences, not for the device. Then delete `frame.rs` and `frame_tests.rs`, and port the one swapchain test that uses `FrameSync` (`swapchain/device_tests.rs:491`).

**Size and risk.** My estimate: 600 to 800 changed lines in about 8 files of the two crates, and 470 lines deleted (`frame.rs`, `frame_tests.rs`). Risk is medium-low: the picture stays the same, and steps 3 to 5 need a GPU to verify, which the coordinator has. Public API changes only in these two crates: the module `bevy_vulkan_rhi::frame` goes, and `VulkanWindowState` changes inside. Behavior: a resize no longer waits for the device to go idle.

**Upstream merges.** None of these files exist upstream. The plugin leans on three upstream APIs without editing them: `bevy_extract` (8 upstream commits in 12 months), `bevy_shader/src/shader_cache.rs` (12 upstream of 21 in all) and `bevy_material/src/descriptor.rs` (4).

**Recommendation.** Do it, before anything else is added to the RHI. Sure.

### 2. The RHI can only use a device it opened, so it can't work beside wgpu

**Problem.** There are three things "serve Bevy's renderer beside wgpu" could mean, and the code supports only the weakest.

- (a) A second renderer in its own sub-app and its own window. This is what the plugin is. It can't share a window with `RenderPlugin` (`crates/bevy_vulkan/src/lib.rs:8-10`), and to draw Bevy's scenes it would have to redo `bevy_render`, `bevy_core_pipeline`, `bevy_pbr`, `bevy_sprite_render` and `bevy_ui_render`: 102.6k lines of Rust and 21.3k of shaders, written against wgpu's types.
- (b) A second backend under `RenderDevice`. `RenderDevice` is a struct around `wgpu::Device`, not a trait (`crates/bevy_render/src/renderer/render_device.rs:19-22`). `render_resource` re-exports 111 wgpu items as Bevy's own API, among them `CommandEncoder`, `ComputePass`, `Blas` and `ShaderModule` (`crates/bevy_render/src/render_resource/mod.rs:37-68`). `RenderDevice` is named on 560 lines in 132 files of 11 crates.
- (c) Native Vulkan work on wgpu's own device, inside wgpu's frame. Upstream already does this twice. `RawVulkanInitSettings` lets callbacks add extensions and features when wgpu opens the device (`crates/bevy_render/src/renderer/raw_vulkan_init.rs:36-69`, `:113-138`), which DLSS uses (`crates/bevy_anti_alias/src/dlss/mod.rs:36`). Solari builds its TLAS through `as_hal` (`crates/bevy_solari/src/scene/binder/tlas_build.rs:1-12`).

The RHI can't take part in (c):

- A `DeviceShared` only comes from `new` or `new_with`, which list, choose and open a device (`crates/bevy_vulkan_rhi/src/device/open.rs:45-95`; `open` at `:205` is private), and its `Drop` destroys the device (`device/mod.rs:332-344`). `InstanceShared::new` is the same (`instance.rs:73`).
- `QueueTimeline` takes the queue for itself (`device/queue.rs:49-51`, `commands/timeline.rs:93-98`). On wgpu's device the queue is wgpu's.
- `CommandRecorder` needs a pool of the RHI's own (`commands/recorder.rs:49`, `commands/pool.rs:19-38`), and what it retains is released only by `QueueTimeline::maintain`.

What makes (c) possible on wgpu's side, checked in the docs of wgpu-hal 31.0.1: its Vulkan backend gives out the raw instance, physical device, device, queue and enabled extensions (`InstanceShared::raw_instance`, `Device::raw_device`, `raw_physical_device`, `raw_queue`, `queue_family_index`, `enabled_device_extensions`), the encoder's command buffer (`CommandEncoder::raw_handle`), and takes raw objects back (`texture_from_raw`, `add_raw_buffer`). wgpu-hal 31 depends on `ash ^0.38` and `gpu-allocator ^0.28` (crates.io index), the versions the RHI uses, so the handles are the same Rust types.

**What it costs today.** Nothing yet, since nothing tries. But each feature added to the RHI is one more that only the triangle's sub-app could ever reach. The RHI has things that, as far as I know, wgpu doesn't offer, such as video decode and GPU memory decompression, and no way to bring one into a frame Bevy draws.

**What I'd do.**

1. Decide which of (a) and (c) the fork wants. They don't exclude each other, but only (c) reaches Bevy's scenes without a second renderer. I'd rule out (b).
2. Add `unsafe fn InstanceShared::adopt` and `unsafe fn DeviceShared::adopt`, which take the raw instance, physical device, `ash::Device`, the enabled extensions and features and the queues, with a flag so that `Drop` doesn't destroy what it doesn't own. Query `support` as `evaluate` does (`device/open.rs:110-115`).
3. Let a recorder work on a borrowed command buffer: it needs only the device, the queue family and its flags from `PoolShared`. Its `finish` returns what was retained instead of ending the buffer, and the caller drops that when wgpu reports the submission done.
4. On an adopted device, refuse `QueueTimeline::new` for wgpu's queue and keep `wait_idle` away from it: the RHI's queue mutex doesn't protect a queue that wgpu also uses.
5. Write the glue as a new fork-only crate that depends on `bevy_render` with `raw_vulkan_init` and on `wgpu`. It registers the callbacks, adopts the device from `RenderDevice::wgpu_device().as_hal::<Vulkan>()` and records RHI commands into a `CommandEncoder`.

**Size and risk.** My estimate: 400 to 600 lines in about 6 RHI files plus tests, and a glue crate of 200 to 300 lines. Risk is medium: one `VkDevice` gets two owners, and I didn't read how wgpu-core synchronizes its queue. Public API: additions only. Behavior: none changes until something uses it.

**Upstream merges.** No Bevy file needs to change. The glue leans on `raw_vulkan_init.rs` (3 upstream commits in 12 months) and on wgpu-hal's accessors. Upstream moved wgpu four times in 12 months: 28 in January, 29 in March, 30 in July, 31 in December. With interop the RHI's `ash` must be wgpu-hal's. Today a mismatch would only compile two copies of ash; with interop, a wgpu update that moves ash forces the RHI to follow at once, and its tests pin ash 0.38's counts (`coverage/mod.rs:123`, `capabilities/registry.rs:48`, `:109`) and its generator pins the headers (`tools/generate_tables.py:28-33`). See point 3.

**Recommendation.** Decide now, because the answer says what points 1, 3 and 4 are for. Build steps 2 to 5 later, after point 1. Fairly sure of the direction; less sure of the size.

### 3. The safe API promises more than can be kept, and the coverage rule makes it grow

**Problem.**

- The crate's contract is that a safe function refuses what Vulkan forbids. So it carries Vulkan's valid-usage rules by hand: 61 `*_rules.rs` files, and `CommandError` with 29 variants (`crates/bevy_vulkan_rhi/src/commands/mod.rs:267-378`).
- The crate says itself that the contract isn't met for every input: functions take ash's enums, which can hold undefined values; "Many functions refuse such values, but not all of them do", and the caller must pass only defined values, "even to safe functions" (`src/lib.rs:14-19`). So where the line between safe and `unsafe` runs is a convention, not something a caller can rely on.
- The scope is every command. A test fails when a command that ash binds is neither called nor listed as exempt with a reason (`coverage/mod.rs:1-6`, `:129-146`).
- That scope shapes the core types. The recorder holds state for video coding, transform feedback, conditional rendering, descriptor heaps and shader objects (`commands/recorder.rs:64-87`). `Buffer::create` takes video profiles (`buffer.rs:80-86`). `ImageDesc` has `optical_flow_usage` and `video_profiles` (`image/mod.rs:123-126`). `ExtensionFns` has 58 optional function tables (`device/extension_fns.rs:11`). `VulkanError` has 26 variants, most of them one per module (`error.rs:17-101`).

**What it costs today.**

- Of 570 commits, 400 are fixes and 135 have "refuse" in their subject. They came in at least three review rounds (merge commits named `...-second-review-...` and `...-third-review-...`). Each round found more missing checks. Nothing suggests a fourth would find none (inferred).
- I split the code roughly into what a first renderer needs and the rest: `video`, `accel`, `micromap`, `ray_tracing`, `sparse`, `external`, `display`, `shader_object`, `generated_commands`, `shading_rate`, `optical_flow`, `cuda`, `deferred`, `device_group`, `render_pass`, `cooperative_matrix`, and the files in `commands/` and `pipeline/` that serve them. The rest is 21.3k of 56.5k lines, 207 of about 570 `unsafe` blocks and 286 of about 870 public functions. 91 of the 400 fixes touched only such files. The plugin uses about 45 of the RHI's items.
- Every slice edits the same files: `commands/mod.rs` in 64 commits, `lib.rs` in 44, `device/extension_fns.rs` in 40, `commands/recorder.rs` in 40, `device/mod.rs` in 36, `error.rs` in 23. Work on parallel branches meets there; there are 24 merge commits of such branches. Whether they conflicted I didn't check.
- An update of ash becomes a project: every new command must be wrapped or exempted before the tests pass.

**What I'd do.**

1. State two tiers in `src/lib.rs`. *Checked*: safe functions with rules, for what a renderer needs (device, memory, buffers, images, samplers, descriptors, graphics and compute pipelines, the recorder's core, barriers, swapchain, staging, queries). *Thin*: everything else as `unsafe fn` whose contract is "Vulkan's valid usage", keeping only the checks for device ownership and lifetime. The validation layer is the judge for the thin tier, and the test harness already fails on any validation error (`test_support.rs:341-357`).
2. Put the thin tier behind one cargo feature that is off by default. Start with the modules that only `error.rs` and their own file in `commands/` import: `cuda`, `cooperative_matrix`, `device_group`, `generated_commands`, `shader_object`. Each needs a `cfg` at its module line, its command file, its `VulkanError` variant and its `ExtensionFns` fields. `optical_flow`, `display` and `external` reach one more file each (`image/mod.rs`, `instance.rs`, `image/drm.rs`). `video` is imported by ten files, among them `buffer.rs`, `image/mod.rs` and `commands/recorder.rs`, so it goes last.
3. Make the coverage test run only with that feature, and compare with the generated tables instead of the pinned numbers 148, 370 and 187.
4. Delete nothing.

**Size and risk.** Step 2 is about 40 lines of `cfg` for the first five modules, and my estimate for all of them is 100 to 150 lines in about 25 files, with no change of logic; step 3 is about 30 lines. Risk is low for both. Making the thin tier `unsafe` changes up to 286 signatures and puts `unsafe` blocks in their tests; it is mechanical. Public API of the RHI changes, but its one user calls none of those functions.

**Upstream merges.** None: these files exist only here.

**Recommendation.** Decide step 1 now, since it tells every later review what to audit. Do steps 2 and 3 at the next ash update or review round, whichever comes first. Medium sure: the cost is well supported, and that tiers are the right cure is a judgment.

### 4. Work for each recorded command that could be done once

**Problem.** The recorder checks and retains on every command, always, and some of that work depends only on the device or the pipeline.

- Features are looked up by name. `FeatureSet::is_on(&str)` compares the name with each of the 55 core member names and then with the members of every struct held, after finding each struct's table entry by a linear search (`capabilities/feature_set.rs:121-133`, `:212-215`, `capabilities/registry.rs:30-32`). `registry.rs:3-4` says such lookups happen "while creating an instance or device, not per frame", but every recorded barrier asks for `rayQuery` this way (`commands/barrier_commands.rs:141-148`, `commands/stage_rules.rs:97-100`, `device/mod.rs:170-174`). Outside tests, about 55 call sites in the two crates pass a literal name (49 distinct names), and about 50 more pass names that come from tables. A misspelled name is silently `false`, and no test checks the names against the generated tables.
- `bind_vertex_buffers` allocates two `Vec`s and clones an `Arc` for each buffer (`commands/draw.rs:24-33`). `bind_pipeline` copies the pipeline's dynamic-state list and pushes an `Arc<dyn Any>` (`commands/pipeline_commands.rs:42-46`, `commands/dynamic_tracker.rs:108-113`). `finish` removes duplicate buffers and sets, but not other retained objects (`commands/recorder.rs:206-215`), so a pipeline bound a thousand times is held a thousand times.
- Each draw scans the lists of dynamic state (`commands/draw.rs:184-189`, `commands/dynamic_tracker.rs:165-203`).
- A buffer can't be mapped while a submission uses it, and can't be submitted while mapped (`buffer.rs:171-202`). Mapping the unused parts is private to the crate and used only by the staging ring (`memory/block.rs:20-25`, `staging/mod.rs:157`). So data that changes each frame reaches the GPU through a staging copy. As far as I know that is what wgpu's `write_buffer` does too, so nothing is gained over wgpu there.

**What it costs today.** Nothing measurable, since nothing records more than a triangle. The cost is to the reason for having a native backend: Solari's file says it goes around wgpu-core for "wgpu-core's per-instance cost" (`crates/bevy_solari/src/scene/binder/tlas_build.rs:14-17`). If the RHI does the same bookkeeping for each command, it buys little. That is inferred; I measured nothing.

**What I'd do.**

1. Add a test, like the coverage test, that reads every name passed to `is_on` and `has_enabled` from the source, literal or in a table, and checks it against the generated tables and extension names. About 60 to 100 lines. This can be done at once.
2. After point 1, write a benchmark that records 10,000 draws with a few pipelines and buffers on a device (lavapipe will do), and only then decide the rest.
3. If it shows: resolve the names the crate asks for into a bit set when the device opens (`device/open.rs:205-238`), so `has_enabled` is a bit test; retain each object once per list; let callers that have checked a pass once record its draws unchecked through `unsafe` variants.
4. Offer a typed buffer for per-frame data that is mapped for good and written only where no submission reads.

**Size and risk.** Step 1 is small and safe. Step 3 is perhaps 300 to 500 lines and keeps the public API. Step 4 adds API.

**Upstream merges.** None.

**Recommendation.** Do step 1 now. Do the rest later and only on measurements. Sure about step 1, medium about the rest.

### 5. The plugin's tests can't be built without Wayland libraries

**Problem.** `crates/bevy_vulkan/Cargo.toml:34-40` lists `bevy_winit` with `wayland` and `x11` as a dev-dependency, for `examples/triangle.rs`. Dev-dependencies are shared by the unit tests, so `cargo test -p bevy_vulkan` builds `wayland-sys`, which needs the system's `wayland-client`.

**What it costs today.** I ran `cargo test -p bevy_vulkan --lib` in this session: it fails in the build script of `wayland-sys` (`pkg-config` finds no `wayland-client`). `cargo check -p bevy_vulkan` succeeds. So the 116 tests of the plugin that need no device (shader limits, interface checks, the adapter's conversions) can't run in a container like this one, though none of them opens a window. Bevy's CI installs the library by default (`.github/actions/install-linux-deps/action.yml:28-31`), so it isn't affected.

**What I'd do.** Move the example into a package of its own, for instance `crates/bevy_vulkan_triangle`, which the workspace's `crates/*` pattern picks up without a change to the root `Cargo.toml`. Leave the plugin with no windowing dev-dependency.

**Size and risk.** One new `Cargo.toml`, one moved file, and the plugin's three dev-dependencies removed; its own tests use none of them. No risk to behavior. No public API changes.

**Upstream merges.** None, if the root `Cargo.toml` (206 upstream commits in 12 months) stays untouched as described.

**Recommendation.** Do it. Sure.

### 6. The plugin half-supports several devices

**Problem.** Each window carries its own `device` (`crates/bevy_vulkan/src/window.rs:66`), and device loss is handled per device (`src/device_loss.rs:1-3`, `:22-40`). But there is one `VulkanDevice` resource and one `VulkanShaderCache` resource, and the cache compiles for one device (`src/shader.rs:20-23`, `:78-86`). A second device comes about only when an app removes `VulkanDevice` before a window opens (`src/device_loss.rs:1-3`); opening it replaces the cache (`src/window.rs:184-190`). From then on the first device's windows are refused every new pipeline, by a check that exists for this case (`src/render.rs:140-154`).

**What it costs today.** The types allow a state the code can only refuse at run time, and tests are spent on it (`src/render.rs:266-280`, `:329-370`). Commit `b555d9ccb` ("keep each window's state on one device") was a fix in this corner. Every resource added per device in point 1 would have to choose again.

**What I'd do.** Choose one. I'd take one device per `VulkanApp`: the per-device resource of point 1 owns device, timeline, shader cache and pipeline builder, and windows don't carry a device. If several devices are wanted later, key that one resource by device.

**Size and risk.** Part of point 1; perhaps 100 lines beyond it. The test for "a lost device stops only its own windows" changes or goes. Behavior changes only for apps that remove `VulkanDevice` by hand.

**Upstream merges.** None.

**Recommendation.** Do it with point 1. Fairly sure.

### 7. Two copies of the big-stack compile thread

**Problem.** `crates/bevy_shader/src/wesl_limits.rs:34-66` and `:237-257` define `Stack`, `STACKS` and `on_own_stack`; `crates/bevy_vulkan/src/shader_limits.rs:31-57` and `src/shader_translation.rs:147-171` define them again, with a `usize` divisor instead of `u32` and another way to handle a panic. A shader for the Vulkan backend passes through both threads, one after the other.

**What it costs today.** The same change has to be made twice. Commit `78688c46f` (compile on a smaller stack where the usual one doesn't fit) did so: it changed 124 lines of `wesl_limits.rs` and 180 lines of the plugin's `shader_limits.rs` and `shader_translation.rs`.

**What I'd do.** Export the helper from `bevy_shader`, as `bevy_shader::nesting` already is (`crates/bevy_shader/src/lib.rs:6`), with the panic handling as a parameter, and use it in the plugin.

**Size and risk.** About 60 lines removed, 20 changed. Low risk. It adds a public item to `bevy_shader`.

**Upstream merges.** `wesl_limits.rs` exists only here. `bevy_shader/src/lib.rs` had 2 upstream commits in 12 months; one more `pub` line there is a small, lasting difference.

**Recommendation.** Do it later, when one of the two is next touched. Sure it is a duplicate; whether it is worth a change to `bevy_shader` is the materials area's call.

## 4. Looked at and fine

- **Generated capability tables.** The generator checks the SHA-256 of `vk.xml` and has a `--check` mode (`tools/generate_tables.py:1-16`, `:28-33`). The tables name ash's own constants, so the compiler checks them against the ash in use.
- **Feature structs read as lists.** The `unsafe` in `capabilities/raw_features.rs:44-86` rests on a layout claim that a `const` assertion proves for every struct where the table is built (`capabilities/feature_info.rs:35-55`, `capabilities/generated/mod.rs` for the core struct). The reason is local and enforced.
- **Rules apart from calls.** Decisions are pure functions next to the code that calls Vulkan (`device_selection.rs:46`, `queue_selection.rs:129`, `surface_config.rs:9-68`, `swapchain/rules.rs:104-227`, `memory/placement.rs`). This is why 861 of 1,412 tests need no device. I ran them: `cargo test -p bevy_vulkan_rhi --lib` gives 861 passed, 0 failed, 551 ignored, in 0.10 s.
- **Barrier derivation.** One rule ("a set reads only, or holds one write") and small functions (`barrier/mod.rs:1-6`, `:71-83`). Easy to test and to trust. That the caller supplies the last access is right for an RHI; a tracker belongs a layer above.
- **Where `unsafe` may be.** The workspace denies `unsafe_code` (`Cargo.toml:89`) and each RHI module that needs it is allowed by an `#[expect]` with a reason on its `mod` line (`src/lib.rs:11-13`). There are 1,123 `unsafe` blocks and 1,124 `// SAFETY` comments. The price is that `lib.rs` and `commands/mod.rs` change often; I'd keep it.
- **Device tests.** Each opens a headless device, at most two at a time (`test_support.rs:25-29`), and fails on any validation error. A missing device skips with a `SKIP:` line unless `BEVY_VULKAN_DEVICE_TESTS=1` (`test_support.rs:23`).
- **Build cost of one large crate.** I expected it to be a problem; it isn't. On 4 processors: `cargo check -p bevy_vulkan_rhi` took 17 s from nothing, with dependencies, and 3 s after touching a file; building the tests took 38 s.
- **Queue and device-loss handling.** One mutex per queue, a fixed locking order for `wait_idle`, and every failed call passes through `noted` so that a lost device is seen once (`device/queue.rs:11-16`, `device/mod.rs:107-146`, `:258-264`).
- **The sub-app.** The plugin uses upstream's generic `ExtractPlugin` and `ShaderCache` as they are. Commits scoped `vulkan` or `vulkan-rhi` changed one file outside the two crates, `typos.toml` (`a734bade3`), and `1ee7aa32c` added the two crate names to the inspector's list. That is the cheapest possible position for merges.
- **Memory.** Placement is a pure function, and short-lived allocations get their own allocator so they don't fragment the rest (`memory/mod.rs:68-78`, `:174-183`).
- **Nothing addressed to an agent** turned up in the two crates.

## 5. Not checked

- No test that needs a device was run; this session has the Vulkan loader but no driver, neither a GPU's nor a software one. To run them: `cargo test -p bevy_vulkan_rhi --lib -- --ignored` (551 tests) and `cargo test -p bevy_vulkan --lib -- --ignored` (29 tests).
- The plugin's own tests, for the reason in point 5. Doc tests of both crates.
- Every claim about speed in points 1 and 4. Nothing was measured but build and test times.
- wgpu-hal's API was read in its docs for 31.0.1, not in its source. How wgpu-core locks its queue, and how a caller learns that a submission is done, I didn't read.
- The inside of the modules I called "the rest" in point 3 (video, ray tracing, NVIDIA extensions and so on). I read their module docs and how they attach to the core types, not their rules.
- In the plugin: `present_timing.rs`, `interface_check.rs`, `binding_check.rs`, `constant_values.rs` and `short_numbers.rs` only in passing.
- Windows and macOS, and any driver's behavior.
- Whether the 24 merges of parallel branches had conflicts in the files named in point 3.
- The script that reads the `SKIP:` lines, which `crates/bevy_vulkan/src/open_device.rs:138-141` mentions; it isn't in the repository.
- `bevy_shader`'s WESL files beyond the duplicate in point 7; they belong to the materials area.
