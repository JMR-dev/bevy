# Architecture review: ecs

Area: `bevy_ecs`, `bevy_ptr`, `bevy_state`, on `main` at `edc0cc33c`. Paths without a crate name are under `crates/bevy_ecs/src/`. "Last 12 months" means upstream commits since 2025-12-25.

## 1. Summary

- Upstream's code: the fork has no commit of its own here, upstream made 373 in the last 12 months, and fork crates use only the safe prelude.
- Layered and tested well: 1,067 unit tests in 0.3 s, Miri and seven fuzz targets in CI, unsafe trait contracts implemented by hand in only three other crates.
- Weak spots are hand-written copies: entity move (4 places), entity access types (7), entity collections (8,868 lines), state transition rule (13 places). 5 of the 14 commits titled as soundness fixes in two years were in such copies.
- Do: tests and a Miri run for `bevy_ptr` (3.2). Optional: a test of entity location bookkeeping (3.1). Later: the computed-state divergence I measured (3.4).
- Leave the rest: `bevy_ecs` gets about one upstream commit a day, so refactoring it has a lasting merge cost.

## 2. How it is built now

- **World** (`world/mod.rs:97`) owns `Entities` (index to generation and `Option<EntityLocation>`, `entity/mod.rs:903`), a concurrent `EntityAllocator` (`entity/mod.rs:782`), `Components` (`component/info.rs:424`), `Archetypes` (`archetype.rs:789`), `Storages` (`storage/mod.rs:43`), `Bundles`, `Observers` and one command queue. An id is first allocated, then spawned (`entity/mod.rs:60-74`).
- **Storage.** A `Table` is a set of columns plus a `Vec<Entity>` (`storage/table/mod.rs:210`). A `Column` (`storage/table/column.rs:27`) is type-erased data with two tick arrays and stores neither length nor capacity. The table holds both, and says so in one safety note (`storage/table/mod.rs:206-209`). Sparse components live in `ComponentSparseSet` (`storage/sparse_set.rs:156`). An `EntityLocation` (`entity/mod.rs:1290`) is archetype id and row plus table id and row.
- **Structural changes** go through `BundleInserter` (`bundle/insert.rs:22`), `BundleRemover` (`bundle/remove.rs:21`), `BundleSpawner` (`bundle/spawner.rs:17`) and despawn (`world/entity_access/world_mut.rs:1746`). Each moves rows, then calls component hooks and lifecycle observers with a `DeferredWorld` (`world/deferred_world.rs:31`), a handle that may change data but not structure. Commands that this user code queues run at the next `flush`.
- **Access.** Unsafe access goes through `UnsafeWorldCell` (`world/unsafe_world_cell.rs:86`) and `UnsafeEntityCell` (`:792`). The safe views are `EntityRef`, `EntityMut`, `EntityWorldMut` and four filtered variants (`world/entity_access/`).
- **Queries.** `WorldQuery` (`query/world_query.rs:44`) with `QueryData` (`query/fetch.rs:325`) or `QueryFilter` (`query/filter.rs:84`) declares its access as a `FilteredAccess` (`query/access.rs:586`) and fetches per table or archetype. `QueryState` (`query/state.rs:85`) caches the matching archetypes. `Query` (`system/query.rs:488`) is the borrowed view.
- **Systems.** `System` (`system/system.rs:45`) returns a `SystemAccess` from `initialize`: none, a shared set, or exclusive (`system/access.rs:10`). `FunctionSystem` (`system/function_system.rs:495`) builds its arguments through `SystemParam` (`system/system_param.rs:266`), where `init_access` declares what `get_param` will touch.
- **Schedules.** A `Schedule` (`schedule/schedule.rs:413`) is an editable `ScheduleGraph` (`:787`) and a built `SystemSchedule` (`schedule/executor/mod.rs:73`). It is built at the first `run` (`schedule/schedule.rs:596`, `:637`). The `MultiThreadedExecutor` (`schedule/executor/multi_threaded.rs:86`) starts a system when its precomputed conflict set is disjoint from the running ones (`:531`).
- **Commands** (`system/commands/mod.rs:106`) push type-erased values into a `CommandQueue` (`world/command_queue.rs:42`). Each entity command calls the matching `EntityWorldMut` method (`system/commands/entity_command.rs:163`), so there is one implementation.
- **Events.** An observer is an entity with an `Observer` component (`observer/distributed_storage.rs:207`), run by a `Trigger` implementation (`event/trigger.rs:25`). Buffered `Messages` (`message/messages.rs:96`) are a separate mechanism.
- **Resources** are components on one entity each, marked with `IsResource` (`resource.rs:87`, `:124`) and found through a `ResourceEntities` cache (`resource.rs:91`).
- **Change detection.** Every component has two 32-bit `Tick`s (`change_detection/tick.rs:23`). A full scan clamps old ticks from time to time (`world/mod.rs:3420`).
- **`bevy_ptr`** is one file with four lifetimed, type-erased pointer types (`crates/bevy_ptr/src/lib.rs:291`, `:307`, `:329`, `:353`).
- **`bevy_state`.** `State<S>` and `NextState<S>` are resources (`crates/bevy_state/src/state/resources.rs:58`, `:181`). The `StateTransition` schedule applies a transition, writes a `StateTransitionEvent<S>` message (`crates/bevy_state/src/state/transitions.rs:68`, `:138`), and three piped systems per state type run `OnExit`, `OnTransition` and `OnEnter` (`crates/bevy_state/src/state/state_set.rs:94`, `transitions.rs:243-292`).

