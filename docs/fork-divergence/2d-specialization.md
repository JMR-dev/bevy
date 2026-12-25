# Specialization of 2D meshes and wireframes

**Files:** `material.rs` and `wireframe2d.rs` in `crates/bevy_sprite_render/src/mesh2d/`

## What differs, and why

- **A 2D mesh that changes while none is drawn** gets a new pipeline.
  In upstream, `specialize_material2d_meshes` returns at once if no visible entity has a 2D material, before it forgets the pipelines of the entities that changed.
  So a mesh that is hidden, gets another mesh or material, and is shown again keeps its old pipeline, if no other 2D mesh was visible meanwhile.
  It is then drawn with the blending of its old material, or with a vertex layout that its new mesh doesn't have.
  A view that changes meanwhile keeps its pipelines in the same way, for example those of another sample count.
  Here the system forgets those pipelines first, and then leaves out only the specializing.
  Upstream's #25253 fixed the same early return in `queue_material2d_meshes`.
- **The lists of 2D wireframes to specialize again** are emptied in each frame.
  In upstream, `check_wireframe_entities_needing_specialization` only appends to them, since #22966 dropped the line that cleared the list it had then.
  So each entity whose `Mesh2d` or wireframe ever changed is specialized and queued again in every frame, and the lists grow with each change.
  The system for 3D wireframes clears its lists, and so does this one now.

## In a merge

Keep this side, unless upstream fixed the same bug. Then take upstream's.
Both fixes are needed by `the_2d_pass_follows_its_entities` and `wireframes_of_2d_meshes_follow_their_entities` in `crates/bevy_render_noop_tests/tests/specialize_queue/`.
Without the first, the 2D pass fails in the step "is shown again". Without the second, both fail with "frames without a change leave … marked".

## Goes away when

Upstream fixes both bugs.
