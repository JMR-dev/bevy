# Architecture review: whole

Scope: dependencies between all crates, features, public API as a whole, error
handling, panics, and conventions that differ between crates. Read on `main`
at `edc0cc33c`. The last upstream commit in it is `addd6a482` (2026-12-20).
Counts of "upstream changes in 12 months" are commits reachable from that
commit since 2025-12-25 (2,543 in all).

Numbers marked *(approx.)* come from text searches, not from the compiler.
Everything else was checked with `cargo tree`, `cargo test` or by opening the
file.

## 1. Summary

The crate graph is sound: no cycles, and both fork-only crates are leaves, so
a merge can break them but never the other way round. The largest gap is in
CI, not in code: 580 of the 1,557 tests of the fork's two crates need a Vulkan
device and never run. On a software driver 1,407 of 1,412 passed here in 14
seconds; a new workflow closes the gap at no merge cost (point 1). Running a
shader compiler on its own stack is written twice in fork-owned files (point
2), and versions that must move together are tied only by comments (point 3).
Upstream's weak spots, features forwarded by hand and `bevy_remote` pulling in
the UI stack, are best left alone here (points 4, 5). `docs/fork-divergence/`
is not on `main`, only on the branch `ci/fork-settings`.

## 2. How it is built now

**Workspace.** The root manifest takes every directory under `crates/` as a
member (`Cargo.toml:15-19`): 69 crates, plus 13 nested macro and helper crates
such as `crates/bevy_ecs/macros`. There is no `[workspace.dependencies]`, so
each crate states the version of each dependency itself. Lints are shared
(`Cargo.toml:54-91`), and all 69 manifests opt in with `[lints] workspace =
true`.

**Layers.** Counting optional edges, the graph is 21 levels deep and has no
cycle. A selection, with the fork's crates in bold:

| Level | Crates |
| --- | --- |
| 0-1 | `platform`, `ptr`, `macro_utils`, `utils`, `tasks`, `derive`, **`vulkan_rhi`** |
| 2-4 | `reflect`, `ecs`, `math`, `app`, `shape`, `curve` |
| 5-7 | `color`, `input`, `log`, `time`, `transform`, `diagnostic`, `asset` |
| 8-11 | `image`, `mesh`, `shader`, `material`, `window`, `camera`, `text`, `extract`, `picking` |
| 12 | `render`, `light`, `sprite`, `input_focus`, **`vulkan`** |
| 13-15 | `core_pipeline`, `ui`, `winit`, `pbr`, `sprite_render`, `ui_render`, `solari` |
| 16-18 | `dev_tools`, `feathers`, `remote`, `inspector` |
| 19-20 | `internal`, `dylib` |

`bevy_ecs` and `bevy_reflect` each have 49 direct dependents among the 69
crates, `bevy_app` 46, `bevy_platform` 45.

**Facade.** `bevy` depends only on `bevy_internal` (`Cargo.toml:798`), which
re-exports each crate under a feature (`crates/bevy_internal/src/lib.rs`) and
builds `DefaultPlugins` (`crates/bevy_internal/src/default_plugins.rs`). The
root has 186 features (`Cargo.toml:138`). 151 of them only forward to a
feature of the same name among the 161 of `bevy_internal`
(`crates/bevy_internal/Cargo.toml:12`), which forwards to the crates.

**Rendering.** `bevy_render` is the only crate that talks to wgpu, with
`bevy_solari`. But `wgpu-types` is the common vocabulary: 16 manifests pin it,
among them `bevy_mesh`, `bevy_image`, `bevy_camera`, `bevy_material` and
`bevy_shader`. The render sub-app is named by the type `RenderApp`
(`crates/bevy_render/src/lib.rs:382`), which 11 other crates use 216 times
*(approx.)*.

**The fork's crates.** `bevy_vulkan_rhi` wraps `ash` and depends on no Bevy
crate (`crates/bevy_vulkan_rhi/Cargo.toml:12-22`; 22 packages in all).
`bevy_vulkan` builds a second sub-app, `VulkanApp`, on `bevy_extract`, and
draws a triangle (`crates/bevy_vulkan/src/lib.rs:8-11`). It uses 11 Bevy
crates (`crates/bevy_vulkan/Cargo.toml:12-24`) and translates their
`wgpu-types` descriptors in `crates/bevy_vulkan/src/adapter/`. Nothing depends
on `bevy_vulkan`. It is not in `bevy_internal`, has no features, and is not
published.

