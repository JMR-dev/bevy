# Architecture review: reflection

Reviewed `main` at `edc0cc33c` (2026-12-24). The area is `bevy_reflect` with its derive
(45,115 lines of Rust), `bevy_reflect2` with its macros (11,918), `bevy_remote` (10,380) and
`bevy_inspector` (26,941), plus the code in `bevy_ecs`, `bevy_dev_tools`,
`bevy_world_serialization` and `bevy_settings` that they lean on. "In 12 months" means commits
since 2025-12-25. Claims marked "run" were checked with a scratch crate outside the repository;
nothing in the repository changed except this file.

## 1. Summary

- This is upstream code. The fork changed two lines in it
  (`crates/bevy_inspector/src/observers.rs:237-238`), and its own crates use no reflection.
- Upstream is replacing the core: `bevy_reflect2` is in the tree, nothing depends on it yet, and
  a cut-over is planned. Most structural faults of `bevy_reflect` are being designed away.
- Real today: the remote protocol and the inspector reach only the main world and `RenderApp`,
  not the fork's `VulkanApp`; a component can be readable by one mechanism and "not reflectable"
  by another; `registry.schema` contradicts the wire format for glam types; `bevy_remote` cannot
  be built without the UI stack.
- Do: one rule now (fork crates use the derive and its attributes only), one task later (mirror
  Vulkan status into the main world). Leave the rest to upstream. Both cores test without a GPU.

## 2. How it is built now

**`bevy_reflect`.** Two object-safe traits: `PartialReflect` for anything that can be read by
structure, including stand-ins (`crates/bevy_reflect/src/reflect.rs:106`), and `Reflect` for real
values that can be downcast (`reflect.rs:429`). `reflect_ref()` returns a `ReflectRef` with one
variant per kind trait: `Struct`, `TupleStruct`, `Tuple`, `Enum`, `List`, `Array`, `Map`, `Set`,
or `Opaque` (`crates/bevy_reflect/src/kind.rs:183-225`). `Dynamic*` types (for example
`crates/bevy_reflect/src/structs.rs:306`) stand in for a type they "represent", and `FromReflect`
turns them into the real value (`crates/bevy_reflect/src/from_reflect.rs:29`). A type is
described by `TypeInfo` (`crates/bevy_reflect/src/info/type_info.rs:34`), built on first use; for
generic types it sits in a `RwLock` map of leaked boxes
(`crates/bevy_reflect/src/utility.rs:226`, `286`). The derive (6,974 lines) emits seven trait
impls per type.

**Registry.** `TypeRegistry` maps a `TypeId` to a `TypeRegistration`: the `TypeInfo` plus "type
data", a map of boxed values such as `ReflectDefault` or `ReflectComponent`
(`crates/bevy_reflect/src/type_registry.rs:32`, `631`). It is shared as `Arc<RwLock>`
(`type_registry.rs:43`), which is the `AppTypeRegistry` resource
(`crates/bevy_ecs/src/reflect/mod.rs:36`). Derived, non-generic types register themselves through
`inventory` when the registry is made (`type_registry.rs:161`,
`crates/bevy_ecs/src/reflect/mod.rs:57-63`).

**Serialization.** `TypedReflectSerializer` asks, for every value in the tree: a processor, then
the type's own serde impl if `ReflectSerialize` is registered, then a rule per kind
(`crates/bevy_reflect/src/serde/ser/serializer.rs:232-318`). The deserializer mirrors this, builds
a `Dynamic*` value, and returns the real value only if `FromReflect` succeeds
(`crates/bevy_reflect/src/serde/de/deserializer.rs:371-506`).

**`bevy_reflect2`.** `unsafe trait Typed { const TYPE: &'static Type }`
(`crates/bevy_reflect2/src/ty.rs:32-35`). `Type` holds the type id, kind, layout, a vtable, the
path and metadata, and is made only by `unsafe const fn Type::new` (`ty.rs:42-75`). `Reflect` has
one method and a blanket impl (`crates/bevy_reflect2/src/reflect.rs:52-62`); every operation is a
method on `dyn Reflect` that works on a pointer and the offsets in `Type`
(`crates/bevy_reflect2/src/kind/struct_.rs:172-176`). There are no stand-ins, and so far no
serialization, paths or functions.

