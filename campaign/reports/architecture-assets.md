# Architecture review: assets

Area: `bevy_asset`, `bevy_scene`, `bevy_bsn`, `bevy_world_serialization`,
`bevy_gltf`, `bevy_image`. Read on `main` at `edc0cc33c` (newest upstream
commit in it: 2026-12-20). No code was changed. Counts of upstream changes
are `git log --since=2025-12-25 --no-merges` on `main`; every commit that
touches this area in that time is an upstream commit, none is from the fork.

## 1. Summary

1. `bevy_asset` is one lock-guarded table of load states plus a storage per asset type: coherent,
   well commented, and changed upstream constantly (112 commits in 12 months, none from the fork).
2. Most useful for the fork: image loading works only if `bevy_render` runs. Without it every
   image load waits forever without an error. The Vulkan renderer meets this with its first texture.
3. Three implicit rules cost work: a file is loaded once per label requested while it loads; one
   asset can have several reference counts; settings after the first load of a path are ignored.
4. I recommend no change to upstream files. The "do it" items are fork-only: loader registration
   in `bevy_vulkan`, usage rules, a test helper, tests that record today's numbers, Miri after merges.
5. Measured claims come from scratch tests (section 6). Items the brief keeps out of public files
   are not in this report; their locations are in the last message of the session.

## 2. How it is built now

**Server and storage.** `AssetPlugin::build` builds the sources, creates the
`AssetServer` and adds `handle_internal_asset_events` to `PreUpdate`
(`crates/bevy_asset/src/lib.rs:354-441`). The server is an `Arc` around
`AssetServerData`: an `RwLock<AssetInfos>`, the loader registry, and a channel
for results (`src/server/mod.rs:73-82`). `AssetInfos` maps
`path → type → index` and holds one `AssetInfo` per asset with three load
states and six dependency sets (`src/server/info.rs:25-50`, `121-141`).
`init_asset::<A>()` adds an `Assets<A>` resource and two systems per type
(`lib.rs:658-690`). `Assets<A>` is a generational `Vec` for index ids plus a
`HashMap` for UUID ids (`src/assets.rs:288-296`).

**A load.** `AssetServer::load` → `get_or_create_path_handle_erased`
(`info.rs:225-339`) returns a handle at once and says whether to load →
`spawn_load_task` on the IO pool (`mod.rs:401-441`) → `load_internal`
(`mod.rs:533-764`) picks meta, loader and reader (`mod.rs:1394-1487`) and runs
the loader inside a `LoadContext` with `catch_unwind` (`mod.rs:1489-1526`) →
the result goes through the channel → next `PreUpdate`,
`handle_internal_asset_events` (`mod.rs:1898`) calls `process_asset_load`
(`info.rs:445-625`), which puts the values into `Assets<A>` and propagates the
load states to dependents.

**A drop.** `StrongHandle::drop` sends an event (`src/handle.rs:89-96`). The
per-type system `Assets::<A>::track_assets` reads it in `PreUpdate`, asks the
server whether the asset is really unused, and removes the value
(`assets.rs:570-587`, `info.rs:758-805`).

**Around it.** Sources are reader/writer/watcher trait objects
(`src/io/mod.rs`, `src/io/source.rs`), with an in-memory one for tests
(`src/io/memory.rs`). The processor is a second `AssetServer` with its own id
space and a write-ahead log (`src/processor/mod.rs:160-181`, `1256-1348`).
Handles are serialized by path through the `LoadFromPath` trait
(`src/reflect.rs:424-460`).

**Images.** `Image` is pixel bytes plus wgpu-types descriptors
(`crates/bevy_image/src/image.rs:651-688`). `ImagePlugin` registers the asset
and only *preregisters* `ImageLoader` (`image.rs:217-276`).

**glTF.** `GltfLoader::load_gltf` is one 665-line function
(`crates/bevy_gltf/src/loader/mod.rs:314-978`). It produces meshes, images,
`GltfMaterial` values and, per scene, a whole `World` wrapped as `WorldAsset`
(`loader/mod.rs:840-953`). It does not know `bevy_pbr`: extension handlers add
renderer types (`crates/bevy_pbr/src/gltf.rs:105-140`).

