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
- **A 2D mesh whose new material isn't ready** leaves its bin until the material is, as a 3D mesh does.
  In upstream, `queue_material2d_meshes` takes a changed mesh out of its bin only when it queues the mesh again, so a mesh that waits for a texture stays where its old material put it.
  The draw of that bin's batch looks up the material of one of the batch's meshes. If that is the waiting one, it finds none and draws nothing, so the ready meshes of the batch vanish with it.
  If it is another one, the waiting mesh is drawn with the old material.
  Here the system takes every changed mesh out of its bin first, and queues it again once it has a pipeline.

## In a merge

Keep this side, unless upstream fixed the same bug. Then take upstream's.
The tests that need the fixes are in `crates/bevy_render_noop_tests/tests/specialize_queue/`.
Without the first, `the_2d_pass_follows_its_entities` fails in the step "is shown again".
Without the second, it and `wireframes_of_2d_meshes_follow_their_entities` fail with "frames without a change leave … marked".
Without the third, `a_2d_mesh_is_drawn_while_another_of_its_batch_waits_for_its_material` counts no draw or two where one is due.

## Goes away when

Upstream fixes the three bugs.
