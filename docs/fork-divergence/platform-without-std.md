# `Once` and `OnceLock` without `std`

**Files:** `crates/bevy_platform/src/sync/once.rs`.

## What differs, and why

The replacements that `bevy_platform::sync` has for builds without `std` treat a panic in the closure like the standard library:

- **`OnceLock`** stays empty, and the next caller can initialize it. In upstream, `get_or_init` and `set` panic forever after, since `spin::Once` is poisoned for good. A `spin::Mutex` now keeps other threads out while the closure runs.
- **`Once::call_once_force`** runs its closure after an earlier one panicked, and `OnceState::is_poisoned` returns `true` then. In upstream it panics, and `is_poisoned` always returns `false`.

`Once::call_once` still panics after an earlier closure did, as in the standard library.

The tests in `crates/bevy_platform/tests/sync/` are new.
With the `std` feature they check the standard library itself, so that both have to do the same.

## In a merge

- Keep this side, unless upstream fixed the same bugs. Then take upstream's.
- If upstream changes `once.rs`, run `cargo test -p bevy_platform --no-default-features`. CI doesn't notice if the fixes are lost, since it tests only with `std`.

## Goes away when

Upstream fixes the two bugs. The tests stay.
