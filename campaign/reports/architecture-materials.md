# Architecture review: materials

Area: `bevy_pbr`, `bevy_material`, `bevy_mesh`, `bevy_light`, `bevy_sprite_render`, `bevy_solari`, `bevy_shader` and the WESL shaders.
Reviewed on `main` at `edc0cc33c`. The last upstream commit in it is #26793 (2026-12-20). No code was changed.

## 1. Summary

- The area is 78,589 lines of Rust and 19,769 lines of WESL in 118 shader files. The fork has changed only `bevy_shader` here (29 commits, 3,329 added lines, 13 of 17 touched files are new). The other six crates are upstream's, which committed to them 691 times in 12 months when counted for each crate, to `bevy_pbr` alone 351 times.
- The weakest spot is the contract between Rust and the shaders. It is held by 245 shader def names passed as strings and 25 "keep in sync" comments, and it is checked only when a pipeline is first created on a GPU. No test compiles a built-in shader. `bevy_pbr` has 10 unit tests for 41,593 lines.
- I verified a way to check it without a GPU and without touching an upstream file: the whole PBR renderer runs on wgpu's no-op backend (40 frames in 0.6 s, 22 pipelines validated), and it reported a broken shader and a mismatched binding that I planted. This is point 1, and the main recommendation.
- The specialize and queue steps are written six times. 14 commits in 12 months had to change three of the copies together. Upstream is in the middle of unifying them, so the fork should test them, not refactor them (point 4).
- Each shader variant parses its whole import closure again under one lock: 30 to 35 ms for a PBR variant in a release build, 440 ms unoptimized (point 3).
- Recommendation: do points 1 and 2 now (new files only), point 3 after measuring with the harness of point 1, the tests of point 4 with point 1, and leave the code of points 4 to 6 as it is.

## 2. How it is built now

| Crate | Rust lines | WESL lines | Unit tests | Upstream commits, 12 months | What it holds |
| --- | ---: | ---: | ---: | ---: | --- |
| `bevy_mesh` | 11,982 | 0 | 61 | 47 | `Mesh` asset, vertex layouts, primitives |
| `bevy_shader` | 4,448 | 0 | 72 | 24 (and 29 of the fork) | `Shader` asset, `ShaderCache`, the fork's WESL driver and limits |
| `bevy_material` | 1,322 | 0 | 0 | 22 | Type-erased `MaterialProperties`, pipeline descriptors, labels |
| `bevy_light` | 5,751 | 0 | 3 | 68 | Light components, CPU clustering, cascades. No renderer dependency |
| `bevy_pbr` | 41,593 | 15,622 | 10 | 351 | `Material`, `StandardMaterial`, mesh pipeline, prepass, shadows, GPU preprocessing and clustering, effects |
| `bevy_sprite_render` | 7,304 | 960 | 14 | 100 | `Material2d`, 2D mesh pipeline, sprites, tilemaps |
| `bevy_solari` | 6,189 | 3,187 | 12 | 103 | Ray-traced lighting: BLAS, TLAS, scene bindings |

A mesh with a material reaches the screen like this:

1. **Main world.** A `Mesh` asset (`crates/bevy_mesh/src/mesh.rs:230`) has a vertex layout that is interned as `MeshVertexBufferLayoutRef` (`crates/bevy_mesh/src/vertex.rs:1142`). An entity carries `Mesh3d` and `MeshMaterial3d<M>` (`crates/bevy_pbr/src/mesh_material.rs:43`), where `M` implements `Material` (`crates/bevy_pbr/src/material.rs:146`). `MaterialPlugin<M>` (`material.rs:441`) adds the systems for that type.
2. **Extract and prepare.** `extract_mesh_materials` fills `RenderMaterialInstances` (`material.rs:749`). Meshes go to `RenderMeshInstances`, an enum with a CPU and a GPU variant (`crates/bevy_pbr/src/render/mesh.rs:1219`). `prepare_asset` (`material.rs:1638`) turns each material into a `PreparedMaterial` with an `Arc<MaterialProperties>`. `MaterialProperties` (`crates/bevy_material/src/lib.rs:53`) is type-erased: shaders and draw functions by label, the key as `ErasedMaterialKey`, and three function pointers for specialization.
3. **Specialize.** `specialize_material_meshes` (`material.rs:979`), an exclusive system, builds a `MeshPipelineKey` (a `u64` bit field, `render/mesh.rs:3102`) for each visible entity and calls `base_specialize` (`material.rs:1536`). That goes through `SpecializedMeshPipelines::specialize` (`crates/bevy_render/src/render_resource/pipeline_specializer.rs:195`) and `MaterialPipelineSpecializer::specialize` (`material.rs:505`) to `MeshPipeline::specialize` (`render/mesh.rs:3397`, 417 lines), which turns key bits and vertex attributes into a `RenderPipelineDescriptor` and a list of shader def strings. The material's own `specialize` runs last.
4. **Shaders.** The descriptor names a `Handle<Shader>` and the defs. The `PipelineCache` of `bevy_render` asks `ShaderCache::get` (`crates/bevy_shader/src/shader_cache.rs:244`), which compiles WESL to WGSL on a thread of its own (`wesl_limits.rs:237`) with the fork's driver (`wesl_driver.rs:31`). Numbers from Rust reach shaders through a virtual `constants` module (`shader_cache.rs:322-345`). Built-in shaders are embedded text, registered by `load_shader_library!` (`crates/bevy_shader/src/lib.rs:42`).
5. **Queue and draw.** `queue_material_meshes` (`material.rs:1180`) adds entities to the phases of `bevy_core_pipeline`. `DrawMaterial` (`material.rs:587`) binds the view (groups 0 and 1), the mesh (2) and the material (3).
6. **The same pair again.** Specialize and queue also exist for the prepass (`prepass/mod.rs:1015`, `:1317`), shadows (`render/light.rs:2446`, `:2679`), 3D wireframes (`wireframe.rs:1464`, `:1659`), 2D materials (`crates/bevy_sprite_render/src/mesh2d/material.rs:812`, `:988`) and 2D wireframes (`mesh2d/wireframe2d.rs:740`, `:839`). All six follow the protocol of `DirtySpecializations` and `PendingQueues` (`crates/bevy_render/src/camera.rs:963`, `:1277`).
7. **Lights.** `extract_lights` (`render/light.rs:320`) and `prepare_lights` (`render/light.rs:1038`, 1,095 lines) build `GpuLights` and the shadow views. Clustering runs on the CPU in `bevy_light` (`cluster/assign.rs:137`) or on the GPU in `bevy_pbr` (`cluster/gpu.rs:813`).
8. **Solari** keeps a scene of its own: a BLAS for each mesh (`crates/bevy_solari/src/scene/blas.rs:169`) and a TLAS for each frame (`scene/binder/tlas.rs:332`), built through `wgpu-core` or, on Vulkan and DX12, through `wgpu_hal` (`scene/binder/tlas_build.rs`, the only `unsafe` code in the area).

## 3. Points

### Point 1. Pipelines and shaders are checked only on a GPU, though a no-op device can check them

**Problem.**

- No test compiles a built-in shader. The 172 WESL files under `crates/` are embedded text. Whether one compiles for a set of defs is found out when a pipeline that uses it is first created. The only shader sources in tests are short synthetic ones in `bevy_shader`.
- `MeshPipeline::specialize` is a pure function of a key and a layout, but it can't be called in a test: `MeshPipeline` is built from a `RenderDevice` and a `RenderAdapter` (`render/mesh.rs:2801-2806`). The helper that makes a `RenderDevice` on wgpu's no-op backend is private to the tests of `bevy_render` (`crates/bevy_render/src/lib.rs:93-94`, `test_utils.rs:15`), and the renderer's own instance turns that backend off (`crates/bevy_render/src/renderer/mod.rs:242-245`). So no pipeline `specialize` function in the area has a test.
- What does run the renderer is the Example Run workflow, on hosted runners. In the fork, pull requests run the testbeds only in its macOS job, 16 to 18 minutes (run 51711826510). Linux and Windows run after the push to `main` (`.github/workflows/example-run.yml:98`, `:250`). The screenshot comparison is skipped in the fork (run 51707204605), so only a crash or a validation error fails it. Its 3D testbed has 11 scenes (`examples/testbed/3d.rs:77-90`) and none with deferred shading, SSR, SSAO, meshlets, atmosphere, fog volumes, decals, lightmaps, wireframes, OIT or Solari.
- Cloud sessions have no GPU at all.

