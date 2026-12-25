# Diagnostics

**Files:** in `crates/bevy_diagnostic/`, `Diagnostic` with `add_measurement`, `smooth`, `average`, `smoothed` and `clear_history` in `src/diagnostic.rs`, and the declaration of `tests` in `src/lib.rs`.

## What differs, and why

- **An infinite value** no longer spoils the average and the smoothed value. In upstream, the average is `-inf` from when the value leaves the history, since it isn't added to the sum but is subtracted from it, and the smoothed value stays NaN.
- **Smoothing goes on from the latest finite value**, with the time that has passed since then. If the history has none left, it starts anew with the next one. Before the first finite value, there is no smoothed value. In upstream, smoothing starts at 0 if the first value is NaN, and leaves out the time before a NaN.
- **The average leaves out values that are infinite or NaN**, and there is none if the history has no others. In upstream, each counts as 0, so 10, infinity and 10 give 6.67. Everything in the repository that reads the average handles a missing one: the overlay shows "No sample", the remote protocol sends null, and the log skips the diagnostic.
- **A smoothing factor of 0** disables smoothing for two measurements at the same time too. In upstream, the smoothed value is NaN from then on. The number of frames is measured this way, and clocks in browsers have a low resolution.
- The tests in `src/tests/` are new.

## In a merge

- Keep this side for the fixes, unless upstream fixed the same bug. Then take upstream's.
- If upstream changes how diagnostics are logged, `tests/log_plugin.rs` fails. Its two lines are written by hand, so change them by hand too.
- To check the result, run `cargo test -p bevy_diagnostic --features sysinfo_plugin,serialize`. With `--all-features`, `dynamic_linking` leaves out the module for system information.

## Goes away when

Upstream fixes the bugs. The tests stay.
