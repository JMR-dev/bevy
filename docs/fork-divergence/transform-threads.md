# Threads in transform propagation

**Files:** in `crates/bevy_transform/`, `Cargo.toml`, `src/lib.rs`, `src/systems.rs` and `src/bitset_storage.rs`. `src/task_state.rs` is new.

## What differs

The state of `propagate_transforms` is made of thread-safe types if `bevy_tasks` runs threads.
Upstream chooses them by the crate's own feature `multi_threaded`.
That feature now turns on `std`, which it needs.

## Why

Cargo turns features on for each crate separately.
With `bevy_tasks/multi_threaded` but without `bevy_transform/multi_threaded`, the crate didn't compile, since `bevy_tasks` then demands that the state is `Sync`.
`cargo test -p bevy_remote` builds exactly that.

`src/task_state.rs` therefore asks `bevy_tasks` itself, through the alias `bevy_tasks::cfg::multi_threaded`.
The alias is always off on the web, although `bevy_tasks` demands `Sync` there too if its feature is on.
So a web build with `std` always gets the thread-safe types.
Without threads, they compile to plain instructions there.

Choosing the thread-safe types wherever `std` is on would be simpler.
But without threads it made propagation 19% slower if all of 111,000 entities changed, and 8% if one in ten did.

## Still doesn't compile

`bevy_tasks/multi_threaded` without this crate's `std`, for example `--no-default-features --features bevy-support,libm,bevy_tasks/multi_threaded`.
The list for each thread comes from `bevy_utils`, which only `std` turns on.
Upstream has the same gap.

## In a merge

- Keep the choice of types in `src/task_state.rs`. If upstream changes `Chunk` or `PropagationSources`, apply that there.
- The loops with `par_iter_mut` still depend on `multi_threaded`, as they do upstream.
- To check the result, run `cargo test -p bevy_remote` and `cargo check -p bevy_transform --target wasm32-unknown-unknown --features bevy_tasks/multi_threaded`. Neither compiles if the state isn't `Sync` where it has to be. No CI job builds either combination.

## Goes away when

Upstream makes the state `Sync` whenever `bevy_tasks` needs it.
