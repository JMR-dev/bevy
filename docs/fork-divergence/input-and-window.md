# Input and window

**Files:**

- in `crates/bevy_input/`: `src/keyboard.rs`, `src/button_input.rs`, `src/gamepad.rs`, `src/touch.rs`, the features of the test modules in `src/axis.rs`, `src/common_conditions.rs` and `src/touch.rs`, and the declaration of `tests` in `src/lib.rs`
- in `crates/bevy_window/`: `src/event.rs`, `src/cursor/system_cursor.rs`, and the declaration of `tests` in `src/lib.rs`

## What differs, and why

- **Lost focus** releases the keys in `ButtonInput<Key>` too. In upstream it only releases those in `ButtonInput<KeyCode>`, so a logical key can stay pressed: hold A, press Shift, release A, and `a` stays pressed even after switching windows.
- **Keys pressed after the focus came back** stay pressed. In upstream, the lost focus is handled after the keys of the same frame and releases them, although they are held. `bevy_winit` reports the lost focus one frame later, so both can meet.
- **A resting touch** has a delta of zero. In upstream, `Touch::delta` keeps the last movement until the next touch event, so `FreeCamera` goes on turning while the finger rests.
- **Setting a release threshold** of 1.0 above the threshold for presses returns the error that names both, as for other values. In upstream it calls 1.0 out of range.
- **Gamepad values that aren't numbers** are ignored. In upstream, the first one for a `GamepadAxis::Other` panics, and one for a `GamepadButton::Other` stays forever.
- **Features on their own:** `bevy_window` compiles with `serialize`, and `bevy_input` with `gamepad`, without `bevy_reflect`. In upstream, they import names that only exist with it.
- The tests in `src/tests/` of both crates are new. Three of upstream's test modules in `bevy_input` ask for the feature that they need, so that `cargo test -p bevy_input` compiles, also with a single device such as `--features mouse`.

## In a merge

- Keep this side for the fixes, unless upstream fixed the same bug. Then take upstream's.
- If upstream adds a variant to `WindowEvent`, add it to `tests/events.rs`. If it adds a type with `Reflect`, add it to `tests/reflection.rs` of its crate.
- To check the result, run `cargo test -p bevy_input -p bevy_window --all-features`.
- CI doesn't notice if the fix for the features is lost, since it builds the crates together. Run `cargo check -p bevy_window --no-default-features --features std,serialize` and `cargo check -p bevy_input --no-default-features --features libm,gamepad`. The feature `std` of `bevy_input` turns on `bevy_reflect`, so a check with it notices nothing.

## Goes away when

Upstream fixes the bugs. The tests stay.