**`bevy_remote`.** `RemotePlugin` keeps two method lists, for the main world and the render
sub-app (`crates/bevy_remote/src/lib.rs:751-756`). A method is a name and a boxed system from
`Option<Value>` to `BrpResult` (`lib.rs:1271-1278`). The HTTP transport, on `127.0.0.1:15702`
and `15703` (`crates/bevy_remote/src/http.rs:53-61`), puts each request in a bounded channel; an
exclusive system in the `RemoteLast` schedule drains it once a frame (`lib.rs:1985-2011`), and
watching methods run again every frame (`lib.rs:2014-2026`). The handlers
(`crates/bevy_remote/src/builtin_methods.rs`) find types by full type path and use type data and
the reflect serializer. `registry.schema` exports a JSON Schema from `TypeInfo`
(`crates/bevy_remote/src/schemas/json_schema.rs:164-407`).

**`bevy_inspector`.** A UI on `bevy_ui` and `bevy_feathers`. It reads a world through
`bevy_dev_tools::inspection` (`crates/bevy_inspector/src/details_panel/sync.rs:191-215`), flattens
each reflected value into rows that carry a path string
(`crates/bevy_inspector/src/details_panel/walk.rs:34-119`, `267-401`), and writes an edit back
with `reflect_path_mut` and a downcast (`crates/bevy_inspector/src/details_panel/edit.rs:320-470`).
For a remote app it polls `world.query` every 500 ms
(`crates/bevy_inspector/src/remote/source.rs:52`) and mirrors `Name` and `ChildOf` into a local
`World` at the same entity ids (`crates/bevy_inspector/src/remote/world.rs:1-12`).

## 3. Points

### 1. The reflection core is being replaced upstream; keep the fork out of its way

