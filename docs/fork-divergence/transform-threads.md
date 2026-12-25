# Threads in transform propagation

**Files:** `Cargo.toml`, `src/systems.rs` and `src/bitset_storage.rs` in `crates/bevy_transform`

## What differs

The types that hold the state of `propagate_transforms` are thread-safe with the feature `std`.
Upstream makes them so only with the crate's own `multi_threaded`.
That feature now turns on `std`, which it needs.

## Why

Cargo turns features on for each crate separately.
With `bevy_tasks/multi_threaded` but without `bevy_transform/multi_threaded`, the crate didn't compile, since `bevy_tasks` then demands that the state is `Sync`.
`cargo test -p bevy_remote` builds exactly that.

A build with `std` and without threads pays for it with atomic operations on the marks, which it wouldn't need.

## In a merge

Keep `std` as the condition for `PropagationSources`, `Chunk` and the functions that use them.
The loops with `par_iter_mut` still depend on `multi_threaded`, as they do upstream.
`threads_can_share_the_state` doesn't compile if the state isn't `Sync`.

## Goes away when

Upstream makes the state `Sync` whenever `bevy_tasks` needs it.