Outside those two directories the fork changed 6 of upstream's source files:
`shader.rs`, `shader_cache.rs` and `lib.rs` in `crates/bevy_shader/src/`, 3
lines of `crates/bevy_render/src/render_resource/pipeline_cache.rs`, 2 lines
of `crates/bevy_inspector/src/observers.rs`, and one example. It also changed
`bevy_shader`'s manifest, `ci.yml`, `typos.toml` and `docs/linters.md`. The
fork's commits all date from 2026-12-20 to 12-24 (630 commits, about 130,000
added lines), so it has not yet been through a merge from upstream. What this
report says about merges is a forecast from upstream's history.

**Errors.** `bevy_ecs` owns the one general error type, `BevyError`
(`crates/bevy_ecs/src/error/mod.rs:94`). Systems, observers and commands may
return it, and a handler stored per world decides by severity what happens
(`crates/bevy_ecs/src/error/handler.rs:119-139`). `App` copies the handler
into each sub-app (`crates/bevy_app/src/app.rs:1236-1242`). Everything else
uses `thiserror` enums of its own: 225 of them in 31 crates *(approx.)*.
Outside `bevy_ecs` and `bevy_asset`, `BevyError` is named in 7 crates. A
plugin can't return an error at all: `Plugin::build` returns `()`
(`crates/bevy_app/src/plugin.rs:56-58`).

**CI.** `ci.yml` runs `cargo test --workspace --lib --bins --tests` on three
systems (`tools/ci/src/commands/test.rs:26`), which includes the fork's
crates. Upstream's jobs for builds without default features, unused
dependencies, Android and browsers run only in a merge queue
(`.github/workflows/validation-jobs.yml:162`), which this repository doesn't
have.

## 3. Points

### Point 1. The device tests of the fork's crates never run in CI

**Problem.** `bevy_vulkan_rhi` has 1,412 tests and `bevy_vulkan` 145. 551 and
29 of them carry `#[ignore = "requires a Vulkan 1.3 device"]` or a similar
reason: 580 of 1,557, or 37 %. Every job in `ci.yml` leaves them out. The
tests already return early when a device lacks what they need
(`crates/bevy_vulkan_rhi/src/test_support.rs:129-141`), so the attribute only
stands for "no driver at all". Upstream's `example-run.yml:115-124` shows that
a runner can install one: Mesa's software driver, lavapipe.

**Cost today.** The paths that reach a driver are exactly the ones a merge
from upstream can break without a compile error: a new `naga` writes different
SPIR-V, a new `ash` changes a struct. Today that shows only when someone runs
the ignored tests by hand. I ran them in this session, on 4 processors without
a GPU, with Mesa 25.2.8 (llvmpipe, Vulkan 1.4.318) and Rust 1.101:

| Command | Validation layer | Passed | Failed | Time |
| --- | --- | --- | --- | --- |
| `cargo test -p bevy_vulkan_rhi --lib` | none | 861 | 0 (551 ignored) | 0.1 s |
| the same with `-- --include-ignored` | none | 1,407 | 5 | 14.2 s |
| the same with `-- --include-ignored` | Ubuntu's 1.3.275 | 1,394 | 18 | 16.3 s |
| `cargo test -p bevy_vulkan --lib` | none | 116 | 0 (29 ignored) | 6.8 s |
| the same with `-- --include-ignored` | none | 131 | 14 | 3.9 s |
| the same with `-- --include-ignored` | Ubuntu's 1.3.275 | 145 | 0 | 4.2 s |

The test build of `bevy_vulkan_rhi` took 39 seconds.

Of the 5 failures without a layer, 2 assert that the layer is present. The
other 3 look like assumptions about one vendor's driver (inferred, not
debugged):

- `commands::ownership_tests::moves_a_buffer_and_an_image_to_another_queue`
  fails with `TimelineTaken`
  (`crates/bevy_vulkan_rhi/src/commands/ownership_tests.rs:45`). Lavapipe
  probably gives both roles the same queue.
- `swapchain::device_tests::describes_only_modes_the_surface_offers` and
  `switches_modes_and_releases_images_with_maintenance1`
  (`crates/bevy_vulkan_rhi/src/swapchain/device_tests.rs:320` and `:254`)
  expect a present mode to be compatible with itself.

