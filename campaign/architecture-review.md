# Architecture review

Nine sessions review one area each. Read `campaign/brief.md` first. This task is only to read and report: change no code.

## Your task

Judge how the area named in your prompt is built, on `main`. Find what makes it hard to change, to test, or to get right, and what would improve it. Look at the code itself, its tests, its history (`git log`) and how other crates use it.

Look for:

- boundaries in the wrong place: crates or modules that know too much about each other, and changes that always touch the same distant files
- the same thing done in several ways, or written several times
- states that the types allow but the code must never reach
- work done at run time that could be decided earlier, and the reverse
- parts that can't be tested without a GPU, a window or the whole engine, though their logic could be
- public API that invites mistakes
- `unsafe` code whose reasons depend on distant code
- limits on performance that come from the design

Leave out style, naming, single bugs, and ideas without a concrete benefit. Three well-founded points are worth more than ten guesses. It is a good result to say that a part is well built, and why.

This fork keeps merging changes from upstream Bevy, so every change to Bevy's own files has a lasting cost. Only `bevy_vulkan`, `bevy_vulkan_rhi` and most of `bevy_shader/src/wesl_*` exist only here. The fork sends nothing to upstream.

## Areas

| Area | What it covers |
| --- | --- |
| `ecs` | `bevy_ecs`, `bevy_ptr`, `bevy_state` |
| `app` | `bevy_app`, `bevy_tasks`, `bevy_time`, `bevy_window`, `bevy_winit`, `bevy_extract`, `bevy_platform`, `bevy_diagnostic`, `bevy_log`, and schedules as apps use them |
| `render` | `bevy_render` and how it uses wgpu, `bevy_core_pipeline`, `bevy_post_process`, `bevy_anti_alias` |
| `materials` | `bevy_pbr`, `bevy_material`, `bevy_mesh`, `bevy_light`, `bevy_sprite_render`, `bevy_solari`, `bevy_shader` and the WESL shaders |
| `assets` | `bevy_asset`, `bevy_scene`, `bevy_bsn`, `bevy_world_serialization`, `bevy_gltf`, `bevy_image` |
| `reflection` | `bevy_reflect`, `bevy_reflect2`, their derives, and `bevy_remote` and `bevy_inspector` as users |
| `ui` | `bevy_ui`, `bevy_ui_render`, `bevy_ui_widgets`, `bevy_feathers`, `bevy_text`, `bevy_input`, `bevy_input_focus`, `bevy_picking` |
| `vulkan` | `bevy_vulkan_rhi`, `bevy_vulkan`, and how they could one day serve Bevy's own renderer beside wgpu |
| `whole` | dependencies between all crates, features, public API as a whole, error handling, panics, and conventions that differ between crates |

## Your report

Write it to `campaign/reports/architecture-<area>.md`, commit it, and push it to the branch named in your prompt. Structure:

1. **Summary**, at most ten lines.
2. **How it is built now:** the main parts and how data flows, short enough to read in two minutes, with `path:line`.
3. **Points**, the most valuable first. For each:
   - what the problem is, with `path:line` that you opened yourself
   - what it costs today: a real change that was hard, a bug it caused, or a test that can't be written
   - what you would do instead, concretely enough to start on, with the steps
   - size (changed lines, files, crates), risk, and whether public API or behavior changes
   - effect on merges from upstream, with how often upstream changed these files in the last 12 months
   - your recommendation: do it, do it later, or leave it, and how sure you are
4. **Looked at and fine:** what you checked and would leave as it is, with the reason.
5. **Not checked.**

Check every claim against the code before you write it down. Mark what you infer without proof as such.
