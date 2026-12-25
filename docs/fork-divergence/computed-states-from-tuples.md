# Computed states with a tuple source

**File:** the implementation of `StateSet` for tuples, a macro in `crates/bevy_state/src/state/state_set.rs`

New files that belong to this: `computed_states_from_tuples.rs` and `sub_states_from_tuples.rs` in `crates/bevy_state/tests/`,
and `_release-content/migration-guides/computed_states_from_tuples.md`.

## What differs, and why

A computed state whose `SourceStates` is a tuple follows `ComputedStates::ALLOW_SAME_STATE_TRANSITIONS`, as one with a single source does.
Upstream passes `false` for tuples, whatever the constant says.

The constant is `true` by default.
If a source changes and the computed value stays the same, `OnExit` and `OnEnter` then run again for that value.
The state-scoped components, such as `DespawnOnExit`, act on that transition too, and state-scoped messages are cleared.

Upstream's #21792 introduced the constant and passed it on in the code for one source.
The copy of that code for tuples kept the `false` that #19363 had written in both.

An app that relied on it sets the constant to `false` in its computed state, as the migration guide says.
In this repository, only `Tutorial` in the example `computed_states` has a tuple source and the default.
It now replaces its text whenever `AppState` changes within the game, for example when turbo mode is switched.

Sub states with a tuple source had a similar bug, fixed in the same macro.
If two sources changed together, upstream reads only the first change, and the sub state reacts to the other in the next frame, although nothing changes then.

## In a merge

Keep this side, unless upstream passes the constant on too. Then take upstream's, and delete the migration guide.
Two tests in `tests/computed_states_from_tuples.rs` fail without it.
`tests/sub_states_from_tuples.rs` fails without the fix for sub states, where `|` in place of `||` is on purpose.

## Goes away when

Upstream fixes both bugs.