The 14 failures of `bevy_vulkan` are all "the validation layer is missing".
The 15 further failures with Ubuntu's layer are validation errors that the
tests don't expect, such as `VUID-VkDeviceCreateInfo-pNext-pNext`. The likely
cause is that this layer (1.3.275) is older than the Vulkan version the
driver offers (inferred).

**Instead.** A new workflow, `.github/workflows/vulkan-device-tests.yml`:

1. Trigger on pull requests that touch `crates/bevy_vulkan*/**`,
   `crates/bevy_shader/**` or a `Cargo.toml`, and on `workflow_dispatch`.
2. On `ubuntu-latest`, use the repository's actions `install-linux-deps` and
   `install-rust`, then install `mesa-vulkan-drivers` and
   `vulkan-validationlayers`.
3. Run `cargo test -p bevy_vulkan --lib -- --include-ignored`. This is green
   today.
4. Run the same for `bevy_vulkan_rhi`. Start by passing `--skip` for the
   three tests above and for those the old layer trips on, each with a
   comment. Then make the three ask the device first, as the others do, and
   install a current layer from the Vulkan SDK, and drop the skips.
5. Add the workflow to `docs/fork-divergence/github-workflows.md`, and to the
   ruleset for `main` once it has been green for a week.

**Size and risk.** One new YAML file of about 50 lines, and up to 3 tests in
fork-only files. No public API or behavior changes. The risks are a software
rasterizer that behaves differently between Mesa versions, and one more job in
a repository limited to 10 GB of caches. The job needs no cache of its own:
the two crates build in about a minute.

**Merges.** None. The file is new, and upstream changed `ci.yml` 55 times and
`example-run.yml` 27 times in 12 months, which is the reason not to put the
job there.

**Recommendation.** Do it. Sure. Not verified: the runs on real hardware, and
on Windows and macOS.

### Point 2. One mechanism written twice: a compiler on its own stack

**Problem.** Both shader paths run a recursive compiler on a thread with a
large stack, try a smaller stack if that thread can't start, and scale their
limits by the stack's `divisor`. Each has its own copy:

| | `bevy_shader` (WESL to WGSL) | `bevy_vulkan` (WGSL or SPIR-V to SPIR-V) |
| --- | --- | --- |
| `struct Stack` | `src/wesl_limits.rs:34-43`, `divisor: u32` | `src/shader_limits.rs:31-36`, `divisor: usize` |
| `STACKS` | `src/wesl_limits.rs:52-61` | `src/shader_limits.rs:48-57` |
| `on_own_stack` | `src/wesl_limits.rs:237-256` | `src/shader_translation.rs:147-171` |
| on a panic | resumes it | turns it into an error |
| no thread starts | `io::Error`, mapped by the caller | `ShaderCacheError::CompilerUnavailable` |

The scanner that both use to measure nesting is already shared
(`crates/bevy_shader/src/lib.rs:6`). The runner is not.

