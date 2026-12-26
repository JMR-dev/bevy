# Rules for this fork's code

Traps in Bevy's own API that new code in this fork has to avoid. A review of the whole engine found them, and left most of the code behind them as it is, since changing it would make merges from upstream hard.

Each rule names the code that is its reason. **Search for that name before you rely on a rule, and after a merge that touches the file.** If the reason is gone, delete the rule.

## Tasks

- **Don't call `TaskPool::spawn_local` on a thread of your own.** The task goes to an executor of the current thread. Only the threads of the pools and the main thread run theirs. Anywhere else the task never runs, and nothing reports it.
  Reason: `LOCAL_EXECUTOR` in `crates/bevy_tasks/src/task_pool.rs`, and `tick_global_task_pools_on_main_thread` in `usages.rs`.
- **Don't expect a certain number of threads in a test.** The pools belong to the process, and the first `App` in it decides their size.
  Reason: the macro `taskpool!` in `crates/bevy_tasks/src/usages.rs`.

## Plugins

- **Code that needs what another plugin sets up belongs in `Plugin::finish`,** not in `build`. Don't rely on the order of `add_plugins`.
  Reason: the documentation of `ready` and `finish` in `crates/bevy_app/src/plugin.rs`.

## Renderer

- **Create GPU resources with `init_gpu_resource`,** and don't keep the ID of a pipeline when a lost device is replaced. `RenderStartup` runs again then.
  Reason: `GpuResourceAppExt` in `crates/bevy_render/src/lib.rs`.
- **Name each component that you derive from an extracted one in `SyncComponent::Target`.** Everything else stays in the render world when the feature is removed.
  Reason: the trait in `crates/bevy_extract/src/sync_component.rs`. The test `leftover_state` in `bevy_render_noop_tests` looks for such leftovers.
- **Give a pass that writes the view target an order against both of its neighbors.** "After tonemapping" isn't enough if another pass says the same.
  Reason: `ViewTarget::post_process_write` in `crates/bevy_render/src/view/mod.rs` swaps two textures when the system runs. The test `pass_order` in `bevy_render_noop_tests` finds pairs without an order.

## Assets

- **Load a glTF file once, and take its parts from the `Gltf` asset.** Each label that is requested while the file loads parses it again.
  Reason: the comment "multiple asset loads for the same path" in `crates/bevy_asset/src/server/mod.rs`.
- **Load a path with one set of loader settings.** Settings of later loads are ignored.
  Reason: `get_or_create_path_handle_internal` in `crates/bevy_asset/src/server/info.rs`, where it drops `meta_transform`.
- **For another handle to a loaded asset, use `AssetServer::get_id_handle`.** `Assets::get_strong_handle` starts a second count of references, which the server doesn't know.
  Reason: `duplicate_handles` in `crates/bevy_asset/src/assets.rs`.

## Reflection

- **Use the derive and its attributes only,** and name all type data in `#[reflect(...)]`. Don't match on `ReflectRef` or `TypeInfo`, and don't build `Dynamic*` values.
- **Don't depend on `bevy_reflect2`.** Upstream is building it to replace `bevy_reflect`, and no crate uses it yet.
  Before a merge, look for the first one that does: `rg bevy_reflect2 --glob Cargo.toml`. That merge brings the replacement, and needs more time.

## ECS

- **Add `Without<IsResource>` to queries of `EntityRef` or `EntityMut`.** Resources are components, so such a query can conflict with `Res` and `ResMut`, and the system panics at the start.
  Reason: `IsResource` in `crates/bevy_ecs/src/resource.rs`, and the hint about it in `system/system_param.rs`.
- **Don't keep or despawn the entity of a resource,** and don't insert a resource as a component.
  Reason: the hooks of `IsResource`.
- **Prefer `Entity`, `EntityRef`, `EntityMut` and plain maps** to the special collections and access types, and don't implement `System` by hand. Upstream changes those often.

## UI

- **A system in `PostUpdate` that changes the hierarchy or a `ZIndex` runs before both `UiSystems::Prepare` and `UiSystems::Stack`.** The two sets have no order between them.
  Reason: where `ui_stack_system` is added in `crates/bevy_ui/src/lib.rs`.
- **Don't order anything by `UiSystems::Focus`.** No system is in that set, so it has no effect.

## In a merge from upstream

- If one file in `crates/bevy_solari/src/scene/` changed, read the whole folder. Its `unsafe` code relies on conditions that other files there have to meet.
- If the version of `taffy` changed, read `update_taffy_style_from_node` in `crates/bevy_ui/src/layout/convert.rs` again.
- Then see [Differences from upstream Bevy](fork-divergence/README.md).