**Two scene systems.** The old one, `bevy_world_serialization`: `WorldAsset`
(a `World`) and `DynamicWorld` (reflected values), instantiated by
`WorldInstanceSpawner` (`src/world_asset_spawner.rs:82-106`). The new one,
`bevy_scene`: a `Scene` resolves into a `ResolvedScene` of templates
(`src/resolved_scene.rs:166-185`) and is written to an entity through
`bevy_ecs`'s `BundleWriter`; scenes travel as `ScenePatch` assets
(`src/scene_patch.rs:20-30`). `bevy_bsn` is a text parser for a future `.bsn`
format; nothing uses it yet (only `bevy_internal` re-exports it).

## 3. Points

Short paths: `server/…`, `assets.rs`, `handle.rs`, `loader.rs`, `reflect.rs`
and `asset_changed.rs` are in `crates/bevy_asset/src/`; `loader/mod.rs` is in
`crates/bevy_gltf/src/`; a bare `mod.rs` or `info.rs` continues the path named
just before it.

### 3.1 Image loading depends on `bevy_render`, and a loader that never arrives hangs loads silently

**Problem.** `ImagePlugin` preregisters `ImageLoader`
(`crates/bevy_image/src/image.rs:275`). Outside tests the loader itself is
registered in exactly one place: `TexturePlugin::finish` in `bevy_render`
(`crates/bevy_render/src/texture/mod.rs:46-59`). The reason is that the loader
is built with the set of compressed formats the GPU supports, and
`bevy_render` derives that set from wgpu device features
(`crates/bevy_render/src/settings.rs:214-215`, `image.rs:2458-2473`). So a
fact about the renderer decides whether a CPU-side loader exists, and the
wiring sits in the wgpu renderer. A preregistered loader makes every load of
its extensions wait (`crates/bevy_asset/src/server/loaders.rs:78-110`,
`185-190`). Nothing turns "never registered" into an error; the wait ends only
in `push` (`loaders.rs:31-71`).

**Cost today.** Test E7: a preregistered loader that is never registered
leaves the handle in `Loading` after 3,000 updates, with 0 failure events,
also after `App::finish` and `cleanup`. For the fork: `bevy_vulkan` already
had to register `Shader` and `ShaderLoader` itself for the same reason
(`crates/bevy_vulkan/src/lib.rs:151-155`). An app with `ImagePlugin` and
`VulkanPlugin` but no `RenderPlugin` will load no PNG, and a glTF with
external textures will never count as loaded with dependencies (the second
half is inferred from `loader/mod.rs:1057-1065` and `1998-2005`, not run).
Upstream fixed a deadlock in this same mechanism this month (#26502,
2026-12-15).

**Instead.** Fork-only, in `bevy_vulkan`, with its first texture work:

1. A pure function from the Vulkan feature bits (BC, ETC2, ASTC LDR/HDR) to
   `CompressedImageFormats`, with a unit test.
2. Once the device exists: insert `CompressedImageFormatSupport` if it is
   missing and call `register_asset_loader(ImageLoader::new(formats))`,
   unless `TexturePlugin` is added. Registering late is fine; waiting loads
   then continue.
3. A test in a new file: headless app, memory source with a 1×1 PNG,
   `ImagePlugin` and the Vulkan plugin with an injected format set, a bounded
   number of updates, assert `LoadState::Loaded`. Needs no GPU.
4. A guard: some frames after startup, poll
   `AssetServer::get_asset_loader_with_extension` once and log an error if it
   is still pending.

One thing to decide then: `GltfPlugin::finish` reads the same resource at
`finish` and falls back to "no compressed formats" with a warning
(`crates/bevy_gltf/src/lib.rs:282-291`). If the Vulkan device is created
later than `finish`, compressed textures inside glTF files are decoded for a
device that supports none (inferred).

**Size, risk.** About 60–100 lines plus tests, one crate, new files. Low
risk. No Bevy API changes. Behavior changes only for apps without
`bevy_render`.

**Merges.** None: no upstream file is touched. The upstream files it leans
on changed 5 (`texture/mod.rs`), 27 (`image.rs`), 15 (`bevy_gltf/src/lib.rs`)
and 5 (`loaders.rs`) times in 12 months, but it uses only `ImageLoader::new`,
`CompressedImageFormats` and `CompressedImageFormatSupport`.

**Recommendation.** Do it. Sure about the hang (tested). Fairly sure about
the remedy (not built).

### 3.2 A file is loaded once per label requested while it loads

**Problem.** An asset is known only as `(path with label, type)`
(`crates/bevy_asset/src/server/info.rs:123`). A request for `file#label`
without a live entry starts its own task (`server/mod.rs:385-396`).
`load_internal` then gets the root with `HandleLoadingMode::Force`, which
always loads, even while another task loads the same file
(`mod.rs:657-668`), and sends the root with all labeled assets as loaded
(`mod.rs:747-750`, `info.rs:454-467`). The code says so in a TODO
(`mod.rs:593-596`).