**Cost today.** Commit `78688c46f` ("compile on a smaller stack where the
usual one doesn't fit") had to change both copies: 124 lines in
`wesl_limits.rs`, and 180 in `shader_limits.rs` and `shader_translation.rs`.
The two already differ in the integer type and in what a panic does, and
nothing says which difference is meant.

**Instead.**

1. First record today's behavior of both callers where the tests don't yet:
   which stack is tried first, that the second is tried when the first can't
   start, and what a panic becomes. `shader_cache/thread_tests.rs` and
   `shader_limits_tests.rs` cover most of it.
2. Add `crates/bevy_shader/src/own_stack.rs` with `pub struct Stack { bytes,
   divisor: u32 }` and `pub fn on_own_stack<T: Send>(name: &str, stacks:
   &[Stack], run: impl Fn(u32) -> T + Sync) -> io::Result<thread::Result<T>>`.
   Returning the thread's result lets each caller keep its own answer to a
   panic. Keep the variant for the web there, as it is.
3. Make `wesl_limits.rs` and `shader_translation.rs` call it. Each keeps its
   own `STACKS`, since the sizes differ for a reason.
4. Delete the two private copies in a commit of its own.

**Size and risk.** About 90 lines in one new file, about 60 removed from each
of two files, one line in `crates/bevy_shader/src/lib.rs`. Two crates.
`bevy_shader` gets one more public module that upstream doesn't have, beside
`nesting`. Behavior stays the same. The risk is low, because the tests named
above pin it down.

**Merges.** All of these files but `lib.rs` are fork-only. Upstream changed
`crates/bevy_shader/src/lib.rs` twice in 12 months. The entry
`wesl-compilation.md` should name the new module.

**Recommendation.** Do it. Fairly sure. It is small, and worth doing before a
third caller appears.

### Point 3. Versions that must move together are tied only by comments

**Problem.** Without `[workspace.dependencies]`, each manifest repeats the
versions it needs:

- `wgpu-types = "31"` stands in 16 manifests, and `wgpu = "31"` in 2.
- `bevy_vulkan` adds its own `naga = "31"` and `wgpu-naga-bridge = "31"`
  (`crates/bevy_vulkan/Cargo.toml:28-32`). It doesn't depend on wgpu, so
  nothing but the number keeps its `naga` the one wgpu uses.
- `bevy_shader` pins `wgsl-types` beside `wesl`, under the comment "Keep the
  version and features the same as wesl's"
  (`crates/bevy_shader/Cargo.toml:24-26`).
- `bevy_vulkan_rhi` pins `ash = "0.38"`, which `wgpu-hal` also uses.

The lock file I generated has exactly one version of each today.

**Cost today.** None yet, since no merge has happened. But upstream raised
wgpu's major version four times in 12 months (28 in January, 29 in March, 30
in July, 31 in December), and the last one changed 71 files, 17 of them
manifests (`538d9c128`). After such a merge the fork's pins stay behind. For
`wgpu-types` the compiler would complain, since `bevy_vulkan` receives those
types from `bevy_mesh` and `bevy_material`. For `naga` and `wgsl-types` it
wouldn't: the build gets a second copy, and `bevy_vulkan` translates shaders
with another `naga` than the one that the rest of the engine was tested with.
`deny.toml:97` only warns about duplicates.

**Instead.** Add three entries to the list at `deny.toml:100-107`: `naga`,
`wgpu-types` and `wgsl-types`, each with `deny-multiple-versions = true`. The
workflow `dependencies.yml` runs `cargo deny check bans` on every pull request
that touches a `Cargo.toml`, so the merge itself would fail with the name of
the crate. Add `ash` too if two copies of it are unwanted; they would work,
but cost build time.

**Size and risk.** 3 or 4 lines in one file. No code changes. The risk is a
false alarm: if upstream itself ever carries two versions of one of these for
a while, the check fails on a merge until the line is taken out again.

**Merges.** Upstream changed `deny.toml` 7 times in 12 months. A conflict in
that list is trivial to resolve, and the entry `vulkan-backend.md` should name
it.

**Recommendation.** Do it. Fairly sure. Moving the workspace to
`[workspace.dependencies]` would be the real fix, but it would touch every
manifest, and upstream changed those 269 times in 12 months: leave that.

### Point 4. Feature flags are forwarded by hand through three layers

**Problem.** A feature such as `serialize` exists in 24 crates, `trace` in 13,
`webgl` in 11. Each crate lists by hand which of its dependencies get it, then
`bevy_internal` lists the crates, then the root lists `bevy_internal`. Nothing
checks that the lists agree. A script over the manifests found 218 pairs where
a crate and its dependency share a feature name that the crate doesn't pass
on *(approx.; many are covered because `bevy_internal` names the
dependency itself)*. Two are not covered:

- `bevy_internal`'s `serialize` doesn't name `bevy_mesh`
  (`crates/bevy_internal/Cargo.toml:125-145`); only `bevy_render` passes it
  on (`crates/bevy_render/Cargo.toml:41`). Checked with `cargo tree -p bevy
  --no-default-features --features bevy_mesh,serialize`: `bevy_mesh` gets
  `[default]`. With `bevy_render` added it gets `[default,serialize]`. So
  whether `Mesh` can be serialized depends on whether the renderer is
  compiled in.
- `bevy_light` reads `feature = "webgl"`
  (`crates/bevy_light/src/cascade.rs:144-148`), but only `bevy_pbr` passes it
  on (`crates/bevy_pbr/Cargo.toml:12`). `bevy_core_pipeline` and
  `bevy_internal` depend on `bevy_light`, have the feature, and don't.

**Cost today.** For this fork, little: its two crates have no features, and
nothing here builds for WebGL without `bevy_pbr`. It matters in a merge: the
job that would notice a broken combination, `build-without-default-features`,
never runs in this repository.

