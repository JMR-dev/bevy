# Architecture review: ui

Area: `bevy_ui`, `bevy_ui_render`, `bevy_ui_widgets`, `bevy_feathers`, `bevy_text`, `bevy_input`, `bevy_input_focus`, `bevy_picking`.
Reviewed on `main` at `edc0cc33c` (2026-12-24). Nothing was built or run; every statement comes from reading code and history.

## 1. Summary

- The area is 93,570 lines of Rust in eight crates, and none of it is the fork's: no commit without an upstream PR number has touched these crates since 2020.
- Upstream changed the area in 550 commits in the last 12 months and rewrote layout (October) and UI rendering (July and December). The fork should not restructure anything here.
- The boundary that matters most is in the right place: everything up to `ComputedNode` and `TextLayoutInfo` has no `bevy_render` import and runs without a GPU. Only `bevy_ui_render` and three Feathers materials are tied to the renderer.
- The weakest pattern is hand-kept incremental state: layout, render extraction and Feathers styling each list their inputs several times, and stale-state bugs keep coming back (#24001, #25184, #25588, #26879).
- `bevy_ui_render` holds five copies of one pipeline skeleton and has 5 tests for 7,901 lines. Its vertex builders take GPU types that they use only for a size.
- Text has two layout paths and a duplicated glyph loop that has already drifted.
- One thing is worth doing now, without touching an upstream file: a test that compares incremental layout with layout from scratch (point 3.1).
- Two things are worth doing on the day the fork first changes UI rendering: free the vertex builders from GPU types and add golden tests (point 3.2).
- Everything else: leave, and follow the rules in point 3.5 when the fork writes UI code of its own.

## 2. How it is built now

Sizes and activity (commits on `main` since 2025-12-25, tests are `#[test]` counts):

| Crate | Lines | Commits | Tests |
| --- | --- | --- | --- |
| `bevy_ui` | 22,215 | 227 | 247 |
| `bevy_ui_widgets` | 21,560 | 127 | 317 |
| `bevy_feathers` | 18,211 | 160 | 100 |
| `bevy_ui_render` | 7,901 | 84 | 5 |
| `bevy_text` | 7,817 | 137 | 71 |
| `bevy_input` | 7,224 | 15 | 57 |
| `bevy_picking` | 5,198 | 33 | 23 |
| `bevy_input_focus` | 3,444 | 37 | 44 |

Data flow in one frame:

1. **Input** (`PreUpdate`): `InputPlugin` turns window messages into `ButtonInput<T>` and per-device messages (`crates/bevy_input/src/lib.rs:119`).
2. **Picking**: `PointerInputPlugin` turns mouse and touch into `PointerInput` in `First` (`crates/bevy_picking/src/input.rs:93`). Backends write `PointerHits`; the UI backend walks `UiStack` front to back and tests each node (`crates/bevy_ui/src/picking_backend.rs:87`). `generate_hovermap` merges hits into `HoverMap` (`crates/bevy_picking/src/hover.rs:141`). `pointer_events` turns hover changes and input into 17 event kinds, each sent as an observer trigger and as a message (`crates/bevy_picking/src/events.rs:816`).
3. **Focus**: one `InputFocus` resource (`crates/bevy_input_focus/src/lib.rs:119`). Keyboard, gamepad and wheel input is re-sent as `FocusedInput<M>` to the focused entity and bubbles up (`lib.rs:492`). Focus changes are recorded and replayed as `FocusGained` and `FocusLost` in `PostUpdate` (`gained_and_lost.rs:64`).
4. **Widgets**: `bevy_ui_widgets` is headless. Each widget is a set of global observers that filter by marker component, set state components from `bevy_ui` (`Pressed`, `Checked`, ...) and trigger `Activate` or `ValueChange<T>` (`crates/bevy_ui_widgets/src/button.rs:154`, `lib.rs:136`, `lib.rs:144`). The application owns the value.
5. **Feathers**: `bsn!` scenes on top of the headless widgets, theme tokens, and per-control systems that map state to tokens (`crates/bevy_feathers/src/controls/button.rs:153`). It depends on `bevy_render` for three shader materials.
6. **UI, `PostUpdate`**: a chain of sets `Prepare`, `Propagate`, `Content`, `Layout`, `Clipping`, `PostLayout` (`crates/bevy_ui/src/lib.rs:154`).
   - `Content`: `measure_text_system` shapes text with parley and stores a measure function (`widget/text.rs:284`).
   - `Layout`: `Node` is converted to a cached `TaffyStyle` component, dirty subtrees are marked, taffy runs over ECS components through its low-level traits, then `ComputedNode` and `UiGlobalTransform` are written (`lib.rs:196`, `layout/mod.rs:307`, `layout/layout_tree.rs:517`).
   - `Clipping`: `CalculatedClip` is pushed down the tree (`layout/clipping.rs:23`).
   - `PostLayout`: `text_system` breaks lines at the final width and rasterizes missing glyphs into atlas images (`widget/text.rs:386`, `crates/bevy_text/src/pipeline.rs:368`).
   - `ui_stack_system` builds the draw and pick order; it is outside the chain (`lib.rs:206`, `stack.rs:84`).
7. **Render**: extraction keeps render-world maps keyed by main entity and updates only changed entries (`crates/bevy_ui_render/src/extract_layout.rs:40`, `lib.rs:413`, `text.rs:78`). Five pipelines queue into one sorted phase, `TransparentUi`. `prepare_uinodes` builds all vertices on the CPU, clips them on the CPU and uploads them (`lib.rs:976`). `ui_pass` draws after post-processing and before upscaling (`lib.rs:275`).

## 3. Points

### 3.1 Layout change tracking is spread over five functions

- **Problem.** Since #25653 (2026-10-14) layout is incremental, and what counts as changed is decided in five places that must agree:
  - `mark_dirty_ui_trees` lists 12 `Changed` or `Added` filters and 8 `RemovedComponents` (`crates/bevy_ui/src/layout/mod.rs:233`).
  - `ui_layout_system` repeats the component list in its query and has a second query for tree changes (`mod.rs:307`).
  - `sync_layout_tree` checks every `Ref` again and keeps four mirror booleans to notice removals (`layout_tree.rs:375`, `layout_tree.rs:100`, `layout_tree.rs:484`).
  - `update_uinode_geometry_recursive` and `update_clipping` each carry a copy of the skip test (`mod.rs:552`, `clipping.rs:92`) and of the rule that forces children (`mod.rs:763`, `clipping.rs:148`).
  - One optional input, `IgnoreScroll`, is handled at 13 places in two files (`mod.rs:244`, `256`, `272`, `320`, `469`, `516`, `633`; `layout_tree.rs:105`, `125`, `245`, `388`, `488`, `500`).
  - Three flags in `ComputedLayout` are valid for part of one frame only and are cleared by a separate system in another set (`layout_tree.rs:91`, `mod.rs:104`).
  - The outputs are open. All fields of `ComputedNode` are `pub` (`ui_node.rs:38`), and two systems in `bevy_ui_widgets` write `ComputedNode` and `UiGlobalTransform` between `Layout` and `Clipping` (`crates/bevy_ui_widgets/src/scrollbar.rs:286`, `popover.rs:244`). The popover propagates transforms to its descendants itself.
- **What it costs today.** Stale-layout fixes upstream in eight months: #24001 (ghost nodes), #25588 (outline geometry not cleared on removal), #26276 (popover descendants misplaced), #26879 (a flattened node did not move; the same line was fixed in `mod.rs` and `clipping.rs`). Each was found by a visible symptom and then got one test for one sequence. The 87 layout tests check hand-picked sequences. No test says that any sequence of edits gives the same result as laying out from scratch.
- **What I would do instead.** Not restructure. Add a differential test in a new file:
  1. Create `crates/bevy_ui/tests/incremental_layout.rs`, an integration test that uses public API only. Take the plugin list from `crates/bevy_ui_widgets/src/popover.rs:1330`.
  2. Describe a tree as plain data: parent, a subset of `Node` fields, optional components. Generate it from a fixed seed with a small generator written in the file, so that no dependency is added.
  3. In each step apply one random edit to the data and to world A: set a `Node` field, insert or remove `Outline`, `LayoutConfig`, `IgnoreScroll`, `OverrideClip`, `GhostNode` or `FixedNode`, reparent, despawn, set `ScrollPosition` or `UiTransform`. Then update.
  4. Build world B from the data, update, and compare `ComputedNode`, `UiGlobalTransform` and `CalculatedClip` of every node. Leave out `ComputedStackIndex`: stack order depends on history by design (`stack.rs:172`).
  5. Bound it, for example 64 seeds of 40 steps, and print seed and step on failure.
  6. Check that it can fail: revert the two lines of #26879 locally and see it report them.
- **Size and risk.** About 350 lines, one new file, one crate. No upstream file changes, no API or behavior change. Inferred, not run: incremental and fresh results might differ by design somewhere I did not see, and text or scroll clamping might need a second update to settle. A failing run after a merge is a finding about upstream code; since the fork sends nothing upstream, it then has to carry a fix or accept the bug.
- **Merges.** No conflicts. Upstream changed `mod.rs` 34 times, `layout_tree.rs` 8 times since it was created in October, `clipping.rs` 3 times, `tests.rs` 9 times. The harness depends on a plugin list that upstream changes now and then; expect a small fix a few times a year.
- **Recommendation.** Do it. I am fairly sure of the value, because the bug class recurs, and less sure of the effort until the first run.

### 3.2 The UI renderer is five copies of one skeleton, and its CPU geometry cannot be tested

- **Problem.**
  - Five pipelines draw into one phase: nodes and text, box shadows, gradients, texture slices, materials. Each has its own vertex type, buffers, batch component, extraction, queuing, preparation and draw commands. The view layout is the same in all five (`crates/bevy_ui_render/src/pipeline.rs:26`, `box_shadow.rs:117`, `gradient.rs:104`, `ui_material_pipeline.rs:194`, `ui_texture_slice_pipeline.rs:118`), and each creates its own view bind group every frame (`lib.rs:1038`, `box_shadow.rs:369`, `gradient.rs:607`, `ui_material_pipeline.rs:416`, `ui_texture_slice_pipeline.rs:430`).
  - `SetUiViewBindGroup` (`render_pass.rs:159`), `SetBoxShadowViewBindGroup` (`box_shadow.rs:513`) and `SetGradientViewBindGroup` (`gradient.rs:861`) differ only in a resource type. So do `DrawBoxShadow` (`box_shadow.rs:534`) and `DrawGradient` (`gradient.rs:882`).
  - The code that turns a quad into clipped, fan-triangulated vertices exists in eight places (`lib.rs:1324`, `text.rs:876`, `text.rs:925`, `box_shadow.rs:443`, `gradient.rs:729`, `ui_material_pipeline.rs:463`, `ui_texture_slice_pipeline.rs:545`, `debug_overlay.rs:237`).
  - The crate is half migrated. Extraction is retained everywhere, but only nodes and text keep their phase items (`lib.rs:943`, `text.rs:649`); the other pipelines queue everything again each frame (`box_shadow.rs:334`, `gradient.rs:504`, `ui_texture_slice_pipeline.rs:380`, `ui_material_pipeline.rs:643`, `debug_overlay.rs:216`). All of them rebuild and upload every vertex every frame (`lib.rs:963`, `lib.rs:1035`, `lib.rs:1253`, `box_shadow.rs:367`, `gradient.rs:605`, `ui_material_pipeline.rs:415`, `ui_texture_slice_pipeline.rs:428`).
  - Each extraction system is a hand-kept view of a component set: the query tuple, the `Changed` list and the `RemovedComponents` list must name the same components. `extract_text` has 13 filters and 15 removal readers (`text.rs:81`), `extract_uinode_styles` 8 and 8 (`lib.rs:418`), `extract_ui_layout` 6 and 6 (`extract_layout.rs:43`).
  - The two central builders take GPU objects that they use only for a size: `push_uinode_vertices(.., gpu_image: &GpuImage)` (`lib.rs:1301`, used at `lib.rs:1328`) and `push_text_vertices(.., gpu_images: &RenderAssets<GpuImage>, ..)` (`text.rs:664`, used at `text.rs:734` and `text.rs:783`). A `GpuImage` holds a texture, a view and a sampler (`crates/bevy_render/src/texture/gpu_image.rs:20`), so a test cannot make one without a device.
- **What it costs today.**
  - Changes that cut across pipelines touch all of them: elliptical radii #24779 (11 files of this crate), CPU clipping #24148 (9 files), retained data #24893 (10 files), extracted layout #25289 (9 files; about 3,000 lines added and removed in `lib.rs`).
  - Stale-render fix #25184: material nodes were not extracted again after loading, and removing a clip deleted the node.
  - The crate has 5 tests, all for `clip_polygon` (`clipping.rs:130`). A test that cannot be written today: "a `Double` border emits two rings and the inner radius shrinks by the inset" (`lib.rs:1483`).
  - Performance limits from the design, read from code and not measured: a UI that does not change still pays vertex generation, clipping and a full upload for every node every frame. A shadow is never batched (`box_shadow.rs:499`). The phase is sorted by stack index (`render_pass.rs:124`) and a batch cannot span pipelines, so N nodes that each have a shadow or gradient cost about 2N draws.
- **What I would do instead.** No consolidation in the fork. On the day the fork first has to change UI rendering, for example to draw UI through the Vulkan path, do this first:
  1. Change the two signatures to take sizes: `image_size: Vec2` for `push_uinode_vertices`, and a function from `AssetId<Image>` to `Option<Vec2>` for `push_text_vertices`. The call sites are `lib.rs:1110` and `lib.rs:1178`.
  2. Add `crates/bevy_ui_render/src/vertex_tests.rs` and one `#[cfg(test)] mod` line. Record the vertices and indices in `UiMeta` for: background, a border with four colors, double, groove and ridge borders, outline, an atlas image with flip, a clipped node, glyph quads, strikethrough, selection.
  3. Test extraction without a GPU: build a main `World`, move it into `MainWorld` (`crates/bevy_extract/src/extract_plugin.rs:126`, it has `Default` and `DerefMut`), run `extract_ui_layout` and `extract_uinode_styles` after each edit, and compare the retained maps with a fresh extraction. Inferred from the types; not run.
- **Size and risk.** Step 1: about 15 changed lines in 2 files. Steps 2 and 3: 400 to 600 new lines. One crate. No public API change, because both builders are private to the crate. No behavior change. Golden vertex tests break on every intended upstream change to the vertex format; that costs time at merges.
- **Merges.** Upstream changed `lib.rs` 50 times, `text.rs` 19, `gradient.rs` 19, `box_shadow.rs` 18, `ui_material_pipeline.rs` 17, `ui_texture_slice_pipeline.rs` 16. The last rewrite (#25289) landed 9 days before this review. Step 1 will conflict now and then and is trivial to redo. Merging the five pipelines in the fork would conflict with nearly every one of those commits.
- **Recommendation.** Leave the structure; I am sure. Do steps 1 to 3 later, when the fork needs to change this crate; I am fairly sure. For a second backend the news is good: only this crate and three Feathers materials use `bevy_render` (section 4).

### 3.3 Text has two layout paths and a glyph loop that exists twice

- **Problem.**
  - Static text goes through `TextPipeline` (`crates/bevy_text/src/pipeline.rs:72`, `pipeline.rs:368`), called from `bevy_ui` (`crates/bevy_ui/src/widget/text.rs:284`, `text.rs:386`) and from `Text2d` (`crates/bevy_sprite/src/text2d.rs:164`). Editable text does not: `update_editable_text_layout` in `bevy_ui` fills `TextLayoutInfo` itself from the parley editor (`crates/bevy_ui/src/widget/text_input_layout.rs:308`).
  - The loop from a glyph run to atlas lookup or insertion to `PositionedGlyph` exists twice (`pipeline.rs:389`, `text_input_layout.rs:596`). The copies have drifted: a glyph id above 16 bits is skipped in one (`pipeline.rs:409`) and truncated in the other (`text_input_layout.rs:621`); an atlas error is returned in one (`pipeline.rs:438`) and dropped in the other (`text_input_layout.rs:641`).
  - `update_text_layout_info` places glyphs and rasterizes them into `Assets<Image>` in one pass, and a glyph's position is computed from its rasterized bitmap (`pipeline.rs:451`). Positions cannot be had without the atlas.
  - One `TextError` covers "not ready yet" and "internal state is inconsistent" (`crates/bevy_text/src/error.rs:5`). Which variant means retry, drop or fatal is decided again at each call site (`widget/text.rs:358`, `widget/text.rs:437`, `text2d.rs:287`, `text2d.rs:322`). `measure_text_system` has to list atlas errors that measuring cannot produce (`widget/text.rs:366`; `pipeline.rs:321` has no atlas access).
  - Layout knows about text. `MeasureArgs` carries `buffer: Option<&mut ComputedTextBlock>` (`crates/bevy_ui/src/measurement.rs:32`), `ui_layout_system` takes `Query<&mut ComputedTextBlock>` (`layout/mod.rs:336`), and the layout tree handles `NodeMeasure::Text` as a special case (`layout/layout_tree.rs:303`, `layout_tree.rs:789`). The buffer is shared scratch space whose line breaks are whatever the last caller set (`pipeline.rs:622`).
- **What it costs today.** `pipeline.rs` is the most-changed file of the area (55 commits) and has no test of its own. A fix to glyph handling has to be made twice, and the drift shows that this does not happen. Related fixes: #24663 (text performance regression), #25225 (atlas padding), #25525 and #26822 (change detection around editable text and atlases).
- **What I would do instead.** Nothing now. If the fork ever has to change text, start by moving the glyph loop into one function in `bevy_text` that both paths call, and decide there what an unusable glyph and an atlas error mean.
- **Size and risk.** About 70 lines moved, 2 files, 2 crates. Behavior of editable text changes in the two drifted cases. `bevy_text` gains one public function; nothing existing changes.
- **Merges.** These are the hottest files: `pipeline.rs` 55 commits, `bevy_text/src/text.rs` 40, `widget/text.rs` 32, `text_input_layout.rs` 42 including its former name, `text2d.rs` 24. A fork change here conflicts often.
- **Recommendation.** Leave it; I am sure.

### 3.4 Interaction state is encoded as marker components

- **Problem.**
  - A boolean state of a widget is the presence of a component: `InteractionDisabled`, `Pressed`, `Checked`, `Selected`, `Expanded` (`crates/bevy_ui/src/interaction_states.rs:31`, `54`, `64`, `108`, `148`). Hover is a component with a `bool`: `Hovered(pub bool)` (`crates/bevy_picking/src/hover.rs:417`). The same kind of fact has two encodings.
  - Presence cannot be watched with one filter. Each styled control needs a system with `Added` and `Changed` filters and a second one with `RemovedComponents` that repeats the query (`crates/bevy_feathers/src/controls/button.rs:153` and `button.rs:188`). Ten Feathers controls repeat this pair: button, checkbox, radio, toggle switch, slider, list row, menu item, tree row, disclosure toggle, text input. Accessibility needs an add and a remove observer per state, 14 in all (`crates/bevy_ui/src/lib.rs:228`).
  - The keys that activate a widget or confirm a value are spelled out per widget (`crates/bevy_ui_widgets/src/button.rs:51`, `checkbox.rs:60`, `radio.rs:183`, `list.rs:161`, `menu.rs:346`, `tabs.rs:422`, `tree.rs:423`, `crates/bevy_feathers/src/controls/color_input.rs:880`, `number_input.rs:872`).
  - Widgets are global observers. Outside its tests `bevy_ui_widgets` registers 116 of them; 15 observer functions in the area take `PointerPress` and 19 take `FocusedInput<KeyboardInput>`. Each runs for every such event at every step of the bubble path and filters with a query (`button.rs:66`). Not measured.
- **What it costs today.** Accepting `NumpadEnter` took two pull requests and nine files (#26075, #26060). Feathers carries 30 `RemovedComponents` parameters for styling.
- **What I would do instead.** Nothing in upstream files. For a widget the fork writes itself: keep fork-owned state in one component with a value, so that one `Changed` filter is enough, and use the upstream markers only where Feathers or accessibility need them.
- **Size and risk.** No code now. Changing the markers would break every widget and theme; that is not for a fork.
- **Merges.** `interaction_states.rs` 8 commits; the Feathers controls 14 to 27 each (button 21, checkbox 22, radio 22, slider 27).
- **Recommendation.** Leave it; I am sure.

### 3.5 The `UiSystems` contract leaks, and a headless UI app has needs it does not declare

- **Problem.**
  - `UiSystems::Prepare` is documented as "All UI systems in `PostUpdate` will run in or after this label" (`crates/bevy_ui/src/lib.rs:99`), but `Stack` is not in the chain (`lib.rs:154`, `lib.rs:206`).
  - `UiSystems::Focus` is documented as the point after which interaction is updated (`lib.rs:95`), but no system is in the set. Three systems still order after it (`crates/bevy_feathers/src/controls/color_slider.rs:415`, `toggle_switch.rs:396`, `crates/bevy_ui_widgets/src/text_input.rs:801`), which orders nothing.
  - `bevy_ui` names another crate's systems to settle ambiguities: `bevy_sprite::update_text2d_layout` six times and `calculate_bounds_text2d` twice (`lib.rs:200` to `lib.rs:316`). `bevy_internal` adds more pairs by hand (`crates/bevy_internal/src/default_plugins.rs:143`).
  - `UiPlugin` runs without a window or GPU, but needs things it does not add. Tests list `AssetPlugin`, `TextPlugin`, the `Image` and `TextureAtlasLayout` assets, `Time<Real>` and picking resources by hand, and the lists differ (`crates/bevy_ui_widgets/src/popover.rs:1330`, `dialog.rs:533`).
- **What it costs today.** `bevy_inspector` writes `.before(UiSystems::Prepare).before(UiSystems::Stack)` in four places (`crates/bevy_inspector/src/lib.rs:556`, `diagnostic_list.rs:170`, `observer_list.rs:177`, `query_list.rs:161`). The popover and the split pane need `.ambiguous_with(UiSystems::Stack)` (`popover.rs:592`, `split_pane.rs:363`). Every new headless test finds the plugin list again.
- **What I would do instead.** No change to `lib.rs`. Three rules for UI code the fork writes:
  1. A system that changes hierarchy or z-index in `PostUpdate` runs before both `UiSystems::Prepare` and `UiSystems::Stack`.
  2. Never order on `UiSystems::Focus`; order on `PickingSystems`.
  3. Keep the headless plugin list in one helper per test file, starting with the test of point 3.1.
- **Size and risk.** A paragraph of documentation, no code, no API change.
- **Merges.** None. `lib.rs` has 36 commits in 12 months; a one-line fix of the chain there would be a divergence that buys little.
- **Recommendation.** Leave the code; write the rules down with the first fork UI code. I am sure.

### 3.6 Smaller points

Each of these is real and checked. None is worth a change in the fork.

- **Lengths are defined four times, with two ways to compute them.**
  - Where: `Val` (`crates/bevy_ui/src/val.rs:160`) with a process-wide registry of `fn` pointers behind a `u16` (`val.rs:902`); `FontSize` (`crates/bevy_text/src/text.rs:970`) with an `Arc<Box<dyn Fn>>` (`text.rs:929`); `MinTrackSizingFunction` and `MaxTrackSizingFunction` (`crates/bevy_ui/src/ui_node.rs:1832`, `1882`); three near-identical matches over all 15 variants (`layout/convert.rs:156`, `186`, `248`). `Val` also allows keywords where they silently become zero (`convert.rs:203`; `layout/mod.rs:696`).
  - Cost: adding `Em` and `Rem` touched 21 files, in 6 crates (#25231).
  - Recommendation: leave it. It is public API, and upstream changed `ui_node.rs` 42 times and `convert.rs` 16 times.
- **`pointer_events` is one function of 510 lines that reads the wall clock.**
  - Where: `crates/bevy_picking/src/events.rs:816`. It calls `Instant::now()` (`events.rs:836`) and stores `Instant` in public state (`events.rs:624`). Every event is cloned and sent twice, as trigger and as message (`events.rs:884`).
  - Cost: click counting and click duration cannot be tested with a fixed time. The file has 2 tests, both for enter and leave (`events.rs:1395`, `events.rs:1583`).
  - Recommendation: leave it. Passing time in would change public fields. 13 commits in 12 months.
- **`TaffyStyle` holds raw pointers into boxes it owns.**
  - Where: `crates/bevy_ui/src/layout/convert.rs:15` to `convert.rs:81`.
  - As far as I checked it is sound today: every style field that can hold such a pointer is written again after the boxes are cleared (`convert.rs:295` to `convert.rs:377`), and the function that follows the pointer is private to the crate. But the reason lives in distant code and is kept by convention: the fields are assigned one by one, so a new taffy field would compile without being handled, and `taffy::Style` is `Clone`. Taffy was updated five times in 12 months.
  - Recommendation: leave it. Read `update_taffy_style_from_node` again at every merge that bumps taffy.
- **`observe.rs` implements `Bundle` by hand in a widget crate.**
  - Where: `crates/bevy_ui_widgets/src/observe.rs:24` to `observe.rs:76`. It mirrors `crates/bevy_ecs/src/spawn.rs:317`, and its own header says that it does not belong there (`observe.rs:1`).
  - Cost: of the four commits since the file was added, three followed changes inside `bevy_ecs` and one was a memory-safety fix (#22158). No engine crate uses it; only examples do.
  - Recommendation: leave it. Fork code should attach observers with `EntityCommands::observe`.

## 4. Looked at and fine

- **The split between UI logic and rendering.** `bevy_ui`, `bevy_ui_widgets`, `bevy_text`, `bevy_picking`, `bevy_input` and `bevy_input_focus` contain no `bevy_render` import. `bevy_text` needs only `wgpu-types` for format enums (`crates/bevy_text/src/font_atlas.rs:6`). `bevy_ui_render` has 28 such imports and Feathers 4, for three materials (`crates/bevy_feathers/src/alpha_pattern.rs:13`, `controls/color_wheel.rs:26`, `controls/color_plane.rs:22`). No file in the area uses `wgpu::` directly. Everything up to `ComputedNode` and `TextLayoutInfo` can be tested without a GPU and does not care about the backend.
- **Headless widgets.** State stays with the application, widgets send `Activate` and `ValueChange<T>` (`crates/bevy_ui_widgets/src/lib.rs:1` to `lib.rs:48`). Tests drive real input messages through focus dispatch into the observers, with no window and no GPU (`tabs.rs:891`), 317 tests in all. The helpers `press_key` and `click` are copied into five test modules; harmless.
- **The core of picking.** Backends only report hits. The hover map is built by small helpers that are tested (`crates/bevy_picking/src/hover.rs:172` to `hover.rs:291`, 10 tests), and pointer capture is one resource (`hover.rs:85`). The split into backend, hover and events is sound.
- **`bevy_input_focus`.** Small, `#![forbid(unsafe_code)]`, 44 tests. Focus changes are recorded and replayed as events (`lib.rs:119`, `gained_and_lost.rs:64`). There is one focus for all windows, so keyboard input from any window goes to the one focused entity (`lib.rs:492`); a known limit that does not matter for this fork.
- **`bevy_input`.** Stable (15 commits), `#![forbid(unsafe_code)]`, one feature per device (`lib.rs:119`). The new `InputMessage` (`unified.rs`, added 2026-12-17) is registered but nothing writes it yet. Wait for upstream.
- **Taffy through its low-level traits.** Layout state lives in ECS components and taffy node ids are entity bits (`crates/bevy_ui/src/layout/layout_tree.rs:28`, `layout_tree.rs:517`). This removed the old map between entities and taffy nodes and the bugs of keeping it in step (#25535 was one). A good design.
- **`ui_stack_system`.** Dense, but self-contained and covered by 61 tests (`crates/bevy_ui/src/stack.rs:84`).
- **`clip_polygon`.** Pure, generic and tested (`crates/bevy_ui_render/src/clipping.rs:16`).

## 5. Not checked

- Nothing was compiled, run or measured. All statements about performance are read from code. The proposals in 3.1 and 3.2 are inferred from types and were not tried.
- No test in these crates is marked `#[ignore]`, so I found none that needs a GPU. I ran none.
- Not read beyond outlines: `bevy_input` (gamepad, keyboard, touch); in `bevy_ui_widgets` the dock, tooltip, tree, dialog, context menu, drag proxy, split pane and list widgets; Feathers controls other than the button and the outline of the number input; Feathers themes and tokens; `blur.rs`, `debug_overlay.rs`, the gradient and slice math; the WESL shaders; accessibility; tab and directional navigation; `scroll_into_view`; viewport nodes; mesh picking; text editing, masking and scrolling in `bevy_text`; font loading; the examples.
- Not checked: whether upstream has open work that would merge the five pipelines or retain vertex buffers; how the fork's Vulkan crates would draw UI (they do not depend on any crate of this area except `bevy_input`).
- Commit counts come from `git log --since=2025-12-25` per path. A commit that touches two crates is counted in both; the 550 in the summary is the number of distinct commits.
- A reviewer should look first at two inferences: that incremental and from-scratch layout must give equal results (3.1), and the estimate of 2N draws (3.2). Both follow from the code as I read it, and neither was run.
