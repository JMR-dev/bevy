# Input and window

**Files:**

- in `crates/bevy_window/`: `src/event.rs`, `src/cursor/system_cursor.rs`, and the declaration of `tests` in `src/lib.rs`

## What differs, and why

- **Features on their own:** `bevy_window` compiles with `serialize` and without `bevy_reflect`. In upstream, it imports names of `bevy_reflect` that aren't there.
- The tests in `src/tests/` are new.

## In a merge

- Keep this side for the fixes, unless upstream fixed the same bug. Then take upstream's.
- If upstream adds a variant to `WindowEvent`, add it to `tests/events.rs`. If it adds a type with `Reflect`, add it to `tests/reflection.rs`.
- To check the result, run `cargo test -p bevy_window --all-features`.
- CI doesn't notice if the fix for the features is lost, since it builds the crates together. Run `cargo check -p bevy_window --no-default-features --features std,serialize`.

## Goes away when

Upstream fixes the bugs. The tests stay.