**Instead.** Nothing in upstream's manifests. They are the most often changed
files of the repository: the root `Cargo.toml` 206 times in 12 months,
`crates/bevy_internal/Cargo.toml` 69 times. If the gaps ever matter, a script
under `tools/` that reports them would be a new file and could run in the
workflow of point 1.

**Recommendation.** Leave it. Sure of the finding; sure that fixing it here
costs more than it gives. Keep the fork's crates free of features for as long
as possible.

### Point 5. A headless remote protocol compiles the UI stack

**Problem.** `bevy_remote` requires `bevy_dev_tools`
(`crates/bevy_remote/Cargo.toml:38-41`) for three modules: `schedule_data`,
`inspection` and `synthetic_input` (`crates/bevy_remote/src/lib.rs:711`,
`builtin_methods.rs:8`, `inspection_methods.rs:3`, `input_methods.rs:3`).
`bevy_dev_tools` in turn requires 26 Bevy crates, among them `bevy_ui`,
`bevy_text`, `bevy_sprite`, `bevy_animation` and `bevy_picking`
(`crates/bevy_dev_tools/Cargo.toml:36-68`). `cargo tree -p bevy_remote
--no-default-features` lists 44 Bevy crates and 228 packages. The edge is from
April 2026 (`9129cb100`).

Two smaller edges of the same kind: `bevy_extract`, the generic sub-app crate,
requires `bevy_camera` for one type, `ViewVisibility`
(`crates/bevy_extract/src/extract_component.rs:7`,
`extract_instances.rs:10`), and `bevy_text` requires `bevy_clipboard`.

**Cost today.** A server that wants the remote protocol and no window builds
text shaping, UI layout and sprites. `bevy_vulkan` gets `bevy_camera`,
`bevy_image` and `bevy_mesh` through `bevy_extract` whether it uses them or
not; it uses `bevy_mesh` anyway, so today that costs nothing extra.

**Instead.** Upstream would have to move the three modules into a crate
below `bevy_dev_tools`. Here that means moving upstream's files, which is the
most expensive kind of difference to carry.

**Recommendation.** Leave it. Sure. Upstream changed
`crates/bevy_remote/Cargo.toml` 15 times and
`crates/bevy_dev_tools/Cargo.toml` 17 times in 12 months, and `bevy_extract`
is four months old and still moving.

### Point 6. Where the fork's conventions differ from upstream's

Three small things, each checked:

- **Errors that print their cause twice.** Since `92d77ff47` (2026-12-18)
  upstream's rule is that an error prints its cause in its own message and
  doesn't also return it from `source()`, because `BevyError` now prints the
  whole chain. A text search for a message with `{0}` on a `#[from]` field
  finds none in upstream's crates and 4 in the fork's:
  `crates/bevy_vulkan_rhi/src/error.rs:19-20`, `:33-34`, `:99-100` and
  `crates/bevy_vulkan_rhi/src/memory/mod.rs:85-86`. Nothing wraps a
  `VulkanError` in a `BevyError` today, so nothing is printed twice yet.
  Replace the four `#[from]` with hand-written `From` impls when that file is
  next touched. About 30 lines; `source()` then returns `None` for them.
- **Failure in a plugin.** Because `build` can't fail, each plugin picks its
  own way. `VulkanPlugin` logs and "stays idle"
  (`crates/bevy_vulkan/src/lib.rs:202-227`), and its systems then find no
  instance. That is a sound choice for a backend. But the only way to learn of
  it from code is that a resource is missing in the sub-app. A small public
  status resource in the main world would let an app or a test ask. Do it
  when the backend gets its first user outside its own example.
- **Registering `Shader`.** The asset type lives in `bevy_shader`, which has
  no plugin, so `RenderPlugin` registers it
  (`crates/bevy_render/src/lib.rs:387-388`) and `VulkanPlugin` does so too,
  behind a check (`crates/bevy_vulkan/src/lib.rs:151-155`). The check is
  needed because `init_asset` is not idempotent: it replaces the `Assets<A>`
  that is there and adds its systems again
  (`crates/bevy_asset/src/lib.rs:658-689`). So the check only works if
  `VulkanPlugin` comes second. Today the two plugins must not be combined at
  all, by documentation only (`crates/bevy_vulkan/src/lib.rs:9-11`). Leave it
  until they may be: upstream changed `crates/bevy_render/src/lib.rs` 43
  times in 12 months.

