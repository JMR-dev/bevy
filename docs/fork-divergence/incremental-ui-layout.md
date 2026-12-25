# Incremental UI layout

**Files:** in `crates/bevy_ui/src/layout/`, `update_uinode_geometry_recursive` and `sync_font_size_to_em_size` in `mod.rs`, `update_clipping` in `clipping.rs` and `UiLayoutTree` in `layout_tree.rs`.
In `crates/bevy_ui/src/ui_transform.rs`, `UiGlobalTransform::try_inverse` and the declaration of `tests`.

New files that belong to this: `crates/bevy_ui/tests/incremental_layout.rs`, the folder `crates/bevy_ui/tests/incremental_layout/`, and `crates/bevy_ui/src/ui_transform/tests.rs`.

## What differs, and why

The tests are new.
They lay out random trees twice, incrementally and from scratch, and compare the results.
They and their review found the bugs below.
`known_differences.rs` holds what else they found and what isn't fixed, each as a test that passes for as long as it is there.

### Descendants of a node that left a ghost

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

### Nodes that are out of flow and not displayed

`UiLayoutTree::compute_hidden_layout` writes an empty rounded layout for a node that isn't displayed, and then calls taffy's function of the same name.
Upstream calls taffy's function directly.

Taffy's `round_layout` gets to a node that is out of flow only through its containing block's list of such nodes, and a node that isn't displayed is in no such list.
In upstream, a node with `PositionType::Absolute` therefore keeps its rounded layout, and its size, when it or a node above it gets `Display::None`.
A node that starts out like that has no rounded layout at all, so that its `ComputedNode` is never written, and it can stay without a place when it is displayed later.
Taffy's own tree writes the layout at the same point.

### The font size of an entity that gets its `Node`

`sync_font_size_to_em_size` also resolves an entity's `TextFont` into its `EmSize` when the entity gets its `Node`.
Upstream only does when the font, the render target or the `RemSize` changes, and only looks at entities with a `Node`.
An entity that keeps its `TextFont` while its `Node` is removed misses such a change.
With a font size in `Rem` or a viewport unit, and its `Node` back, it then keeps the `EmSize` of the old viewport or root font size.

### `UiGlobalTransform::try_inverse`

It computes the inverse only if there is one.
Upstream computes it first and then decides whether to return it.
With glam's assertions on, as with the feature `debug_glam_assert`, glam panics on that for a node that is scaled to nothing, and clipping asks for the inverse of every node that clips.

## In a merge

- Keep `moved` in `mod.rs`, and `transform.is_changed()` and `clip_changed` in `clipping.rs`, unless upstream updates the descendants too.
  Without one of them, a test of a node moved out of a ghost fails in `tests/incremental_layout/found.rs`.
- Keep `UiLayoutTree::compute_hidden_layout` and its two calls in `layout_tree.rs`, unless upstream writes the rounded layout too.
  Without one of the calls, a test of a node that is out of flow fails in `found.rs`.
- Keep `node.is_added()` in `sync_font_size_to_em_size`.
  Without it, the test of a node that is one again fails in `found.rs`.
- Keep `then(|| ..)` in `try_inverse`.
  `cargo test -p bevy_ui --lib --features bevy_math/debug_glam_assert` fails without it, and passes otherwise.
- The tests only use public API, so upstream's changes to layout shouldn't touch them.
  If a run fails after a merge, upstream's change is the first suspect. The failure names a seed and the fewest edits that show it.
- If a test in `known_differences.rs` fails, upstream has fixed that difference. The test says what the runs no longer have to avoid.
- If upstream adds a component that layout reads, add it to the tree and its edits, in `tree.rs`, `random.rs` and `world.rs` of the tests' folder.

## Goes away when

Upstream fixes the bugs. The tests stay.