## 3. Points

### 3.1 The entity move is written four times and keeps raw pointers across user callbacks

**Problem.** Three records must agree for every spawned entity: the location in `Entities` (`entity/mod.rs:1259`), the `(entity, table_row)` entry in its archetype (`archetype.rs:325`), and the entity list of its table (`storage/table/mod.rs:212`). Unchecked reads trust that they do (`world/unsafe_world_cell.rs:1411-1428`: "archetypes only store valid table_rows"). The steps that keep them in agreement (swap-remove from the archetype, correct the archetype row of the entity that was swapped in, move the table row, correct the table row of the entity swapped in there, in two records) are written by hand in:

- `bundle/insert.rs:197-235`, for a move within one table
- `bundle/insert.rs:236-337`, for a move to another table
- `bundle/remove.rs:230-333`
- `world/entity_access/world_mut.rs:1781-1858`, for despawn

Spawn has only the short form (`bundle/spawner.rs:108-151`).

Each copy holds raw pointers into `Archetypes` and `Bundles` (`bundle/insert.rs:25-27`, `world/entity_access/world_mut.rs:1754-1759`) while it runs hooks and observers. While that user code runs, the only thing that keeps those pointers valid is a convention: `// SAFETY: Implementers must not use this reference to make structural changes` (`world/deferred_world.rs:32`). That convention covers every method of a 936-line file and every `&World` method reachable through its `Deref` (`world/deferred_world.rs:36-43`), so the reason for the `unsafe` in `insert.rs` lives in another file.

`EntityWorldMut` adds a second copy of the location (`world/entity_access/world_mut.rs:58-62`). Every method that can run user code must end with `self.world.flush(); self.update_location();`. That pair is written 17 times, first at `world_mut.rs:1140-1141`.