**Problem.** Two cores are in the tree. `bevy_reflect` is used by every crate. `bevy_reflect2`
is a workspace member through `crates/*` (`Cargo.toml:19`) that no crate depends on:
`grep -rl bevy_reflect2 --include=Cargo.toml crates` prints only its own two manifests, and the
only other mention is a name in a list (`crates/bevy_inspector/src/observers.rs:218`). The
message of its first commit (`2d4bc0955`, #26356) gives the reasons and the plan: too much
generated code, too large an API, "dynamic data should not pretend to be real types", too much
reliance on registry lookups; then fill in what is missing and cut the engine over, preferably in
one step. It is a different design, not a cleanup (see section 2), and its registry is a copy of
the old one (`crates/bevy_reflect2/src/type_registry/mod.rs`, 833 lines, beside
`crates/bevy_reflect/src/type_registry.rs`, 1,299).

I measured the generated code for one three-field struct and one three-variant enum with
`-Zunpretty=expanded`. The old derive expands to 716 lines with 86 functions and 14 trait impls
(per type: `PartialReflect`, `Reflect`, `Struct` or `Enum`, `Typed`, `TypePath`, `FromReflect`,
`GetTypeRegistration`). The new one expands to 304 lines with 8 functions and 5 impls. Upstream's
figures for compile time and binary size are in the commit message; I did not reproduce them.

**Cost today.** None for the fork. The cost arrives with the cut-over merge. Every crate that
derives `Reflect` changes a little, and all code on the structural API (`PartialReflect`,
`ReflectRef`, `TypeInfo`, `Dynamic*`, `FromReflect`) is rewritten: `bevy_remote`,
`bevy_inspector`, `bevy_dev_tools/src/inspection`, `bevy_world_serialization`, `bevy_settings`,
`bevy_ecs/src/reflect`. Fork code on that API would have to be rewritten by the fork in the same
merge. Today there is none: a search for `bevy_reflect` and `Reflect` in `crates/bevy_vulkan`,
`crates/bevy_vulkan_rhi` and the `wesl_*` files of `crates/bevy_shader/src` finds nothing.

**Instead.**

1. Write the rule down where the fork keeps its rules (the brief names `docs/fork-divergence/`,
   which is not on `main`): fork-only crates may use `#[derive(Reflect)]` and `#[reflect(...)]`
   attributes, which the commit message says survive with small changes. They do not match on
   `ReflectRef` or `TypeInfo`, build `Dynamic*` values, implement the reflection traits by hand,
   or depend on `bevy_reflect2`.
2. Before each upstream merge, run
   `grep -rl bevy_reflect2 --include=Cargo.toml crates | grep -v '^crates/bevy_reflect2'`. The
   first hit means the port has begun; give that merge a session of its own.
3. Fix and refactor nothing inside `bevy_reflect`.

**Size and risk.** A paragraph of documentation. No code, no API change, no risk.

**Upstream merges.** No effect. For scale: `crates/bevy_reflect` changed in 81 commits in 12
months (derive 27, `src/impls` 19, `src/serde` 7); `crates/bevy_reflect2` in 10 commits in its
first seven weeks.

**Recommendation.** Do it (the rule). Sure.

### 2. The remote protocol and the inspector reach two worlds only, and the fork's Vulkan sub-app is not one of them

**Problem.** `RemotePlugin` holds exactly two lists, `methods` and `render_methods`
(`crates/bevy_remote/src/lib.rs:751-756`). A `to_main: bool` runs through its whole builder
(`lib.rs:790-898`), and each public method exists twice (`with_method_main` and
`with_method_render`, `lib.rs:770`, `780`). `build` sets up the main world and then repeats the
same setup for `RenderApp` by name (`lib.rs:1211-1250`). The HTTP transport does the same with a
second port (`crates/bevy_remote/src/http.rs:147-165`). What a third world would need is private:
`setup_mailbox_channel`, `process_remote_requests`, `process_ongoing_watching_requests`,
`remove_closed_watching_requests` (`lib.rs:1973-2030`) and `start_http_server` (`http.rs:240`).
The second world also needs the wgpu renderer, because it exists only with the `bevy_render`
feature (`crates/bevy_remote/Cargo.toml:30`). The inspector mirrors the pair:
`WorldKind { Main, Render }` (`crates/bevy_inspector/src/lib.rs:154-160`),
`RemoteWorlds { main, render }` (`crates/bevy_inspector/src/remote/world.rs:37-42`),
`RemoteConnections { main, render }` (`crates/bevy_inspector/src/remote/source.rs:182-187`).

The fork's renderer runs in a third sub-app, `VulkanApp`
(`crates/bevy_vulkan/src/lib.rs:97-99`, set up at `lib.rs:162-174`).

**Cost today.** Nothing that lives in the Vulkan sub-app can be read through the protocol or the
inspector: the per-window state (`crates/bevy_vulkan/src/window.rs:33-63`), the surface-loss
count (`crates/bevy_vulkan/src/surface_loss.rs:16-17`), the frame timer
(`crates/bevy_vulkan/src/render.rs:31-35`). Besides, none of the 13 component and resource types
of `bevy_vulkan` derives `Reflect`, so they would not show even in a reachable world. No test and
no script can ask a running Vulkan app from outside whether a window failed or lost its surface.
My inference: since the GPU runs happen on the coordinator's machine, a status that a script can
read over the protocol would help there.

**Instead.** Do not generalize `RemotePlugin` in the fork. That replaces the two fields and the
flag with a list keyed by `AppLabel`, changes public methods, and sits in the crate's two
most-changed files. Mirror a small status into the main world, in fork-only files:

1. Test first, in a new file in `crates/bevy_vulkan`, without a GPU: make a main world with a
   window entity and a type registry, run the mirror function on a hand-made status, and assert
   that the window entity carries it, that the registration has `ReflectComponent`, and that
   `World::get_reflect` returns the fields.
2. Add one plain-data component, for example
   `VulkanWindowStatus { failed, surface_losses, extent, present_mode, last_frame_time }`, with
   `#[derive(Component, Reflect)]` and `#[reflect(Component, Default, Debug, Clone)]`. Keep `ash`
   types out of it; they do not implement `Reflect`.
3. Fill it during extraction, when the sub-app holds the main world as the `MainWorld` resource
   (`crates/bevy_extract/src/extract_plugin.rs:121-127`). `bevy_vulkan` already extracts in the
   other direction (`crates/bevy_vulkan/src/extract.rs:16`). Not checked: that an extract system
   under `ExtractPlugin::<VulkanApp>` may take `MainWorld` mutably.
4. Nothing else is needed. The main world is served by the protocol and shown by the inspector.

**Size and risk.** About 120 lines of code and 80 of tests in two new files, and a `bevy_reflect`
line in `crates/bevy_vulkan/Cargo.toml`; one crate. The public API grows by one component. Low
risk; what is shown is one frame old.

**Upstream merges.** None for the mirror. The generalization would live in
`crates/bevy_remote/src/lib.rs`, which changed in 26 commits in 12 months, and in `http.rs`.

**Recommendation.** Do it later: when the Vulkan renderer has state that someone must read from
outside, and before more state is designed into the sub-app. Sure of the finding, which I read
and did not run; less sure that the mirror is wanted now.

### 3. Whether a component can be reached by reflection depends on an attribute list, and on which of two mechanisms the caller uses

**Problem.** The derive registers three kinds of type data by itself: `ReflectFromPtr`,
`ReflectFromReflect` and `SerializationData`
(`crates/bevy_reflect/derive/src/registration.rs:28-45`, `66-72`). All others must be named in
`#[reflect(...)]`, beside the ordinary derive of the same trait: `Component`, `Resource`,
`Default`, `Clone`, `Hash`, `PartialEq`, `Serialize`. Nothing checks that the two lists agree. A
scan of `crates/` finds at least 12 types in non-test code that derive `Component` and `Reflect`
without `#[reflect(Component)]`. I opened these: `Strikethrough` and `Underline`
(`crates/bevy_text/src/text.rs:1687-1689`, `1709-1711`), `NoAutoAabb`
(`crates/bevy_camera/src/visibility/mod.rs:550-551`), `ForwardDecal`
(`crates/bevy_pbr/src/decal/forward.rs:62-65`), `AtmosphereSettings`
(`crates/bevy_pbr/src/atmosphere/mod.rs:295-298`), `LensDistortion`
(`crates/bevy_post_process/src/effect_stack/lens_distortion.rs:23-24`),
`OrderIndependentTransparencySettings` (`crates/bevy_core_pipeline/src/oit/mod.rs:40-44`) and
`ReadbackOnce` (`crates/bevy_render/src/gpu_readback.rs:125`). Five resources lack
`#[reflect(Resource)]`, among them `DefaultFontSource` and `RemSize` (`text.rs:708`, `1091`). The
scan matches text, so its count for other traits is rough: 108 of 488 types that derive both
`Default` and `Reflect` do not name `Default`.

On top of that, two mechanisms read a component:

- the `ReflectComponent` function table, which only `#[reflect(Component)]` creates
  (`crates/bevy_ecs/src/reflect/component.rs:309`). The protocol's `world.get_components` uses it
  (`crates/bevy_remote/src/builtin_methods.rs:929`, `2256-2267`), as do world serialization,
  which skips a component without it
  (`crates/bevy_world_serialization/src/dynamic_world_builder.rs:326-328`), and the inspector
  when it edits (`crates/bevy_inspector/src/details_panel/edit.rs:334-340`);
- `World::get_reflect`, which needs only the automatic `ReflectFromPtr` and the component id
  (`crates/bevy_ecs/src/world/reflect.rs:69-115`). `bevy_dev_tools::inspection` uses it
  (`crates/bevy_dev_tools/src/inspection/extension_methods.rs:199`, `209`), and through it the
  inspector when it reads (`crates/bevy_inspector/src/details_panel/sync.rs:191-227`) and the
  protocol's `world.inspect*` methods.

**Cost today.** The same component gets two answers. Run: for a component with
`#[derive(Component, Reflect)]` and no `#[reflect(Component)]`, `World::get_reflect` returns the
value, and `world.get_components` answers "Component ... isn't reflectable". Read from the code,
not run: the inspector shows such a component and refuses to edit it (`edit.rs:338`), and a saved
world leaves it out without a message.

**Instead.** Upstream could build the reading half of `ReflectComponent` from `ReflectFromPtr`
and the component id, so that the attribute only means "may be inserted by reflection". The
commit message of `bevy_reflect2` keeps `#[reflect(Component)]`, so the cut-over will not settle
this by itself. For the fork:

1. Change none of the twelve upstream types. Each one-line fix would be a standing difference.
2. In fork crates, every reflected component and resource names its type data, and the test of
   point 2 asserts it for each type the crate registers.

**Size and risk.** Nothing now; the assertion is a few lines of the test in point 2.

**Upstream merges.** None. The types above sit in files that change often:
`bevy_text/src/text.rs`, `bevy_pbr/src/atmosphere/mod.rs` and `bevy_camera/src/visibility/mod.rs`
together changed in 78 commits in 12 months.

**Recommendation.** Leave upstream's files; follow the convention in fork crates. Sure of the
two reading paths, which I ran.

### 4. One wire format is described in four places, and `registry.schema` is wrong for glam types today

**Problem.** The serializer decides how a value looks on the wire: a processor first, then the
type's own serde impl if `ReflectSerialize` is registered
(`crates/bevy_reflect/src/serde/ser/custom_serialization.rs:40-52`), then a rule per kind
(`crates/bevy_reflect/src/serde/ser/serializer.rs:267-318`), with special cases for newtypes,
`Option` and skipped fields. The deserializer states the rules a second time
(`crates/bevy_reflect/src/serde/de/deserializer.rs:371-497`). The protocol's schema exporter
states them a third time, from `TypeInfo`
(`crates/bevy_remote/src/schemas/json_schema.rs:236-407`), and `bevy_settings` a fourth time for
TOML (`crates/bevy_settings/src/lib.rs:398`, `637`). The exporter cannot see a custom serde impl:
it looks at `ReflectSerialize` only for opaque types (`json_schema.rs:393-406`) and otherwise
describes the fields.

**Cost today.** Run: for `glam::Vec3` the exported schema says `"type": "object"` with the
properties `x`, `y`, `z`, and the serializer writes `[1.0,2.0,3.0]`. `Vec3` registers `Serialize`
and `Deserialize` (`crates/bevy_reflect/src/impls/glam.rs:262`), so glam's own format wins. Every
`Transform` holds two such vectors. A tool that builds requests from the schema has them rejected
for these types. Upstream knows the weakness: three commits in two months brought the exporter in
line with the serializer by hand (`d22361ba8` #26308, `db44e0b05` #26328, `93af76a2a` #26337),
and the message of the last says that types which "have reflected fields but serialize
differently (glam vectors, `Name`)" are left out for now.

**Instead.** The lasting fix is upstream's: one function in `bevy_reflect::serde` that returns
the wire shape of a registration, used by serializer, deserializer and exporter, with types that
have their own serde impl declaring their shape. The `SerializedAs` annotation of #26337 is a
start. For the fork:

1. Change nothing in these files.
2. A fork tool that talks to the protocol takes shapes from real values, not from `type` and
   `properties`. Each schema entry carries a `default` made by the real serializer
   (`json_schema.rs:116-123`).
3. Only if such a tool is written: add a test in a new file under `crates/bevy_remote/tests/`
   that serializes the default of every registered type and compares its JSON kind with the
   schema's `type`. It fails today for the glam types, which records the gap. About 80 lines, no
   new dependency.

**Size and risk.** Nothing now.

**Upstream merges.** None. `crates/bevy_remote/src/schemas` changed in 14 commits in 12 months
and `crates/bevy_reflect/src/serde` in 7, so a fork fix here would soon conflict.

**Recommendation.** Leave it. Sure.

### 5. `bevy_remote` cannot be built without the UI stack

**Problem.** `bevy_remote` always depends on `bevy_dev_tools`
(`crates/bevy_remote/Cargo.toml:38`), for the schedule data, the inspection layer and synthetic
input. `bevy_dev_tools` always depends on `bevy_ui`, `bevy_ui_widgets`, `bevy_text`,
`bevy_sprite`, `bevy_animation`, `bevy_picking` and others
(`crates/bevy_dev_tools/Cargo.toml:36-68`). Inside the inspection layer the reason is one file:
`label_resolution.rs` imports a component from each of those crates to record that it gives an
entity its label (`crates/bevy_dev_tools/src/inspection/label_resolution.rs:3-30`, the list at
`279-380`). The registry it fills has a public method meant to be called "in the plugin that
defines the component" (`label_resolution.rs:225-227`). But a crate below `bevy_dev_tools` cannot
call it without depending on `bevy_dev_tools`, so the list sits at the top and pulls everything
in. A comment calls the plugin temporary (`label_resolution.rs:276-277`). Synthetic input needs
`bevy_ui` for its own reasons (`crates/bevy_dev_tools/src/synthetic_input.rs:32`).

**Cost today.** `cargo tree -p bevy_remote --no-default-features -e normal` lists 44 Bevy crates
and 222 crates in all. A test that calls a single protocol handler compiles all of them, and a
headless server that wants only the protocol links text shaping and UI layout.

**Instead.** The change has upstream's shape. For whoever makes it:

1. Add a `LabelDefinition(priority)` annotation to `bevy_annotations`, which has no dependencies
   (`crates/bevy_annotations/Cargo.toml`).
2. Tag each component where it is defined: `#[reflect(@LabelDefinition::LIBRARY)]`.
3. Let `LabelResolutionRegistry` fill itself from the custom attributes in the `TypeRegistry`,
   and delete the list.
4. Put synthetic input behind a feature. Then the UI crates can be optional in `bevy_dev_tools`.

**Size and risk.** About 35 one-line attributes in about 14 crates (the list has 35 entries),
about 100 lines fewer in `label_resolution.rs`, and the manifests of two crates. Public API:
`LabelResolutionPlugin` loses its content, and there is a new annotation type. Medium risk,
mostly in the feature wiring.

**Upstream merges.** Bad for a fork: a standing difference in about 14 upstream crates and in
`label_resolution.rs`, which changed in 4 commits since it was added this autumn
(`crates/bevy_dev_tools/src/inspection`: 13).

**Recommendation.** Leave it. Sure that the boundary is in the wrong place, and sure that the
fork should not be the one to move it.

### 6. Consumers work out again what the core does not say: real value or stand-in, and which primitive

**Problem.** Every consumer fills two gaps in the `bevy_reflect` model for itself.

First, a `Box<dyn PartialReflect>` may be the real value or a `Dynamic*` stand-in, and the
deserializer returns either one, depending on whether `FromReflect` happened to succeed
(`crates/bevy_reflect/src/serde/de/deserializer.rs:499-506`). So "make a real value from this"
is written again by each consumer, with its own order of attempts and its own way to give up:

- `from_reflect_with_fallback`: `FromReflect`, then `Default` and `apply`, then `FromWorld` and
  `apply` (`crates/bevy_ecs/src/reflect/mod.rs:92-160`);
- `component_clone_via_reflect`: `reflect_clone` first, then the same three
  (`crates/bevy_ecs/src/component/clone.rs:85-160`);
- `clone_reflect_value`: `reflect_clone`, then `FromReflect`, then a stand-in
  (`crates/bevy_world_serialization/src/reflect_utils.rs:11-25`);
- `clone_incomplete`: `reflect_clone`, then a stand-in, and an error only for opaque values
  (`crates/bevy_dev_tools/src/inspection/reflection_tools.rs:11-21`);
- the inspector's walk: `FromReflect`, or else it keeps the stand-in
  (`crates/bevy_inspector/src/details_panel/walk.rs:45-58`);
- the RON asset loader: an error when `ReflectFromReflect` is missing
  (`crates/bevy_asset/src/common_loaders/ron.rs:146`);
- one more in `crates/bevy_world_serialization/src/serde.rs:536`.

Second, `ReflectKind::Opaque` covers `u32`, `String` and truly opaque types alike
(`crates/bevy_reflect/src/kind.rs:58-72`), and `Option` is an ordinary enum. So consumers tell
types apart with downcast ladders and type path strings. The inspector tries about 35 concrete
types in turn to find a scalar (`walk.rs:560-659`) and knows handles and options by path prefix
(`walk.rs:414-417`). The schema exporter maps primitives by path string
(`crates/bevy_remote/src/schemas/json_schema.rs:776-785`). `Option` is recognized by the string
`core::option` in nine places in four crates
(`crates/bevy_reflect/src/serde/de/deserializer.rs:468`,
`crates/bevy_reflect/src/serde/ser/enums.rs:56`, `96`; `json_schema.rs:249`, `259`, `296`;
`crates/bevy_settings/src/lib.rs:398`, `637`; `walk.rs:365`).

The type path is also the public name on the wire, and it is the module path: no engine type
outside `bevy_reflect` fixes it with `#[type_path = "..."]`. Moving a type renames it for every
client. `17e28cded` (#25480) moved `Tonemapping` and had to edit the protocol's documentation.
The inspector hard-codes three such paths (`crates/bevy_inspector/src/remote/source.rs:47-49`).

**Cost today.** A new scalar type that the inspector should edit means a change to the ladder in
`walk.rs` and to its twin in `edit.rs`. A consumer that leaves out one of the attempts fails for
types that the others handle. Beyond the differences listed, I can name no bug.

**Instead.** This is what `bevy_reflect2` changes. Values are always real
(`Type::default` and `Type::construct_struct`, `crates/bevy_reflect2/src/ty.rs:172-179`,
`370-432`), and there is a `Primitive` kind with `Bool`, `Int`, `Float`, `Char` and `String`
(`crates/bevy_reflect2/src/kind/primitive.rs:4-22`). What exists of it so far leaves `Option` and
type paths as they are. For the fork there is one step: do not add an eighth copy. Fork code that
needs a real value from a reflected one calls `FromReflect` or
`bevy_ecs::reflect::from_reflect_with_fallback`.

**Size and risk.** Nothing.

**Upstream merges.** None.

**Recommendation.** Leave it. Sure of the duplication. That `bevy_reflect2` removes the first
gap I infer from its design; no consumer has been ported yet.

## 4. Looked at and fine

- **`bevy_reflect` is almost free of `unsafe`.** About a dozen uses outside tests, most of them in
  `ReflectFromPtr` (`crates/bevy_reflect/src/type_registry.rs:999-1093`). The safe conversions
  compare the type id first (`type_registry.rs:1000-1011`). The unchecked ones have three callers
  outside tests, all in `bevy_ecs`, and each compares the type id just before the call
  (`crates/bevy_ecs/src/world/reflect.rs:104-113`, `183-189`;
  `crates/bevy_ecs/src/entity/clone_entities.rs:67-73`).
- **`bevy_reflect2` puts its trust in one place.** Roughly 290 of its lines use `unsafe`, tests
  included, but they rest on a few promises: `unsafe trait Typed`
  (`crates/bevy_reflect2/src/ty.rs:26-35`), `Type::new` (`ty.rs:52-75`), `Struct::new`
  (`crates/bevy_reflect2/src/kind/struct_.rs:83-117`) and the derive that makes them. Half-built
  values are covered against panics by drop guards (`ty.rs:237-257`,
  `crates/bevy_reflect2/src/builtin/clone.rs:187-200`). The derive compiles in a crate with
  `#![forbid(unsafe_code)]` (run). I read this code; I did not audit it.
- **Tests need no GPU and no window.** No test in the four crates is ignored. Run here:
  `bevy_reflect2` 87 unit and 14 doc tests passed; `bevy_reflect` 273 unit and 88 doc tests
  passed, one doc test ignored.
- **Protocol handlers are plain systems**, `fn(In<Option<Value>>, &mut World) -> BrpResult`. A
  test calls them without HTTP, as the 26 tests in `builtin_methods.rs` and my scratch crate do.
- **There is one inspection layer for local and remote.** `bevy_dev_tools::inspection` serves
  the protocol's `world.inspect*` methods and the inspector's panels. The inspector uses the
  protocol's own parameter and response types (`crates/bevy_inspector/src/remote/source.rs:26-33`).
- **The inspector keeps values apart from widgets.** `walk.rs` and `edit.rs` are functions from
  reflected values to rows and back, with 5,095 lines of tests under `details_panel/tests/`.
  Depth and item counts are bounded (`crates/bevy_inspector/src/details_panel/mod.rs:75`, `80`).
- **The fork's one change here is guarded.** `ENGINE_CRATES` must name every workspace crate
  (`crates/bevy_inspector/src/observers.rs:172-242`), and a test compares it with the `crates`
  directory (`observers.rs:451-462`). Each new fork crate costs one line in an upstream file and
  cannot be forgotten.
- **The protocol is off unless asked for.** It is behind a feature that is not a default
  (`Cargo.toml:139`, `417`), only `examples/remote` adds the plugin, and it listens on
  `127.0.0.1`.
- **The `functions` feature adds enum variants** (`crates/bevy_reflect/src/kind.rs:56-57`, `220`,
  `286`, `352`), which a feature should not do. The matches in the six files outside `bevy_reflect`
  that use these enums have a wildcard arm or are `if let`, so nothing breaks today.
- **Registration by `inventory`** covers Linux, Windows and Android
  (`crates/bevy_reflect/src/lib.rs:523`), the platforms of the Vulkan work. Generic types still
  need a manual `register`.
- **A protocol method** is a name constant, a parameter struct, a handler and a registration
  call, held together by convention, and `rpc.discover` lists names only
  (`crates/bevy_remote/src/schemas/open_rpc.rs:112-122`). For 41 methods this is adequate.

## 5. Not checked

- The inspector's UI modules outside `details_panel/` and `remote/`, about 15,000 lines
  (`entity_tree.rs`, `overlay.rs`, `picking.rs`, the list panels). They fit the `ui` area better.
- The insides of `bevy_reflect/src/func` and `src/path`, and most of `src/impls`. I read their
  interfaces.
- `bevy_reflect2`: no line-by-line audit of its `unsafe` code; its macros only in outline.
- The tests of `bevy_inspector` and `bevy_remote` were not run. `bevy_inspector` needs the whole
  render stack. `cargo test -p bevy_remote` does not compile on `main`, with or without default
  features: when another crate turns on `bevy_tasks/multi_threaded` and nothing turns on
  `bevy_transform/multi_threaded`, `bevy_transform` fails with nine `E0277` errors
  (`crates/bevy_transform/src/systems.rs:118-120`). Alone it shows with
  `cargo check -p bevy_transform --features bevy_tasks/multi_threaded`. It belongs to the `app`
  or `whole` area, and it stands in the way of single-crate test runs elsewhere.
- Compile times and binary sizes are upstream's figures. I measured only the expansion of one
  struct and one enum.
- The HTTP transport and the client were read, not run.
- For point 2: whether an extract system of `ExtractPlugin::<VulkanApp>` may write to
  `MainWorld`.
- `docs/fork-divergence/` is not on `main`, so the rule of point 1 is not checked against it.
- I found no text in these files that addresses an agent.