**What it costs today.** Six fixes in 12 months, each for a shader or def mistake that someone found by running an example:

| Commit | What was wrong |
| --- | --- |
| `4a0feefca` (#25254) | Shader defs of deferred lighting were out of sync with the mesh pipeline |
| `b05994c6a` (#25614) | A missing import made deferred lighting with SSAO fail validation |
| `71f36ec25` (#25439) | Two example shaders stopped compiling when a struct field moved |
| `2442e918a` (#24714) | A missing import of a constant. Its author noted the lack of automated rendering tests |
| `ff252f5bb` (#25744) | `downsample.wesl` was never valid WESL, because text was replaced in it at run time |
| `31236b722` (#26002) | A shader was loaded before the module it imports |

For the fork, every merge brings about one upstream commit a day in `bevy_pbr`, and 125 commits a year touch its shaders. A conflict resolved wrongly in a shader or in a def list shows up in the example run at the earliest.

**What I verified.** Two experiments in a scratch folder, with nothing changed in the repository:

- *Static.* A 100-line program registered all 172 built-in WESL files in a `ShaderCache<String, ()>` under their embedded paths and compiled each with only the 14 `constants::` values set. 161 translated to WGSL, and 155 of those passed naga's validator, in 0.8 s in a release build. The other 17 need the defs that Rust generates for them.
- *Dynamic.* A scratch app created a wgpu device with `Backends::NOOP` and gave it to `RenderPlugin` through `RenderCreation::manual` (`crates/bevy_render/src/settings.rs:253`), with `synchronous_pipeline_compilation`, no window, and a camera that renders to an `Image`. The scene had two PBR meshes (opaque and blended), a custom `Material`, and a point and a directional light with shadows. After 40 frames in 0.6 s there were 22 pipelines, all `CachedPipelineState::Ok`: the PBR main pass, prepass and shadow, tonemapping, and the compute pipelines of GPU preprocessing and GPU clustering.
- Then I planted two faults. A fragment shader that reads a field `VertexOutput` doesn't have left its pipeline in `Err` ("Could not create shader module"). A shader that declares a texture where the Rust `AsBindGroup` has a uniform made `wgpu-core` report "Shader global ResourceBinding { group: 3, binding: 0 } is not available in the pipeline layout" through `bevy_render::error_handler`, while the pipeline cache still said `Ok`. So the validation of shaders, layouts and vertex buffers by `wgpu-core` runs without a GPU, and a test must watch both the cache and the error handler.
- Found on the way: the no-op adapter reports limits of 2^31 - 1, and Bevy then tries to allocate 64 GiB, so the device must be requested with `wgpu::Limits::default()`. `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES` and the experimental features must be left out. With default limits, SSAO, atmosphere and environment map generation switch themselves off, so some scenes need tuned limits. The scratch app took 6 min 47 s to build here.

**What I would do.**

1. Add a crate `tests-integration/render-noop`. That folder is outside the workspace (`Cargo.toml:47-49`), and `tools/ci` already runs `cargo test` for every crate in it (`tools/ci/src/commands/integration_test.rs`). It depends on `bevy` and on `wgpu` 31 with the `noop` feature, and has a helper of about 60 lines that builds the app as in the experiment.
2. First test: the scene above. Assert that every pipeline is `Ok` after a few frames and that the error handler saw nothing.
3. Add one scene for each group of defs: deferred with SSAO and SSR, MSAA off and 4x, each `Tonemapping`, each shadow filter, fog, lightmaps, skinned and morphed meshes, motion vectors, 3D and 2D wireframes, `Mesh2d` with `ColorMaterial`, sprites, volumetric fog, decals, meshlets. For each scene, write the list of pipeline labels with their def sets to a snapshot file, so that an upstream merge shows a reviewable difference.
4. Add the static check for every `.wesl` in `crates/*/src` and `assets/shaders`, with the def sets from the snapshots of step 3 for the files that need them.

**Size and risk.** 600 to 900 new lines in one new crate. No upstream file changes, no public API, no behavior. The risk is in the test only: the `noop` feature is wgpu's, and wgpu was raised four times in 12 months (28, 29, 30, 31).

**Merges.** None to resolve. The harness uses `RenderCreation::manual`, `RenderPlugin` and `PipelineCache::pipelines`, and upstream changed `settings.rs` 12 times and `pipeline_cache.rs` 19 times in 12 months, so expect to adjust the helper now and then.

**Recommendation.** Do it. I am sure: both experiments ran.

### Point 2. Rust and WESL agree by convention only

**Problem.**

- The shaders read 245 different names in `@if` and `@elif`. Rust sets them with `shader_defs.push("NAME".into())`. A name that isn't set is false (`shader_cache.rs:301` uses `wesl::Features::default()`), so a typo on either side gives a different shader, not an error.
- A scan found eight names that Rust sets and no shader in the repository reads: `MESH_PIPELINE` (`render/mesh.rs:3406`), `VIEW_PROJECTION_NONSTANDARD` (`render/mesh.rs:3625`, `prepass/mod.rs:457`), `BLEND_ALPHA` (`prepass/mod.rs:474`), `MOTION_VECTOR_PREPASS_OR_DEFERRED_PREPASS` (`prepass/mod.rs:559`), `MAIN_PHASE` (`render/gpu_preprocess.rs:2037`), `DEFERRED_LIGHTING_PIPELINE` (`deferred/mod.rs:220`), `COUNT_PASS` (`cluster/gpu.rs:591`) and `MESHLET_SECOND_CULLING_PASS` (`meshlet/pipelines.rs:160`). It also found nine that shaders read and no Rust code sets, among them three debug switches in `render/clustered_forward.wesl` and `SRGB_CONVERSION` in `downsample.wesl`. Some are meant for user shaders or for editing by hand, but nothing says which.
- 25 comments say that a Rust item and a WESL item must match, for example `render/mesh.rs:741`, `render/light.rs:134`, `pbr_material.rs:998`, `render/fog.rs:35` and `crates/bevy_solari/src/realtime/prepare.rs:66`. Five of them name a file that no longer exists: `render/clustered_forward.wesl:37` and `:80`, `cluster/mod.rs:41`, `crates/bevy_light/src/cluster/assign.rs:1071` and `crates/bevy_sprite_render/src/sprite_mesh/sprite_mesh_material.rs:53`.
- The mapping from vertex attribute to shader location is written four times with two numberings: in `render/mesh.rs:3419-3474` and `render/forward_io.wesl:3-18` (normal at 1, color at 5), and in `prepass/mod.rs:485-572` and `prepass/io.wesl:5-24` (normal at 3, color at 7).
- `MeshUniform` is filled in Rust for the CPU path (`render/mesh.rs:695-738`) and again in `render/mesh_preprocess.wesl:384-397` for the GPU path. `bevy_pbr` derives `ShaderType` 37 times and `Pod` 22 times, on some structs both, and the WESL structs that this data is read through are written by hand.
- Numbers travel in two ways. 14 go through `constants::`, such as `MAX_DIRECTIONAL_LIGHTS` (`render/mesh.rs:158-164`). The others are literals on both sides, such as `CLUSTER_COUNT_SIZE` (`cluster/mod.rs:43`, `render/clustered_forward.wesl:81`). Upstream wrote in #25744 that it wants to move away from `constants::`, so moving more numbers there would go against it.

**What it costs today.** `4a0feefca` above is this class. A struct or a bit flag that differs between the two sides gives wrong pictures without an error, which the fork's CI can't see since it compares no screenshots. I found no such bug in the last 12 months that I can prove came from this, so the cost is a risk, not a count.

**What I would do.** Change neither shaders nor Rust. Add static tests to the crate of point 1:

1. *Def audit.* Take the names in `@if` and `@elif` from the syntax tree of each WESL file (`bevy_shader` already parses files to find imports, `shader.rs:39`). Take the names on the Rust side by scanning for string literals in capitals. Compare both with a checked-in list of the names that are one-sided on purpose, each with its reason. Fail on a new one. Names built with `format!` need a pattern in that list: FXAA does that (`crates/bevy_anti_alias/src/fxaa/mod.rs:177`), and my scan first took its ten names for unset.
2. *Layout check.* For each public `ShaderType` struct with a WESL twin, compare its size and field offsets with what naga computes for the compiled module of point 1. The table of pairs is written by hand, about 40 rows.
3. *Location check.* Compare the `@location` numbers of `forward_io.wesl` and `prepass/io.wesl` with the descriptors that the scenes of point 1 produce. `wgpu-core` already checks the types, as the second planted fault showed.

**Size and risk.** 300 to 400 new lines, no upstream file. Low risk. No API or behavior change.

**Merges.** None to resolve. The list of step 1 needs a line when upstream adds a one-sided name, and the test says so.

**Recommendation.** Do it, after point 1. I am sure of step 1, since the scan exists as a script, and less sure of step 2, where reading the layout that `encase` computes may be awkward.

### Point 3. Every shader variant parses its whole import closure again, under one lock

**Problem.**

- `ShaderCache` keeps compiled modules by shader and exact def list (`shader_cache.rs:134`, `:240-243`). On a miss, the driver loads every module from source text (`shader_cache.rs:531-558`, `wesl_driver.rs:131-137`), parses it, and runs conditional compilation, name lookup and validation. Nothing parsed is kept for the next variant.
- `pbr.wesl` has 114 lines, but it imports 38 modules with 282 KB and about 7,100 lines (my scan of the imports, a lower bound). A variant of it took 30 to 35 ms in a release build and 440 ms in an unoptimized one on this machine. The workspace sets no `opt-level` for `dev`, so a plain `cargo run --example` is the slow case. Parsing all 172 files once took 74 ms for 1,152 KB, so parsing is about half of a variant. That share is my estimate, not a measurement.
- The compile runs while the pipeline task holds the `Mutex` around the cache (`crates/bevy_render/src/render_resource/pipeline_cache.rs:555-583`). Pipelines are created on the task pool, but their shaders compile one after another. On macOS, on the web and without `multi_threaded`, it blocks the render thread (`pipeline_cache.rs:1083-1092`).
- A def that no module in the closure reads still makes a new variant. `MeshPipeline::specialize` gives both stages one list (`render/mesh.rs:3765-3773`), so defs for skinning, morphing and vertex compression multiply the fragment variants. I did not measure how many variants real scenes make. The scene of point 1 asked for 32 stages, 24 of them different.

**What it costs today.** Stalls when something is first shown. At 0.44 s for a variant, 20 PBR variants are about 9 s of WESL work in a debug build, one after another. That is arithmetic from the measurement, not a measurement of an app.

**What I would do.** All of it in `bevy_shader`, where the fork has already diverged:

1. Measure first. The snapshots of point 1 give the number of variants for each scene. Decide by that.
2. Keep parsed modules. `wesl::pass::load_module` only resolves the source and parses it, so `Driver::load_module` can clone a cached `TranslationUnit` instead. Key the cache by `AssetId<Shader>` and empty it where `ShaderCache::clear` empties the compiled modules. Two things must stay as they are: the limits must still be added up for each compile (`wesl_limits.rs:182-222`), and errors must still show the source.
3. Normalize the key. After parsing, the set of def names that the closure reads is known. Key the compiled module by the defs within that set, sorted.
4. Not now: compiling outside the lock. It changes the signature of `ShaderCache::get`, which is public, and `pipeline_cache.rs`.

**Size and risk.** Step 2 is about 150 lines in the fork's own files and 20 in `shader_cache.rs`. Step 3 is about 80 lines. Medium risk: a stale parsed module after hot reload would be a new kind of bug, so it needs tests like `cyclic_import_invalidation`. No public API changes in steps 2 and 3.

**Merges.** Upstream changed `shader_cache.rs` 12 times and `shader.rs` 7 times in 12 months. The fork already has 215 added and 64 removed lines in the four upstream files of the crate. `wesl_driver.rs` is the fork's.

**Recommendation.** Do it later, and only steps 1 to 3. I am sure of the mechanism, which is measured, and unsure of the gain, which depends on variant counts nobody has measured.

### Point 4. The specialize and queue protocol is written six times

**Problem.**

- Each of the six pairs in section 2 does the same steps: drop cached pipelines by `DirtySpecializations`, go through `iter_to_specialize`, look up three or four render-world tables, put the entity in a pending queue if one is missing, build a key, specialize, and store the result for the view. The queue system then goes through `iter_to_dequeue` and `iter_to_queue` and looks everything up again (`crates/bevy_render/src/camera.rs:985-1161`). Order and pairing are by convention. For example, queuing expects that specializing has created the pending queue (`material.rs:1241-1246`).
- With `2d` and `3d` taken out of the names, 81% of the lines of `wireframe2d.rs` (601 of 735, comments left out) are also in `wireframe.rs`, and 48% of the 2D `material.rs` (526 of 1,089) are in the 3D one.
- In the main pass, `base_specialize` takes the cache out of the world and clones `MeshPipeline` for every entity, also when the pipeline is already cached (`material.rs:1536-1554`). `MeshPipeline` holds eight bind group layout descriptors, each with a `Vec` (`render/mesh_bindings.rs:207-240`). `prepass_specialize` looks in the cache first (`material.rs:1562-1567`). Upstream measured that shortcut for shadows at 60% less mean time (`11905e1eb`, #23807). The 2D `base_specialize` is like the 3D one (`mesh2d/material.rs:1332-1350`).

**What it costs today.**

- `ec535d743` (#25815) added the same four lines to five files. `244e0e6ae` (#24984), a crash from binning an entity twice, touched eight files.
- After the rewrite to change lists (`6e3a94da8`, #22966) came six follow-up fixes: `ea0d43eb6`, `efec14fca`, `a75c56e5d`, `7c82c4c24`, `61c726add` and `bd34fb2e0`.
- In 12 months, 15 of the 18 commits to `wireframe2d.rs` also changed `wireframe.rs`, 19 of the 32 to the 2D `material.rs` also changed the 3D one, and 14 commits changed `material.rs`, `prepass/mod.rs` and `render/light.rs` together.
- `prepass/mod.rs`, `wireframe.rs`, the 2D `material.rs` and `wireframe2d.rs` have no test. The three in `material.rs` and the two in `render/light.rs` cover material instances and shadow views, not specialization or queuing.

**What I would do.** Not refactor. Upstream named "shared 2d and 3d rendering infrastructure deduplication" as the aim of `bevy_material` (`ff376dea7`, #22426). A refactoring of six files that upstream changes 18 to 60 times a year each would conflict all the time and be thrown away when upstream's lands. Do this instead:

1. Behavior tests in the crate of point 1, for 3D, prepass, shadows, 2D and wireframes: an entity is in one bin after it is spawned, it is specialized again when its mesh or material changes, it leaves when it is despawned, it is queued once its asset arrives late, and a changed view drops all of its pipelines. These are the tests that would catch a wrong merge.
2. Unit tests for the iterators of `DirtySpecializations`, which are plain logic. That file belongs to the render area.
3. The shortcut in the two `base_specialize` functions is eight lines each. Add it only if a profile of a large scene shows the function, since upstream will likely add it too.

**Size and risk.** About 400 new lines of tests. Step 3 is 16 lines in two upstream files. Low risk, no API change.

**Merges.** None for the tests. For scale, the 12-month counts are: `material.rs` 52, `render/light.rs` 60, `prepass/mod.rs` 28, `wireframe.rs` 29, the 2D `material.rs` 32, `wireframe2d.rs` 18 and `camera.rs` 33.

**Recommendation.** Leave the code, write the tests with point 1. I am sure.

### Point 5. Two types allow states that the code must never reach

**`MaterialProperties`.**

- Its layout and its function pointers are `Option`s. The layout is unwrapped at `material.rs:539`, `prepass/mod.rs:446-448` and `mesh2d/material.rs:538`. Without `base_specialize`, the entity is skipped without a message (`material.rs:1158-1160`). `#[derive(Default)]` builds such a value (`crates/bevy_material/src/lib.rs:52`).
- The erased keys are checked at run time. `ErasedMeshPipelineKey::downcast` asserts the type (`key.rs:27-34`). `ErasedMaterialKey::to_key` checks it only in debug builds and then unwraps (`key.rs:119-122`). Each clone of an `ErasedMaterialKey` allocates (`key.rs:134-143`), and it is cloned for every entity that is specialized (`material.rs:1155`).
- One struct serves 2D and 3D, so 2D fills six fields that only 3D reads (`mesh2d/material.rs:1306-1315`).
- The crate has no test.

**`Mesh`.**

- "Extracted to the render world" is a state of four fields, each a `MeshExtractableData` with three variants (`crates/bevy_mesh/src/mesh.rs:49-54`, `:238-243`). They must change together (`mesh.rs:2723-2747`), which nothing in the types says.
- The API is doubled for it: 47 `try_` methods, most beside a panicking twin, and 38 places that call `expect(MESH_EXTRACTED_ERROR)`.

**What it costs today.** I found no bug in the history that I can pin on either. Both are traps for new code: a material built by hand as in `examples/shader_advanced/manual_material.rs`, or code that reads a mesh that is only kept for the render world.

**What I would do.** Nothing in these crates. Both are public API. `bevy_material` is 11 months old and upstream is still shaping it (22 commits). `mesh.rs` had 16. For the fork's own code, two rules cost nothing: read meshes only with the `try_` methods, and if the Vulkan renderer comes to read `MaterialProperties`, check it once where it enters, in the fork's crate.

**Recommendation.** Leave it. I am sure.

### Point 6. The reasons for Solari's `unsafe` code are spread over six files

**Problem.**

- `scene/binder/tlas_build.rs` holds all 13 `unsafe` blocks of the area. Its trait `RawTlasBackend` has safe methods, and their comments say what the caller must have done (`tlas_build.rs:66-88`): moved both buffers to the right state in an earlier command buffer of the same submission, passed an encoder without wgpu commands, and kept the BLASes alive.
- Those conditions are met in other places: the state changes in `tlas.rs:410-423`, the separate encoder in `tlas.rs:454-463`, the capacities in `tlas.rs:152-193` and `:262-325`, the BLAS lifetimes by counting builds in `blas.rs:24-27`, `:65-69` and `:309-324`, the refresh of instances in `instances.rs:236-246`, the layout of an instance in `setup_tlas_instances.wesl:5-10` against `tlas_build.rs:42`, and the order of the systems in `scene/mod.rs:94-114`.
- Nothing checks them. The 12 tests of the crate cover light tracking, the slot allocator and how the TLAS capacity grows.

**What it costs today.** Nothing that I found: I followed the sequences I could think of and saw the conditions hold. The cost is in review. A change to one of the six files can be correct on its own and still break a condition that is stated in another. Upstream changed `scene/` 59 times in 12 months.

**What I would do.**

1. Make the three trait methods `unsafe fn` with a `# Safety` section each, so that the callers in `tlas.rs` carry the `// SAFETY:` comments. The trait is private, so no API changes. About 30 lines.
2. Test the counting in `BlasManager` as plain logic, by letting the queue of retired items hold any type. About 80 lines.
3. When an upstream merge touches one of these six files, review all six together.

**Size and risk.** About 110 lines in three upstream files. Low risk, no behavior change.

**Merges.** `tlas_build.rs` changed twice, `tlas.rs` 4 times, `blas.rs` 5 times in 12 months. Step 1 would conflict with each such change.

**Recommendation.** Step 3 now, since it is free. Steps 1 and 2 later, and only if the fork comes to depend on Solari. I am fairly sure.

### Smaller: the fork's driver follows wesl's internals, and wesl is not pinned

`wesl_driver.rs` implements `wesl::pass::CompilerDriver` and calls single passes (`wesl_driver.rs:15`, `:131-153`). The manifest accepts any 0.6 release (`crates/bevy_shader/Cargo.toml:24`), and the repository has no lock file (`.gitignore:17`), so the next clean build uses a new release without anyone seeing it. Upstream raised wesl twice in 12 months (`7789bd9f1`, `2ac89fd39`) and twice more in the month before. I would write `=0.6.0`, there and for `wgsl-types`. Each upstream bump then conflicts in one line, which is a useful reminder to check the driver against the new version. Do it.

## 4. Looked at and fine

- **Pipeline key bits.** Two `const_assert_eq!` check that the bits of `MeshPipelineKey` and `BaseMeshPipelineKey` don't overlap (`render/mesh.rs:3317-3327`), and the shifts are computed from each other (`render/mesh.rs:3192-3219`).
- **Where `bevy_light` ends.** It doesn't depend on `bevy_render`. What it needs to know about the device comes as plain data in `GlobalClusterSettings` (`crates/bevy_light/src/cluster/mod.rs:39-52`), and the cluster math is plain functions (`cluster/assign.rs:823-1160`). It deserves more than three tests, but the boundary is right.
- **glTF does not need the renderer.** `bevy_gltf` depends on `bevy_material`, not on `bevy_pbr`. The conversion is in `crates/bevy_pbr/src/gltf.rs`, behind an optional dependency.
- **`ShaderCache` is generic** over the module and the device (`shader_cache.rs:157`), so its 72 tests and both of my experiments run without a GPU. The fork put its additions into new files as the brief asks.
- **A thread for each compile** looks costly and isn't: starting and joining a thread with a 128 MiB stack took 79 µs here.
- **The def table of `StandardMaterial`** (`pbr_material.rs:1506-1591`) pairs each key flag with its def name in one list. `MeshPipeline::specialize` would be easier to check in that form.
- **`SpecializedMeshPipelines`** compares, in debug builds, the descriptor of a cache hit with the newly made one and reports a key that doesn't determine its pipeline (`pipeline_specializer.rs:254-262`).
- **`unsafe`** is absent from six of the seven crates.
- **Two clustering paths and two preprocessing paths** (CPU and GPU) double a lot of code, but the CPU paths are what WebGL 2 and devices without compute shaders use. I would not merge them.
- **Text that addresses agents:** none found in the area.

## 5. Not checked

- Whether the pictures are right. Nothing here ran on a GPU, and the no-op backend draws nothing and translates no shader to SPIR-V, HLSL or MSL. Two fixes of the last year were for one backend only, going by their titles (`5c485c424` for DX12, `7e987740a` for Metal), and neither experiment would have found them.
- The insides of `render/gpu_preprocess.rs` (3,647 lines), batching and indirect drawing, meshlets, atmosphere, SSR, SSAO, volumetric fog, decals, light probes and lightmaps. I read their outlines and their specialization code only.
- `bevy_mesh` primitives, vertex compression and tangent generation, and `bevy_sprite_render` sprites, tilemaps and 2D text.
- Solari's lighting shaders and its ReSTIR code. I read the scene binder, the BLAS manager and the TLAS code.
- The math in the shaders, WebGL 2 and the web in general, and any speed on a real device. All times in this report are from one 4-core machine without a GPU.
- How many shader variants real scenes make (point 3), and the share of parsing in a compile, which I estimated.
- Whether the fork leaves the screenshot comparison off on purpose.
- `docs/fork-divergence/`, which the brief names, is not on `main`, so I could not check the fork's changes to `bevy_shader` against it.