**Cost today.** Test E1: four labels of one file requested in one frame ran
the loader 4 times and produced 4 `Added` and 12 `Modified` events for the
four sub-assets. In general N requests mean N parses and N² inserts. This is
the usual way to use glTF: `examples/animation/animated_mesh.rs:42` and `:58`
(two labels), `examples/stress_tests/many_foxes.rs:140-142` and `:159` (four
labels of one file). Each `Modified` makes the renderer extract that asset
again (`crates/bevy_render/src/render_asset.rs:335-338`). The old scene
spawner carries a workaround: for a few frames after an `Added` or
`Modified` event it ignores further `Modified` events
(`crates/bevy_world_serialization/src/world_asset_spawner.rs:88-99`,
`613-627`, `668-683`).

**Instead.**

- Fork rule, no upstream file: load the root once, keep that handle, and
  take the parts from the loaded `Gltf` (`scenes`, `animations`, `meshes`,
  `crates/bevy_gltf/src/assets.rs:18-46`). One parse, no repeated events.
- A test in a new fork-only file that records today's numbers (E1), so an
  upstream fix shows up at a merge as a changed number.
- Core fix, in upstream files: in `load_internal`, for a labeled path and
  `force == false`, ask for the root with `Request`. If the root is already
  loading, start nothing; park the label on the root's `AssetInfo` and settle
  it when the root's result is processed (present: nothing to do; absent:
  send `Failed` with `MissingLabel`). The hard part is cancellation: a load
  task dies when its handle is dropped (`mod.rs:587-589`, `info.rs:778`), so
  parked labels must restart the load then.

**Size, risk.** Rule and test: about 60 lines of test, no risk. Core fix:
about 120–180 lines in `server/mod.rs` and `server/info.rs`, medium to high
risk (hot reload, dropped handles). It changes behavior (fewer loads and
events), not API.