**Recommendation.** Do the first when convenient, the others later. Sure of
the facts; the benefit of each is small today.

## 4. Looked at and fine

- **The fork's crates are leaves.** `bevy_vulkan_rhi` has no Bevy dependency
  and `bevy_vulkan` has no dependents. That is the property that keeps merges
  cheap, and it is worth more than having the backend reachable through
  `bevy`'s features. Putting it into `bevy_internal` would mean edits to the
  two most often changed manifests of the repository.
- **How the backend gets its inputs.** `bevy_vulkan` takes pipeline
  descriptors from `bevy_material`, vertex layouts from `bevy_mesh`, and uses
  `bevy_shader`'s `ShaderCache`, which upstream already made generic over the
  backend (`crates/bevy_shader/src/shader_cache.rs:157`,
  `crates/bevy_vulkan/src/shader.rs:80`). The translation from `wgpu-types`
  sits in one directory with a test file beside each module. The data crates
  need no change for a second backend.
- **Lints.** All crates use the workspace's lints. Where upstream allows
  `unsafe` for a whole crate, the fork allows it per module, each time with a
  reason (`crates/bevy_vulkan/src/lib.rs:23-71`). That is stricter and costs
  nothing.
- **The error handler across sub-apps.** `insert_sub_app` and
  `set_error_handler` both copy it (`crates/bevy_app/src/app.rs:1236-1242`,
  `:1493-1505`), so `VulkanApp` gets it without code of its own.
- **Logging.** Three front ends are in use: `log` in the crates that build
  without `std`, `tracing` directly, and `bevy_log`'s re-exports. Twelve
  crates use two of them *(approx.)*. All end in the same subscriber. The fork
  follows the pattern: `tracing` where there is no Bevy dependency, `bevy_log`
  above.
- **Lists of all crates kept by hand.** `ENGINE_CRATES` in
  `crates/bevy_inspector/src/observers.rs:172-242` is the only one I found
  besides the manifests, and the test at `:449-463` fails when a crate is
  missing.
- **The new variant `ShaderCacheError::CompilerUnavailable`.** The enum is not
  `#[non_exhaustive]`, so an exhaustive `match` that upstream adds will fail
  to compile after a merge, which is the wanted signal. A `match` with a
  wildcard arm would not; the entry `wesl-compilation.md` already says what to
  do.
- **Panicking and non-panicking pairs.** `bevy_ecs` and `bevy_mesh` hold 96 of
  the 162 public `try_` functions *(approx.)*. Where I looked, each stands
  beside a panicking twin that documents its panic, as
  `Mesh::insert_attribute` and `try_insert_attribute` do
  (`crates/bevy_mesh/src/mesh.rs:466-493`). The convention is the same in
  both crates.
- **The fork's test layout.** Rules live in modules without a device and are
  tested there; tests that need one are in `*_tests.rs` files. That is why 977
  tests ran here without a device in under 7 seconds. Upstream's render
  crates are the opposite case, and not for this fork to fix: `bevy_pbr` has
  10 tests in 41,600 lines, `bevy_core_pipeline` 1 in 8,400.

Noted, without a recommendation: `bevy_vulkan` imports 19 of the 43 public
modules of `bevy_vulkan_rhi` *(approx., by module path)*. The other 24, among
them `video`, `ray_tracing`, `sparse` and `cuda`, have no user in the
workspace. The Vulkan review is the place to judge that.

## 5. Not checked

- The inside of each area. The other eight reviews cover those; I read only
  what crosses crate borders.
- Whether any `unsafe` block is sound, and anything about speed.
- Builds for Windows, macOS, browsers, Android, and without `std`.
- The device tests on real hardware. Named for the coordinator: all 551
  ignored tests of `bevy_vulkan_rhi` and all 29 of `bevy_vulkan`, and first
  the three in point 1 that failed on lavapipe.
- A current validation layer. Only Ubuntu 24.04's version 1.3.275 was tried.
- The public API of the fork's crates item by item, and the examples, benches
  and `tools/`.
- The size of the nested macro crates: the per-crate counts treat them as part
  of their parent.
- Whether `docs/fork-divergence/` on `ci/fork-settings` is complete. I read
  it, and it matches what `git diff` shows for upstream's files.

I saw no text in the repository that addresses an agent.
