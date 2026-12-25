# Incremental UI layout

**Files:** `update_uinode_geometry_recursive` in `crates/bevy_ui/src/layout/mod.rs` and `update_clipping` in `crates/bevy_ui/src/layout/clipping.rs`.

New files that belong to this: `crates/bevy_ui/tests/incremental_layout.rs` and the folder `crates/bevy_ui/tests/incremental_layout/`.

## What differs, and why

Both walks update a node's children if the node's `UiGlobalTransform` has changed.
`update_clipping` also does if the node inherits another clip than before.
Upstream only does if the node's layout or its own inputs have changed.

A node can move, or come under another clip, with neither.
A `GhostNode`'s children count as its parent's.
So when a node moves from a ghost to the ghost's parent, that parent has the same children as before, and only the node itself is seen to have changed.
If the ghost has a `UiTransform`, the node moves.
In upstream its descendants then stay where they were, and keep clip rects that are relative to the node's old place.
If the ghost has `OverrideClip`, the node is clipped from then on, and in upstream its descendants are not.
The other way, from the parent into the ghost, the ghost's children change, and upstream updates all below it.

The tests are new.
They lay out random trees twice, incrementally and from scratch, and compare the results.
They found this bug.
`known_differences.rs` holds what else they found and what isn't fixed, each as a test that passes for as long as it is there.

## In a merge

- Keep `moved` in `mod.rs`, and `transform.is_changed()` and `clip_changed` in `clipping.rs`, unless upstream updates the descendants too.
  Without one of them, a test of a node moved out of a ghost fails in `tests/incremental_layout/found.rs`.
- The tests only use public API, so upstream's changes to layout shouldn't touch them.
  If a run fails after a merge, upstream's change is the first suspect. The failure names a seed and the fewest edits that show it.
- If a test in `known_differences.rs` fails, upstream has fixed that difference. The test says what the runs no longer have to avoid.
- If upstream adds a component that layout reads, add it to the tree and its edits, in `tree.rs`, `random.rs` and `world.rs` of the tests' folder.

## Goes away when

Upstream fixes the bug. The tests stay.