**What it costs today.** All 9 upstream commits to `bundle/remove.rs` in the last 12 months also changed `bundle/insert.rs` (for example #22828, #23151, #25190, #26763, #26985). The cached location has needed three soundness fixes over time: #6464, #7387 and #16219. The move cannot be unit tested by itself, because it exists only inlined in each operation.

**What I would do instead,** if this were the fork's code:

1. A test that records today's behavior: after each structural operation, check the three records against each other.
2. One private function for the move, in a new file under `bundle/`, taking `&mut Archetypes`, `&mut Tables`, `&mut Entities`.
3. Switch `remove`, then despawn, then the two `insert` branches to it, one commit each.
4. Run `benches/benches/bevy_ecs` after each step. Upstream tunes this path for speed (#25408, #25523).
5. Run each mutating `EntityWorldMut` method inside the guard that `world_scope` already uses (`world/entity_access/world_mut.rs:1943-1949`), so that the location is refreshed in one place.

**Size and risk.** About 400 changed lines in 4 files of 1 crate. High risk: hot path, `unsafe`, performance sensitive. No change to public API or behavior.

**Merges.** Upstream commits in the last 12 months: `bundle/insert.rs` 11, `bundle/remove.rs` 9, `bundle/spawner.rs` 8, `world/entity_access/world_mut.rs` 28, `world/deferred_world.rs` 15. The refactoring would conflict about once a month, in `unsafe` code.

**Recommendation.** Leave the code. I am sure of that.

Optional, and cheap: do step 1 alone, as `crates/bevy_ecs/tests/location_invariants.rs` (new file, about 150 lines). It needs only public read API: `Archetype::entities_with_location` (`archetype.rs:485`), `Table::entities` (`storage/table/mod.rs:218`) and `Entities::get_spawned` (`entity/mod.rs:922`). It should run a fixed pseudo-random sequence of spawn, insert, remove and despawn, with table and sparse components, and with hooks and observers that queue more structural commands. It then guards the hand-kept bookkeeping against a bad merge, in the normal test run and in the Miri job. The helper that upstream's fuzz targets share checks only that tracked entities are spawned (`crates/bevy_ecs/fuzz/src/lib.rs:30-42`). No merge cost. I am moderately sure it is worth the 150 lines.

### 3.2 `bevy_ptr` has one test of its own and is outside the Miri job

**Problem.** `crates/bevy_ptr/src/lib.rs` is 1,664 lines, about 105 of them with `unsafe`. It is the pointer layer under all type-erased storage in `bevy_ecs`, and `bevy_reflect` and `bevy_reflect2` depend on it too. Its own tests are 0 unit tests, 1 integration test (`crates/bevy_ptr/tests/moving_ptr.rs`, 52 lines, added with a soundness fix) and 10 doc tests. The Miri job runs `cargo miri test -p bevy_ecs` only (`.github/workflows/ci.yml:136`). So the crate is checked only as far as `bevy_ecs` happens to call it. I found no call by name in `bevy_ecs/src` for `to_unaligned` (`lib.rs:359`, `:446`), `byte_offset` (`lib.rs:385`), `MovingPtr::assign_to` (`lib.rs:601`), `ThinSlicePtr::as_slice_unchecked` (`lib.rs:1125`) and `as_mut_slice_unchecked` (`lib.rs:1159`).

**What it costs today.** #24375 fixed a double drop in `MovingPtr::assign_to` when a destructor panics. The regression test for it is the one integration test, and CI does not run it under Miri. Upstream changed `lib.rs` 11 times in the last 12 months, and each of those changes reaches the fork without a Miri run on the crate's own tests.

**What I would do.**

1. Add `crates/bevy_ptr/tests/pointer_contracts.rs` (new file, about 200 lines): round trips between aligned and unaligned pointers, `byte_add` and `byte_offset` inside one allocation, drop counts for `OwningPtr::make`, `read` and `drop_as`, exactly one drop per field for `MovingPtr::partial_move` and `deconstruct_moving_ptr!` (also when one field's destructor panics), and `ThinSlicePtr` slices.
2. Run `cargo miri test -p bevy_ptr` in CI. I ran it here: the 1 test and 10 doc tests pass in about 3 seconds once Miri's sysroot is built, so the job gets no slower. A workflow file of the fork's own never conflicts. The alternative is one more line at `.github/workflows/ci.yml:136`.

**Size and risk.** About 200 test lines, 1 new test file and 1 new workflow file (or 1 changed line), 1 crate. No risk, no change to API or behavior.

**Merges.** None for new files. `.github/workflows/ci.yml` had 57 upstream commits in the last 12 months and already carries fork commits, so I would use a separate workflow file.

**Recommendation.** Do it. I am sure of the gap, and moderately sure of the benefit, which is early warning rather than a known open bug.

### 3.3 Accessors are copied per wrapper type, and 5 of 14 soundness fixes were in the copies

**Problem.** Two families repeat one API by hand.

- *Entity access.* Seven types delegate to one `UnsafeEntityCell`, and for reads they differ only in the access check: `EntityRef`, `EntityMut`, `EntityWorldMut`, `FilteredEntityRef`, `FilteredEntityMut`, `EntityRefExcept`, `EntityMutExcept`. Compare `world/entity_access/entity_ref.rs:128-131`, `filtered.rs:146-157` and `except.rs:73-86`. Eleven accessors are defined on all seven (`id`, `get`, `get_ref`, `contains`, `contains_id`, `contains_type_id`, `get_by_id`, `related_by_id`, `relationship_sources_by_id`, `spawned_by`, `spawn_tick`). The five files hold 226 public methods and 127 `SAFETY` comments.
- *Entity collections.* `entity/{hash_map,hash_set,index_map,index_set,unique_slice,unique_vec,unique_array,entity_set}.rs` are 8,868 lines. They wrap `hashbrown`, `indexmap` and std collections and forward their API one method at a time: 246 methods are documented as "Equivalent to" the wrapped one. Their purpose is a type-level promise that no entity occurs twice, which `iter_many_unique_mut` (`system/query.rs:1106`) turns into several `&mut` at once. 61 `unsafe impl`s assert that promise, most of them about another crate's type (`entity/entity_set.rs:190-274`). The reason for that `unsafe` is therefore the complete API of the wrapped crate, including what a later version adds.

**What it costs today.** #27007 added two readers and had to touch five wrapper files and the cell: 750 added lines in 8 files. Upstream titled 14 commits in these crates as soundness fixes in the last two years. Five of them were in one of these copies and not in the shared core: #17032 (`Clone` for `EntityMutExcept`), #21982 (`&EntityMutExcept` to `FilteredEntityMut`), #17450 (the iterator wrappers of the hash collections), #25940 (`EntityEquivalentIndexSet`, through `indexmap`'s `MutableValues`) and #26107 (`EntityEquivalentIndexMap`, 463 added lines).

**What I would do instead,** if this were the fork's code: one entity access type that is generic over an access policy (all, a borrowed `Access`, all except a bundle) and over mutability, with each accessor written once. For the collections: a small set of methods that are forwarded on purpose, in place of the wrapped type's whole API.

**Size and risk.** Several thousand lines in about 15 files, and a break of public API. 21 other crates in this repository name the entity collections alone. High risk.

**Merges.** Low churn per file (1 to 6 upstream commits each in the last 12 months, except `world_mut.rs` with 28), but the API break would reach into every merge.

**Recommendation.** Leave it. I am sure. For the fork's own crates the practical rule is: use `Entity`, `EntityRef`, `EntityMut`, `Query::get` and `Query::iter_many`, and plain maps keyed by `Entity`. That keeps fork code out of the part of the ECS where the fixes keep landing. `bevy_vulkan` already follows it.

### 3.4 `bevy_state`: one rule is written at 13 places, and two copies of the transition logic disagree

**Problem.** A transition to the same value counts only if the event allows it. That rule belongs to `StateTransitionEvent`, but the event exposes three public fields (`crates/bevy_state/src/state/transitions.rs:68-75`) and every reader combines them again: `transitions.rs:250` and `:267`, nine systems in `crates/bevy_state/src/state_scoped.rs` (`:95`, `:170`, `:242`, `:328`, `:404`, `:480`, `:569`, `:645`, `:721`) and two in `crates/bevy_state/src/state_scoped_events.rs` (`:74`, `:95`).

The logic for computed and sub states also exists twice: once for a single source state (`crates/bevy_state/src/state/state_set.rs:94-256`) and once in a macro for tuples (`:258-383`).

**What it costs today.** #23390 had to add the missing check to the state-scoped systems. #21792 introduced `ComputedStates::ALLOW_SAME_STATE_TRANSITIONS` and changed the single-source copy (`state_set.rs:122`) but not the tuple copy, which still passes `false` (`state_set.rs:290`). I measured the result with a throwaway test outside the repository: two computed states, both with the default `true` and both computing the same value before and after a change of their parent. The one with a single source ran `OnEnter` twice, the one with a tuple source once.

**What I would do instead.**

1. A failing test for the tuple case, in a new file under `crates/bevy_state/tests/`.
2. The one-line fix at `state_set.rs:290`.
3. Two methods on `StateTransitionEvent` that return the exited or entered state only when the transition counts, and use them at the 13 places.
4. One generic function for the body that the single and tuple versions share.

**Size and risk.** Steps 1 and 2: 1 changed line and about 60 test lines. All four steps: about 150 changed lines in 4 files of 1 crate. Low risk. Behavior changes for computed states with a tuple source: they would run `OnExit` and `OnEnter` again on a same-value transition, as the documented default says. Public API only grows by the two methods.

**Merges.** `state_set.rs` and `transitions.rs` had no upstream commit in the last 12 months, `state_scoped.rs` had 9, `app.rs` 4. Steps 1 and 2 will almost never conflict. Step 3 touches `state_scoped.rs` and would. A fix needs an entry in `docs/fork-divergence/`.

**Recommendation.** Do it later: steps 1 and 2 when a fork crate first uses computed states (none depends on `bevy_state` today), steps 3 and 4 not at all. I am sure of the diagnosis and less sure that the fork will ever need the fix.

### 3.5 A resource is a singleton only because hooks keep it one

**Problem.** `Resource` is now a sub-trait of `Component` (`resource.rs:87`), so the types allow states that the code has to repair at run time. A resource value inserted on a second entity is removed again, with a warning (`resource.rs:156-173`). A despawned resource entity produces a panic or a warning (`resource.rs:144-154`, `:208-210`). The lookup cache is a `SyncUnsafeCell` that hooks write through a `DeferredWorld` (`resource.rs:91`, `:175-180`). That `Res<T>` cannot alias a query depends on the entity in the cache always carrying `IsResource`, which those hooks and a required component maintain (`world/mod.rs:636-642`), while the access is declared elsewhere (`system/system_param.rs:951-953`).

**What it costs today.**

- A broad query now conflicts with resources. `Query<EntityRef>` with `ResMut<R>`, and `Query<EntityMut>` with `Res<R>`, panic when the system is initialized, unless the query adds `Without<IsResource>` (tests at `world/entity_access/mod.rs:670-741`). The error message suggests the filter (`system/system_param.rs:524-529`).
- Each `Res<T>` fetch reads the cache, the component info, the entity's meta and then the table (`world/unsafe_world_cell.rs:703-717`), where it used to be one lookup. I did not measure the cost. I infer it from the code.

**What I would do instead.** Nothing in the fork. Upstream is in the middle of this change: `resource.rs` had 10 commits in the last 12 months.

**Recommendation.** Leave it. I am sure. For fork code: never keep or despawn a resource's entity, never insert a resource type as a component, and add `Without<IsResource>` to any `EntityRef` or `EntityMut` query. No crate outside `bevy_ecs` has such a query without the filter today.

### 3.6 Every `System` wrapper forwards the trait by hand

**Problem.** `System` has 10 required methods and 2 with defaults that a wrapper has to pass on as well, `system_type` and `default_system_sets` (`system/system.rs:45-174`). Eight of its ten implementations wrap another system, and each forwards 10 to 12 of these methods by hand: `schedule/node.rs:68` and `:158`, `system/schedule_system.rs:46` and `:132`, `system/adapter_system.rs:120`, `system/builder.rs:380`, `system/combinator.rs:136` and `:489`. Three of them (`WithInputWrapper`, `WithInputFromWrapper`, `BuilderSystem`) do not forward `default_system_sets`. I did not determine whether that is intended.

**What it costs today.** #26386: a system made with a builder reported its parameter tuple as its name. #26041: `refresh_hotpatch` had to exist without its feature, because every implementation would otherwise need the same `cfg`.

**What I would do instead.** Split the trait into a small core (`initialize`, `run_unsafe`, `apply_deferred`, `queue_deferred`) and one metadata value (name, flags, ticks, default sets) that a wrapper returns from its inner system.

**Size, risk, merges.** About 500 lines in 8 files. A break for every third-party `System` implementation. `system/combinator.rs` had 12 and `system/builder.rs` 11 upstream commits in the last 12 months.

**Recommendation.** Leave it. I am sure. Fork crates should not implement `System`. Closures and functions cover what `bevy_vulkan` needs.

## 4. Looked at and fine

- **Storage** (`storage/`). The unsafe API is small, the invariant (the entity list's capacity drives every column) is stated once, and allocation failure aborts instead of leaving columns with different capacities (`storage/table/mod.rs:480-489`).
- **`SystemAccess`** (`system/access.rs:10`). Exclusivity is a variant of the access, not a second flag, so "exclusive with a shared set" cannot be expressed. `SystemParam::get_param` validates and fetches in one call (`system/system_param.rs:341`).
- **Where the unsafe contracts are implemented.** Outside `bevy_ecs`, `SystemParam` is implemented by hand for two types (`Extract` in `bevy_extract`, `Gizmos` in `bevy_gizmos`) and the query traits for three (`SubEntity` and `MainEntity` in `bevy_extract`, `AssetChanged` in `bevy_asset`). `System` is implemented only inside. A change to these contracts therefore stays local.
- **Commands.** Three API surfaces (`World`, `Commands`, `EntityCommands`), one implementation (`system/commands/entity_command.rs:163-169`).
- **Schedule build at first run.** Access conflicts, cycles and missing sets appear only when a schedule first runs (`schedule/schedule.rs:601-607`). That is inherent, because access is known only once a `World` exists. The fork already runs its `VulkanRender` schedule in a headless test (`crates/bevy_vulkan/src/lib.rs:311-322`), which is the right guard.
- **Multi-threaded executor.** Conflicts are computed when the schedule is built, and the run-time check is a few bit-set tests (`schedule/executor/multi_threaded.rs:531-566`). The limits come from the design and I did not measure them: one task and one lock round per system, and structural changes only at sync points on one thread.
- **Change ticks.** A tick older than the maximum age cannot be expressed in the type, so a periodic scan clamps them and an event lets holders outside the world do the same (`world/mod.rs:3420-3451`). That is a sound way to live with 32 bits.
- **Default query filters.** They apply only to queries built after a disabling component was registered. The module documents this (`entity_disabling.rs:81-83`).
- **Relationships.** The two-way invariant is kept by hooks, the target collection's field is private (`hierarchy.rs:153`), and the one escape hatch is marked as risky (`world/entity_access/world_mut.rs:1066`).
- **Testability.** Nothing in the three crates needs a GPU or a window. Run here with Rust 1.101.0: `bevy_ecs --lib` 1,067 passed, 0 failed, 3 ignored (they need the `debug` feature), 0.28 s after an 80 s build. `bevy_state` 31 unit and 23 doc tests passed. `bevy_ptr` 1 test and 10 doc tests passed, also under Miri. There are also 27 compile-fail cases (`crates/bevy_ecs/compile_fail/tests/ui/`).

## 5. Not checked

- Performance. I ran no benchmark. Every statement about cost is read from the code and marked as such.
- The Miri run of the whole `bevy_ecs` suite and the fuzz targets. CI has both. I ran neither.
- Line by line: the derive macros (`crates/bevy_ecs/macros`, `macro_logic`), `reflect/`, `template.rs`, `spawn.rs`, `entity/clone_entities.rs`, `entity/remote_allocator.rs`, `schedule/stepping.rs`, `query/par_iter.rs`, `batching.rs`, and the `unsafe` inside the multi-threaded executor. I read their outlines only. The same holds for `reflect.rs` and `commands.rs` in `bevy_state`.
- `no_std`, `critical-section` and targets without atomics.
- How `bevy_ecs::error` serves as the engine's error type (14 crates import it, 49 of 69 depend on `bevy_ecs`). That belongs to the `whole` review.
- `docs/fork-divergence/`, which the brief names, does not exist on `main`. Points 3.1 and 3.4 would need an entry there.
- By the brief's rule this file leaves out anything that could be a security problem. Such items, if any, are in the session's final message only.
