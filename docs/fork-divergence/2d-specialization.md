# Specialization of 2D meshes and wireframes

**Files:** `wireframe2d.rs` in `crates/bevy_sprite_render/src/mesh2d/`

## What differs, and why

- **The lists of 2D wireframes to specialize again** are emptied in each frame.
  In upstream, `check_wireframe_entities_needing_specialization` only appends to them, since #22966 dropped the line that cleared the list it had then.
  So each entity whose `Mesh2d` or wireframe ever changed is specialized and queued again in every frame, and the lists grow with each change.
  The system for 3D wireframes clears its lists, and so does this one now.

## In a merge

Keep this side, unless upstream fixed the same bug. Then take upstream's.
The fix is needed by `wireframes_of_2d_meshes_follow_their_entities` in `crates/bevy_render_noop_tests/tests/specialize_queue/`.
Without it, the test fails with "frames without a change leave … marked".

## Goes away when

Upstream fixes the bug.