**Merges.** `server/mod.rs` changed 24 times and `info.rs` 5 times in 12
months. `load_internal` alone was changed by 7 upstream commits (#22628,
#22989, #23663, #24624, #25506, #25509, #25664). A fork patch there would
conflict often.

**Recommendation.** Rule and test: do it. Core fix: leave it, unless load
time of large glTF files becomes a measured problem for the fork. Sure about
the problem (measured), fairly sure about leaving the core.

### 3.3 One asset can have several reference counts

**Problem.** `AssetHandleProvider::get_handle` makes a new
`Arc<StrongHandle>` on every call (`crates/bevy_asset/src/handle.rs:53-66`).
Two callers use it for an index that already has one: the server, when a path
is requested after its last handle died but before the drop was processed
(`server/info.rs:296-312`), and `Assets::get_strong_handle`
(`assets.rs:412-425`). Each `Arc` sends its own drop event. Two different
counters make up for it: `AssetInfo::handle_drops_to_skip` (`info.rs:45-47`,
`773-776`) and `Assets::duplicate_handles` (`assets.rs:293-295`, `492-502`).
The types allow "storage has the value, server has no record", and the code
reaches it.

**Cost today.** Test E2: load a file, call `get_strong_handle`, drop the
first handle. Afterwards the value is still in `Assets`, but
`is_managed` is false, the load state is `None`, `get_handle(path)` is
`None`, and loading the path again creates a second id and loads the file a
second time. The second handle also has no path, so serialization treats it
as ephemeral (`reflect.rs:348-360`). Upstream fixed a counting bug in
`duplicate_handles` in June (#24251).

**Instead.**

- Fork rule: for an asset that came from the server, get more handles with
  `AssetServer::get_id_handle` (`server/mod.rs:1229-1242`), which upgrades
  the real `Arc`. Use `Assets::get_strong_handle` only for assets from
  `Assets::add`. Two methods for one need, and the wrong one seems to work.
- Core fix, in upstream files: one mechanism instead of two. Give each
  `StrongHandle` an epoch, keep the current epoch per index, and ignore drop
  events of older epochs; let `get_strong_handle` upgrade an existing `Arc`
  first. Both counters go away.

**Size, risk.** Rule: none. Core fix: about 150 lines in `assets.rs`,
`handle.rs`, `info.rs`; medium to high risk, as it is the lifetime of every
asset. `Handle::path` of such handles would change from `None` to the path.

**Merges.** `handle.rs` changed 16 times, `assets.rs` 5, `info.rs` 5 in 12
months.

**Recommendation.** Rule: do it. Core fix: leave it. Sure about the
behavior (tested), fairly sure about leaving it.

### 3.4 Unsafe code here rests on `bevy_ecs` rules that keep changing

**Problem.** `AssetChanged` implements the unsafe ECS traits `WorldQuery` and
`QueryFilter` by hand, to read a resource while a query iterates
(`crates/bevy_asset/src/asset_changed.rs:156-324`). Its safety depends on the
rules of traits defined in `bevy_ecs`, and on `AssetChanges` staying private
to the crate (`asset_changed.rs:25-37`). `bevy_scene` allows unsafe for the
whole crate (`crates/bevy_scene/src/lib.rs:1`);
`src/resolved_scene.rs` has 11 unsafe blocks and 2 unsafe functions. Most
of their comments rest on the "same `World`" rule of `BundleWriter`, which is
written down in another crate
(`crates/bevy_ecs/src/bundle/writer.rs:88-92`, `132-137`).

**Cost today.** `asset_changed.rs` changed 10 times in 12 months: 7 times
because the ECS traits changed (#22653, #22930, #22910, #25175, #25731,
#25946, #26213), once to fix undefined behavior in this very impl (#23138,
2026-03-01), once to fix its safety comment (#22795).
`resolved_scene.rs` changed 13 times since April. Each merge can silently
change what these comments rely on.

**Instead.** Nothing in upstream files. A step in the fork's merge routine:
when a merge touches `crates/bevy_ecs/src/query/`,
`crates/bevy_ecs/src/bundle/writer.rs`, or these two files, run
`cargo +nightly miri test -p bevy_asset asset_changed` and
`cargo +nightly miri test -p bevy_scene`.

**Size, risk.** A script or CI step. No risk. I did not run Miri here, so
its run time on these tests is unknown.

**Merges.** None.

**Recommendation.** Do it. Fairly sure.

### 3.5 Loaders and the server's bookkeeping can only be tested through a whole `App`

**Problem.** `LoadContext::new` is `pub(crate)` and needs an `AssetServer`
(`crates/bevy_asset/src/loader.rs:383`, `407-424`); its only caller is the
server (`server/mod.rs:1500-1501`). So a loader runs only inside a live
server with task pools, a source and polling. `server/info.rs` (874 lines)
has no unit test: `process_asset_load` takes `&mut World` because it also
inserts the value (`server/info.rs:445-474`).

**Cost today.** The polling helper `run_app_until` exists five times
(`crates/bevy_asset/src/lib.rs:1023`, `crates/bevy_gltf/src/loader/mod.rs:2127`,
`crates/bevy_image/src/saver.rs:209`, `crates/bevy_scene/src/lib.rs:2999`,
`benches/benches/bevy_scene/spawn.rs:409`). The glTF tests add six plugins to
parse a JSON string (`loader/mod.rs:2103-2123`). The server's 36 tests sit in
`lib.rs`, about 2,900 of its 3,675 lines; those I read each drive an `App`
(`lib.rs:974-1032`).

**Instead.**

- (a) Fork-only: one small test helper in a new file, built on public API
  only (`MemoryAssetReader`, `AssetSourceBuilder`, `AssetPlugin`): put bytes
  at a path, load, run a bounded number of updates, return app and handle.
  My scratch tests needed about 40 lines for this. Use it for fork tests that
  go through the server (WESL shaders, later textures).
- (b) In upstream files: split `process_asset_load` into a pure step on
  `AssetInfos` that returns what to insert and which events to send, so the
  state propagation can be tested without a `World`.

**Size, risk.** (a) about 80 lines, no upstream file, no risk. (b) about 150
changed lines in `info.rs` and `mod.rs`, medium risk.

**Merges.** (a) none. (b) see 3.2.

**Recommendation.** (a) do it when the second fork test needs it. (b) leave
it. Sure.

### 3.6 Settings are ignored after the first load of a path

**Problem.** Loader settings are not part of an asset's identity. If the
entry for path and type exists, the new settings are dropped
(`crates/bevy_asset/src/server/info.rs:266-272`, which names upstream issue
11111).

**Cost today.** Test E3: the same path loaded with two different settings
gives one handle, one loader run, and the first settings for both. No error,
no log. The glTF loader orders its work around this
(`crates/bevy_gltf/src/loader/mod.rs:434-440`, `500-502`) and loads external
textures with per-use color space and sampler (`loader/mod.rs:1998-2005`). It
follows that an image file used with two samplers, or as color in one place
and as data in another, gets whichever came first (inferred, not run with
glTF).

**Instead.** Fork rule: one path, one set of settings. If two are needed,
give the file two paths. A warning in `info.rs` is not possible without
comparing closures, since repeated identical requests are normal.

**Size, risk, merges.** None.

**Recommendation.** Leave the core, keep the rule. Sure about the behavior
(tested).

### 3.7 One lock for all bookkeeping, and tasks that may run inline

**Problem.** All bookkeeping is behind one synchronous `RwLock`
(`server/mod.rs:74`). Loaders take it for every sub-asset
(`loader.rs:542`), each `track_assets` system takes it for writing every
frame, per asset type, even with nothing to do (`assets.rs:575`), and
`load` holds it while it spawns the task (`mod.rs:385-441`). On a
single-threaded executor a spawned task can run at once, so the code drops
and retakes the lock around every spawn, written out at four places with
eight `multi_threaded!` blocks (`mod.rs:410-437`, `478-519`, `876-923`,
`2040-2064`).

**Cost today.** Four deadlock fixes around these locks in 26 months:
#15522, #15808, #23980, #26502; the last two within 12 months. A fifth,
#22017, was in the processor's own locks. I did not measure contention.

**Instead.** In upstream files: one helper that owns the "drop, spawn,
retake" sequence, about 60 lines in one file, low risk, no API change. It
removes the repetition, not the cause.

**Merges.** `server/mod.rs`: 24 changes in 12 months.

**Recommendation.** Leave it. It matters for the fork only if it builds
without `multi_threaded` (for example for the web). Fairly sure.

### 3.8 World serialization exists twice, and the two copies differ

**Problem.** `WorldAsset` and `DynamicWorld` double everything in
`WorldInstanceSpawner`: fields (`world_asset_spawner.rs:84-104`), methods
(`:164-259`, `:273-352`, `:358-436`), component hooks
(`crates/bevy_world_serialization/src/lib.rs:73-94`, `98-117`) and the copy
into a world (`dynamic_world.rs:92-204`, `world_asset.rs:64`). In the
`WorldAsset` copy, ids of the source world are looked up in the destination
world (`world_asset.rs:82-85`, `116-121`); the `DynamicWorld` copy uses the
destination's own ids (`dynamic_world.rs:183-190`). Nothing in the types
tells the ids of two worlds apart.

**Cost today.** Test E6: a resource in a `WorldAsset` does not reach a fresh
world (`None`) and does not replace an existing one; the same content
through `DynamicWorld` arrives. The glTF loader puts no resources into its
worlds, so glTF is not affected.

**Instead.** A fix of about 15 lines in `world_asset.rs` plus a test: use
`reflect_component.register_component(world)` as `dynamic_world.rs:183` does.
Removing the duplication is not worth it: the spawner calls itself "on its
way out" (`world_asset_spawner.rs:556-557`).

**Merges.** `world_asset.rs` changed twice in 12 months.

**Recommendation.** Leave the duplication. The small fix: do it later, only
if the fork saves resources in `WorldAsset` scenes. Sure about the behavior
(tested).

### 3.9 The new scenes cannot work without the asset system

**Problem.** Every spawn, also of an inline `bsn!` scene, reads
`AssetServer` and `Assets<ScenePatch>` (`crates/bevy_scene/src/spawn.rs:182-187`).
A queued scene becomes an asset and goes through the server's channel
(`spawn.rs:189-200`).

**Cost today.** Test E4: a scene without dependencies, queued in `Update` of
frame 3, exists after frame 4. The docs say "this frame" (`spawn.rs:61`,
`262`). Test E4b: `World::spawn_scene` on a bare `World` panics
(`spawn.rs:183`). Scene logic therefore needs an `App` with `AssetPlugin` in
every test (`spawn.rs` test module, `lib.rs:2999`).

**Instead.** Nothing for the fork. Upstream is rebuilding this (84 commits
since the crate got this name on 2026-04-04; `spawn.rs` 15,
`resolved_scene.rs` 13), and a text parser for the same notation now
exists in `bevy_bsn` next to the macro's parser
(`crates/bevy_scene/macros/src/bsn/parse.rs`), not yet connected. That the
two cover the same grammar is inferred from `crates/bevy_scene/src/lib.rs:892-893`;
I did not read the `bevy_bsn` parser.

**Recommendation.** Leave it, and do not build fork code on `queue_spawn_scene`
timing. Sure about the behavior (tested).

## 4. Looked at and fine

- **Sources and IO** (`bevy_asset/src/io/mod.rs`, `memory.rs`): small traits,
  erased variants, an in-memory source that makes every test above possible
  without a disk. I read the traits and the memory source, not the platform
  backends.
- **Processor** (`processor/mod.rs:1033-1254`, `1256-1348`): its own server
  and id space, hashes decide what to redo, a write-ahead log with recovery,
  1,827 lines of tests on memory sources. Self-contained.
- **Loader registry** (`server/loaders.rs`): small, and unit-tested without
  an `App` (5 tests).
- **Loader panics** are caught and become a load error
  (`server/mod.rs:1502-1518`).
- **Handle serialization** through `LoadFromPath` (`reflect.rs:424-460`): one
  trait, three impls, and a fake in tests
  (`bevy_world_serialization/src/serde.rs:731`). A good seam.
- **glTF and PBR are separate.** `bevy_gltf` depends on neither `bevy_pbr`
  nor `bevy_render`; `bevy_pbr` adds its material through a handler
  (`bevy_pbr/src/gltf.rs:105-140`). The price is a field-by-field mapping
  with matching cargo features on both sides (`gltf.rs:31-101`). For the
  fork this is an asset: its renderer can add its own handler.
- **meshopt decoder** (`bevy_gltf/src/loader/extensions/khr_meshopt_compression.rs:98-262`):
  every precondition of the C call is checked a few lines above it, with 12
  tests. Unsafe with local reasons.
- **`bevy_image` needs only `wgpu-types`**, not wgpu. `Image::from_buffer`
  and the format decoders are plain functions, callable without a GPU
  (used so at `bevy_gltf/src/loader/mod.rs:1024`).
- **UUID ids beside index ids**: a second kind of identity that the server
  never tracks. The rule is applied the same way everywhere
  (`server/mod.rs:1048-1051`, `1173-1176`), so I would leave it.

## 5. Not checked

- `bevy_asset`: the file, watcher, embedded, Android, Wasm and web sources;
  `path.rs`, `id.rs`, `saver.rs`, `transformer.rs`, `processor/process.rs`,
  `processor/log.rs`, the derive macros; the body of most tests.
- `bevy_scene`: the `bsn!` macro (parse, codegen), `scene_list.rs`,
  `scene_component.rs`, the 75 tests in `lib.rs`.
- `bevy_bsn`: only the manifest and module list.
- `bevy_world_serialization`: `serde.rs`, `dynamic_world_builder.rs`,
  `world_filter.rs`.
- `bevy_gltf`: `load_material`, `load_node`, animation, vertex attributes,
  the other extension files.
- `bevy_image`: `ktx2.rs`, `dds.rs`, `basis.rs`, `svg.rs`, atlas builders,
  savers, and the methods of `Image` (`image.rs:1153-2217`).
- No GPU tests, no benchmarks, no Miri, no build without `multi_threaded` or
  for Wasm. Lock contention and load times were not measured.
- How crates outside the area use assets, beyond the lines cited.

## 6. What I ran

Rust 1.101.0. Scratch integration tests on public API only, in
`crates/<crate>/tests/`, deleted afterward and not committed. All passed;
they print the numbers used above.

| Test | Crate | Result |
| --- | --- | --- |
| E1 | `bevy_asset` | 4 labels of one file: loader ran 4 times; 4 `Added`, 12 `Modified` |
| E2 | `bevy_asset` | after `get_strong_handle` and dropping the first handle: value in `Assets`, `is_managed` false, state `None`; a new load gets index 1 instead of 0; second handle has no path |
| E3 | `bevy_asset` | two settings for one path: same id, both read the first setting, 1 loader run |
| E7 | `bevy_asset` | preregistered, never registered: `Loading` after 3,000 updates, 0 failure events |
| E4 | `bevy_scene` | queued in `Update` of frame 3, present after frame 4 |
| E4b | `bevy_scene` | `spawn_scene` on a bare `World` panics at `spawn.rs:183` |
| E6 | `bevy_world_serialization` | resource via `WorldAsset`: `None`; via `DynamicWorld`: `Some(Score(42))`; existing `Score(1)` not replaced |

`cargo fmt`, clippy and the crates' own test suites were not run, since no
file other than this report changed.

A reviewer should look most closely at 3.1 (it decides work in
`bevy_vulkan`) and at the two "inferred" statements in 3.1 and 3.6.
