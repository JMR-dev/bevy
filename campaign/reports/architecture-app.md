# Architecture review: app

Covers `bevy_app`, `bevy_tasks`, `bevy_time`, `bevy_window`, `bevy_winit`,
`bevy_extract`, `bevy_platform`, `bevy_diagnostic`, `bevy_log`, and schedules as
apps use them. Reviewed `main` at `edc0cc33c`. No code was changed.

"Verified" below means: confirmed with a throwaway test crate outside the
repository (stable 1.101.0, path dependencies on this checkout). Everything
else was read in the files named. "12 months" means since 2025-12-25.

## 1. Summary

- The core is well built: `App`, `SubApp` and `Plugin` are small, safe and `no_std`, and run in tests without a window or GPU. `bevy_time` and `bevy_extract` are cut in the right place.
- The fork has never edited these nine crates (none of its about 600 commits of the last 12 months), while 166 upstream commits touched them. I propose no edit to an upstream file here; every proposal lives in fork-only files.
- Point 1, the most valuable: the sub-app boundary has one complete client. What `bevy_render` adds on top of `ExtractPlugin` (pipelining, window sync, `First`, time feed) is tied to `RenderApp`. `bevy_vulkan` has copied two of these pieces and lacks the rest.
- Point 2: the plugin lifecycle is a protocol that three runners and every test drive by hand, and nothing enforces it.
- Point 3: an `App` looks like a value, but part of its configuration is global to the process and the first writer wins, silently.
- Points 4 and 5 (`bevy_tasks` has two `TaskPool` contracts under one name; the winit pacing logic can't be tested without a window) are real, but the answer for this fork is to leave them.
- Two items are left out of this file on purpose, as the brief asks; the session's last message names them.

## 2. How it is built now

**App and sub-apps.** An `App` is a main `SubApp`, a map of labeled `SubApp`s,
and a runner closure (`crates/bevy_app/src/app.rs:85`). A `SubApp` is a
`World`, a plugin list, an optional update schedule and an optional extract
function (`crates/bevy_app/src/sub_app.rs:66`). `App::update` runs the main
schedule, then for each sub-app `extract(main_world)` and `update`
(`sub_app.rs:572`).

**Plugins.** `add_plugins` calls `Plugin::build` at once (`app.rs:547`). Later
the runner waits until every `ready` is true, then calls `finish` and `cleanup`
once (`crates/bevy_app/src/plugin.rs:56`, `app.rs:233-297`).

**Schedules.** `App::default` installs `Main`, a single-threaded schedule whose
one system runs the labels in `MainScheduleOrder`: three startup schedules once,
then `First` to `Last` each frame (`crates/bevy_app/src/main_schedule.rs:212`,
`:288`). `RunFixedMainLoop` runs `FixedMain` zero or more times per frame
(`crates/bevy_time/src/fixed.rs:243`).

**Runners.** Three exist: the default `run_once` (`app.rs:1516`),
`ScheduleRunnerPlugin` for headless loops
(`crates/bevy_app/src/schedule_runner.rs:76`), and winit's
(`crates/bevy_winit/src/state.rs:939`), which owns the `App` inside the event
loop handler and decides per iteration whether to update
(`state.rs:526-783`).

**Windows.** A window is an entity with a `Window` component. `WindowPlugin`
spawns the primary one during `build` (`crates/bevy_window/src/lib.rs:141`).
winit creates the OS window, attaches a `RawHandleWrapper`
(`crates/bevy_winit/src/system.rs:94`), writes OS changes back into `Window`,
and applies app changes by comparing with a `CachedWindow` copy
(`system.rs:302`, `:316`). OS events are buffered and written as one
`WindowEvent` message stream (`state.rs:914`), then split into typed messages
in `PreUpdate` (`crates/bevy_window/src/system.rs:20`).

**Extraction.** `ExtractPlugin<L>` builds a sub-app for label `L`: it syncs
entities marked `SyncToSubWorld<L>`, then lends the whole main world to the
sub-world as the `MainWorld` resource while `ExtractSchedule` runs
(`crates/bevy_extract/src/extract_plugin.rs:52-98`, `:136`). `RenderApp` and
the fork's `VulkanApp` are its two clients
(`crates/bevy_render/src/lib.rs:399`, `crates/bevy_vulkan/src/lib.rs:162`).

**Tasks.** Three global pools sit in `OnceLock` statics
(`crates/bevy_tasks/src/usages.rs:7`), created by `TaskPoolPlugin`
(`crates/bevy_app/src/task_pool_plugin.rs:161`). A system in `Last` ticks the
main thread's local executor (`task_pool_plugin.rs:18`, `:38`).

**Time.** `time_system` in `First` advances `Time<Real>` from the clock, from a
test strategy, or from an `Instant` a renderer sent over a channel
(`crates/bevy_time/src/lib.rs:114-195`).

## 3. Points

### Point 1. The sub-app boundary has one complete client

**Problem.** `ExtractPlugin<L>` is generic and covers entity sync and
extraction. Everything else a rendering sub-app needs lives in `bevy_render`
and names `RenderApp`:

| Need | In `bevy_render` | In `bevy_vulkan` |
| --- | --- | --- |
| Set the update schedule, which `ExtractPlugin` leaves unset | `crates/bevy_render/src/lib.rs:464` | copied, `crates/bevy_vulkan/src/lib.rs:172-173` |
| Mark windows for sync, with a second pass for windows spawned before the plugin | `crates/bevy_render/src/view/window/mod.rs:36-52` | copied with the same comment, `crates/bevy_vulkan/src/lib.rs:240-259` |
| Run `First` in the sub-world, which `SubApp::default` relies on to rotate that world's message buffers (`crates/bevy_app/src/sub_app.rs:91-101`) | `crates/bevy_render/src/lib.rs:292` | missing: the update schedule is `VulkanRender` alone |
| Render frame N on another thread while frame N+1 simulates | `crates/bevy_render/src/pipelined_rendering.rs:142-240` | missing |
| Send the frame's `Instant` to `time_system` | `crates/bevy_render/src/lib.rs:427-437`, `:525` | missing; `bevy_vulkan` has no `bevy_time` dependency |

Pipelining shows the coupling best. The file uses only public API of
`bevy_app`, `bevy_ecs` and `bevy_tasks` (`pipelined_rendering.rs:1-15`); the
one renderer-specific name is `RenderApp` (`:15`, `:145`, `:166`, `:202`). It
works by registering an empty second sub-app whose extract function is the
hand-over (`:150-152`) and by taking the real sub-app out of the `App` in
`cleanup` (`:165-167`). Another renderer can't reuse it without depending on
`bevy_render`.

Two smaller facts about the boundary itself:

- `ExtractPlugin::new` takes five positional arguments, two of them
  `InternedSystemSet` (`extract_plugin.rs:34-40`). Swapping them compiles. The
  schedule label must be the label of the schedule that `base_schedule`
  returns, and nothing checks it (`:69-80`): a mismatch adds the two systems to
  a schedule that never runs.
- Sub-apps are kept in a `HashMap` and updated in its iteration order
  (`sub_app.rs:566`, `:580`). Verified: six sub-apps inserted as 0 to 5 were
  extracted in the order 5, 0, 2, 1, 3, 4.

**Cost today.** The Vulkan backend renders on the main thread inside
`App::update` (`sub_app.rs:580-585`), so simulation waits for record, submit
and present. The window-sync workaround exists twice and must be kept alike by
hand. A message type added to the Vulkan sub-app would not have its buffers
rotated, because `First` never runs there. Verified on a plain `SubApp`: with
an update schedule of its own, 100 updates left 100 messages in the buffers;
with `First`, 1. The Vulkan sub-app registers no message type today. If both
renderers ever share an app, which `crates/bevy_vulkan/src/lib.rs:9-10` forbids
today, their extraction order is unspecified. Upstream needed two large changes
to let a second client exist at all (`#24423`, `#22852`); the pieces in the
table stayed behind.

**Instead.** Keep it in fork-only files in `bevy_vulkan`:

1. Now: add a test that a message added to the Vulkan sub-app is gone after two
   updates. By the result above it should fail today; I did not run it against
   `VulkanApp`. Then make the sub-app's update schedule a small schedule that
   runs `First` and then `VulkanRender`, as `RenderScheduleOrder` does.
2. Now: correct the comments on `VulkanPlugin`
   (`crates/bevy_vulkan/src/lib.rs:135`, `examples/triangle.rs:47`). They say to
   add the plugin after `WinitPlugin`, but the display handle is read in
   `finish` (`lib.rs:203`), which runs after every `build`. Read, not run: no
   display here.
3. Later, when the backend draws real scenes: a generic
   `PipelinedSubAppPlugin<L: AppLabel>` in a new file, modeled on
   `pipelined_rendering.rs`, with the label as the only parameter. Start with
   tests on a sub-app that has no GPU work: update count per frame, the
   sub-app returns on exit, a panic on the worker thread becomes
   `AppExit::error()`.
4. Later, with step 3: send `Instant::now()` after present through
   `bevy_time::create_time_channels`. Note that `time_system` warns each frame
   once a receiver exists and nothing arrives
   (`crates/bevy_time/src/lib.rs:170-173`), and that upstream's sender panics
   when the channel is full (`crates/bevy_render/src/lib.rs:529`); use
   `try_send` and drop on full.

**Size, risk, API.** Steps 1 and 2: about 40 lines and one test, low risk.
Step 3: about 220 lines plus 150 of tests, one crate, no upstream file. Its
risk is medium: surfaces are created from window handles whose valid threads
differ by platform (`crates/bevy_window/src/raw_handle.rs:76-82`), and
upstream's version needed a shutdown deadlock fix this year (`#25722`). No
public API of Bevy changes; `bevy_vulkan` gains one plugin.

**Merges.** None of these touch upstream files. A copy of the pipelining
mechanism has to follow upstream by hand: `pipelined_rendering.rs` changed 5
times in 12 months, `view/window/mod.rs` 22 times.

**Recommendation.** Do steps 1 and 2. Do steps 3 and 4 later; a triangle gains
nothing from pipelining. Sure of the diagnosis; less sure when step 3 pays
off, which the `vulkan` review can judge better.

### Point 2. The plugin lifecycle is a protocol that nothing enforces

**Problem, part one: `build` runs at once, so plugin order has meaning.** A
plugin that needs something from another probes for it during `build` and
does nothing if it is absent:

- `ExtractResourcePlugin` logs once and skips
  (`crates/bevy_extract/src/extract_resource.rs:50-57`).
- `PipelinedRenderingPlugin` "will do nothing" if added before `RenderPlugin`
  (`crates/bevy_render/src/pipelined_rendering.rs:112-113`, `:145-147`).
- `get_sub_app(RenderApp)` or `get_sub_app_mut(RenderApp)` appears 109 times
  in 86 files under `crates/`.
- What an earlier plugin already spawned has to be picked up by a second pass
  (`crates/bevy_render/src/view/window/mod.rs:46-52`,
  `crates/bevy_vulkan/src/lib.rs:246-258`).
- A missing plugin can surface frames later as a panic: `RenderPlugin` without
  `TimePlugin` fills a channel of two and then panics
  (`crates/bevy_render/src/lib.rs:527-534`).

**Part two: `finish` and `cleanup` are public and unguarded**
(`crates/bevy_app/src/app.rs:261-297`), and each runner drives them its own
way:

| Runner | What it does | Where |
| --- | --- | --- |
| default `run_once` | waits while `Adding`, then always calls both | `app.rs:1516-1522` |
| `ScheduleRunnerPlugin` | skips only if `Cleaned`, else calls both | `crates/bevy_app/src/schedule_runner.rs:77-85` |
| winit | calls both only from `Ready`; updates only when `Cleaned` | `crates/bevy_winit/src/state.rs:155-164`, `:790`, `:939-943` |

`App::update` checks none of this (`app.rs:158-164`). Verified:

- After a manual `finish` and `cleanup`, `App::run` with the default runner
  calls every plugin's `finish` and `cleanup` a second time.
- After a manual `finish`, `ScheduleRunnerPlugin` calls `finish` again.
- Two `App::update` calls with no `finish` run the schedules; `finish` is
  never called and the state stays `Ready`.

A related trap: `SubApp::add_plugins` runs the plugin against a temporary
empty `App` (`crates/bevy_app/src/sub_app.rs:120-130`, `:401`). A runner or
sub-app the plugin sets there is dropped without notice.

**Cost today.** Upstream fixed a crash of exactly this kind and left a
regression test: a sync plugin built when no render world exists
(`crates/bevy_extract/src/sync_component.rs:100-110`). Every test that drives
an `App` by hand must remember the protocol. The fork's tests call `finish`
but not `cleanup` (`crates/bevy_vulkan/src/lib.rs:295`, `:305`, `:317`,
`:328`). That is harmless today, since `PipelinedRenderingPlugin` is the only
plugin in the workspace with a `cleanup`; a pipelined Vulkan plugin would do
its hand-over there, and these tests would skip it. The stale ordering comment
in point 1, step 2 is the same confusion.

**Instead.** In fork-only files:

1. One helper in `crates/bevy_vulkan/src/test_support.rs` that does what a
   runner does, once: tick the task pools while the state is `Adding`, then
   `finish`, then `cleanup`. Use it in the four tests above in place of
   `app.finish()`. The tick function is in `bevy_tasks`, which would become a
   dev-dependency.
2. A rule for fork plugins: wiring that depends on another plugin goes in
   `finish`, where every `build` has run; never rely on the order of
   `add_plugins`.

The upstream fix would be to make `finish` and `cleanup` do nothing once the
state has passed them, about ten lines in `app.rs` and `sub_app.rs`. I would
not carry that in the fork: it changes behavior, and those two files changed
15 and 10 times in 12 months.

**Size, risk, API.** About 20 lines and four edited tests in one fork-only
crate. Low risk. No public API or behavior changes.

**Merges.** No effect.

**Recommendation.** Do the helper and the rule. Leave upstream's files. Sure.

### Point 3. An `App` is not self-contained

**Problem.** Tests and tools build many `App` values in one process, but
these parts are per process, and the first writer wins:

- The three task pools are `OnceLock` statics
  (`crates/bevy_tasks/src/usages.rs:7`), filled with `get_or_init`
  (`crates/bevy_app/src/task_pool_plugin.rs:177`, `:207`, `:237`). Verified:
  after one `App` with default options, apps that asked for 3 and for 12
  threads both got the first app's pools.
- All three pools share one thread-local executor for local tasks
  (`crates/bevy_tasks/src/task_pool.rs:141`); `spawn_local(&self)` ignores
  `self` (`:584`), and the tick function ticks that same executor through
  three names (`usages.rs:86-106`). It is ticked only on pool threads
  (`task_pool.rs:192-204`) and on the main thread. Verified: a task given to
  `spawn_local` on any other thread did not run in 50 updates, with no error.
- The Ctrl+C flag is a static that is never reset, and its handler list only
  grows (`crates/bevy_app/src/terminal_ctrl_c_handler.rs:13`, `:16`).
- The logger and the tracing subscriber are set once; a second `LogPlugin`
  logs an error (`crates/bevy_log/src/lib.rs:401-417`) and, with the `trace`
  feature, wraps the panic hook once more (`:307-317`).
- `WinitPlugin::build` creates the OS event loop and panics if that fails
  (`crates/bevy_winit/src/lib.rs:137-139`), as I expect it does without a
  display; not run. Windows live in a thread-local (`lib.rs:55-59`).

**Cost today.** Pool sizing can't be tested through the plugin: the only pure
part is `get_number_of_threads` (`task_pool_plugin.rs:73-91`), and the file's
single test doesn't cover it (`:260-297`). Which options a test gets depends
on which test ran first in the process. A test that adds `WinitPlugin` needs
a display, so the path from an OS window to a renderer's surface has no
headless test; `bevy_vulkan` uses `bevy_winit` only in its example
(`crates/bevy_vulkan/examples/triangle.rs:24`).

**Instead.** Nothing in upstream's files. For fork code:

1. Never call `spawn_local` off the main thread.
2. Don't assert on thread counts or thread callbacks of the global pools in
   tests.
3. If the Vulkan backend ever needs threads of its own, for example for
   pipeline compilation, build a `TaskPool` with `TaskPoolBuilder`
   (`task_pool.rs:27-117`) and keep it in a resource of the sub-app, instead of
   reconfiguring the three globals.

**Size, risk, API.** A few lines in the fork's contributor notes. None.

**Merges.** No effect. Upstream plans to replace the windows thread-local
(`crates/bevy_winit/src/lib.rs:56-57`), so that part will move on its own.

**Recommendation.** Leave the code; write the three rules down. Sure of the
facts.

### Point 4. Two `TaskPool` contracts under one name

**Problem.** `bevy_tasks` selects one of two files by feature and target
(`crates/bevy_tasks/src/lib.rs:99-111`), and their public surfaces differ:

| | Multi-threaded | Single-threaded |
| --- | --- | --- |
| `scope` closure gets | `&Scope` (`task_pool.rs:315`) | `&mut Scope` (`single_threaded_task_pool.rs:113`) |
| `spawn` requires | `Send` (`task_pool.rs:562`) | `MaybeSend`, which with `std` is every type (`single_threaded_task_pool.rs:190`, `:329`) |
| `spawn` returns | at once | after running all ready tasks, with `std` off the web (`:203`) |
| `ThreadExecutor` | pinned to its thread (`crates/bevy_tasks/src/thread_executor.rs:44`) | empty stand-in, new on each call (`:36`, `:88`) |
| builder options | used | ignored (`:50-73`) |

Next to these, `task_scope` is a third way to run work in parallel, added in
December (`#26229`). It names `ComputeTaskPool` in its signature
(`crates/bevy_tasks/src/task_scope.rs:257`), its idle workers spin while the
queue is open (`:190-196`), and the file has no unit test; its two users are
in `bevy_transform` (`crates/bevy_transform/src/systems.rs:467`, `:605`).

**Cost today.** Code that compiles and behaves one way on native can fail to
compile or behave differently on the web. Inside a `task_scope`, uneven work
keeps the other cores busy with waiting. I did not measure this.

**Instead.** Upstream's to solve; the vendored executor already carries a note
about a replacement (`crates/bevy_tasks/src/edge_executor.rs:14`). The Vulkan
crates use neither `task_scope` nor `bevy_tasks` directly.

**Size, risk, API, merges.** Nothing to change.

**Recommendation.** Leave it. Fairly sure.

### Point 5. The winit pacing logic can't be tested without a window

**Problem.** Whether the app updates in an event loop iteration depends on
about ten fields of `WinitAppRunnerState`
(`crates/bevy_winit/src/state.rs:53-101`). `redraw_requested`
(`state.rs:526-759`) mixes that decision with running the update, reading
messages, setting winit's control flow and per-platform branches. The one
pure piece, `should_update` (`:761-783`), has no test. The file's four tests
(`:1020-1287`) cover two helpers, and their message assertions check what the
test's own system wrote (`:1148-1171`); since `#25829` the typed messages come
from `send_typed_window_events` in `bevy_window`.

Two more things in the same loop:

- A `SystemState` is built on each resume, each window-added event and each
  loop iteration (`state.rs:186`, `:199`, `:472`, `:530`), and a new query on
  each window event (`:443`), though one for the same components is already
  cached (`:88-98`).
- `Window` is written both by the app and by winit; a full `CachedWindow`
  clone tells the two apart (`crates/bevy_winit/src/system.rs:302`,
  `state.rs:443-448`).

**Cost today.** `state.rs` changed 14 times in 12 months. Several were pacing
fixes that only show with a real window: `#24989`, `#24959`, `#23885`,
`#23838`. Order between the two writers of `Window` needed `#23248` and
`#24746`. The Vulkan backend's frame pacing runs through this loop.

**Instead.** Upstream could move the decision into a pure function from flags
and settings to a plan (update or not, control flow, redraw or not) and test
it as a table. For the fork that would be a rewrite of upstream's busiest
file in this area. Test the Vulkan side by calling `App::update` on a headless
app, as `crates/bevy_vulkan/src/lib.rs:285-289` already does.

**Size, risk, API.** Nothing to change.

**Merges.** `bevy_winit` had 55 commits in 12 months and `bevy_window` 24, and
upstream is moving code between them (`#25829`, `#25890`, `#25658`, `#25961`,
`#25647`). Any fork edit here would conflict soon.

**Recommendation.** Leave it. Sure.

## 4. Looked at and fine

- **`bevy_app` core.** `#![forbid(unsafe_code)]`, `no_std`
  (`crates/bevy_app/src/lib.rs:10`, `:15`). `AppExit::Error` holds a
  `NonZero<u8>`, so an error with code 0 can't be built (`app.rs:1550-1557`).
  Building a plugin reserves its place first, so nested plugins keep insertion
  order, and a panic in `build` leaves the counters right (`app.rs:535-565`).
- **`MainScheduleOrder`.** A plain list of labels in a resource; other crates
  insert theirs by name (`main_schedule.rs:236-284`). Simple, and easy to
  inspect in a test.
- **`bevy_extract`.** Generic over `AppLabel`, no dependency on `bevy_render`,
  and its tests run two sub-apps without a GPU
  (`extract_plugin.rs:218`, `:393`). This is what lets `bevy_vulkan` exist
  beside `bevy_render`. Its long `unsafe` block only forwards to the `&T`
  query implementation (`crates/bevy_extract/src/sync_world.rs:277-281`), so
  it follows `bevy_ecs` mechanically.
- **`bevy_time`.** `#![forbid(unsafe_code)]`; one generic `Time<T>` with three
  contexts; `TimeUpdateStrategy` makes time deterministic in tests
  (`crates/bevy_time/src/lib.rs:114-131`); 40 unit tests, none of which needs a
  window or GPU.
- **`TaskPool::scope`.** The lifetime transmutes rest on one invariant stated
  on the spot (`crates/bevy_tasks/src/task_pool.rs:375-381`) and upheld by
  `Scope`'s `Drop`, which cancels what is left (`:693-704`).
- **`RawHandleWrapper`.** Keeps the window alive for frames in flight
  (`crates/bevy_window/src/raw_handle.rs:53-57`), and the thread-sensitive
  accessor is `unsafe` with the reason given (`:76-82`, `:122-127`).
- **`DisplayHandleResource`.** Gives a renderer the display without a
  dependency on winit (`raw_handle.rs:168-173`); the Vulkan plugin uses it.
- **`bevy_platform`.** Thin shims; resolving feature aliases in the defining
  crate (`crates/bevy_platform/src/cfg.rs:44-52`) avoids feature mismatches
  between crates.
- **`bevy_diagnostic`.** Measurements go through a deferred buffer, so systems
  that record them stay parallel
  (`crates/bevy_diagnostic/src/diagnostic.rs:348-378`).
- **`bevy_app` as a shelf.** It also holds hierarchy propagation, a parent
  check and two system sets for scenes and gizmos
  (`crates/bevy_app/src/propagate.rs`, `hierarchy.rs`,
  `main_schedule.rs:202`, `:498`), because it is the lowest crate with
  `Plugin`. Seven of its commits in 12 months were for `propagate.rs`. Not
  ideal, but moving them is upstream's call and gains the fork nothing.

## 5. Not checked

- Anything on the web, Android, iOS or macOS; no window or GPU was available,
  so nothing in `bevy_winit` was run.
- `crates/bevy_tasks/src/edge_executor.rs` (vendored) and the parallel
  iterators in `iter/` and `slice.rs`.
- The internals of `AlignedVec`
  (`crates/bevy_platform/src/collections/aligned_vec.rs`, 45 lines that mention
  `unsafe`)
  and whether Miri runs on it; the `hash_map` and `hash_set` wrappers.
- `bevy_winit`'s accessibility, cursor and converter modules; `bevy_window`'s
  `display_target.rs`, `monitor.rs` and most of `window.rs`.
- Timers, stopwatches and delayed commands in `bevy_time`; `hotpatch.rs` and
  most of `plugin_group.rs` in `bevy_app`; the system-information plugin in
  `bevy_diagnostic`.
- Whether CI builds and tests the single-threaded task pool.
- Performance: the costs named in points 4 and 5 were read from the code, not
  measured.
- The repository's own `cargo fmt`, clippy and tests were not run, since no
  file of the code changed.

Notes for the coordinator: `docs/fork-divergence/`, which the brief refers
to, does not exist on `main`. I found no text addressed to an agent in these
crates.
