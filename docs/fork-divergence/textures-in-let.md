# Textures in `let`

**Files:** `pbr_fragment.wesl`, `pbr_prepass.wesl` and `pbr_prepass_functions.wesl` in `crates/bevy_pbr/src/render/`,
`crates/bevy_pbr/src/light_probe/irradiance_volume.wesl`,
`assets/shaders/bindless_material.wesl` and `assets/shaders/custom_material_2d_bindless.wesl`.

## What differs

Upstream gives names to textures and samplers with `let`, once with `BINDLESS` and once without, and then samples them.
Here, each sample names its texture and sampler directly, so there is one for each combination of `BINDLESS` and `MESHLET_MESH_MATERIAL_PASS`.
In `irradiance_volume.wesl`, that is one for each case of `MULTIPLE_LIGHT_PROBES_IN_ARRAY`, and the size of the atlas is read once instead of twice.

## Why

WGSL only allows a texture or sampler in `let` if the browser has the language extension [`texture_and_sampler_let`](https://www.w3.org/TR/WGSL/#language_extension-texture_and_sampler_let).
Safari 27 doesn't have it. With WebGPU, it rejects the shader of every `StandardMaterial` on a mesh with UVs, and Bevy quits.
Native builds and WebGL2 aren't affected, since `naga` reads the shaders there.

## In a merge

- Upstream's [pull request 26780](https://github.com/bevyengine/bevy/pull/26780) changes the three files in `render/` in the same way. If it is merged, take upstream's version of those.
- If upstream adds a texture with `let` to any shader, name it directly. `naga` and Chromium accept it. Only the job `safari` in `web-graphics.yml` finds it, and only in shaders that its examples use, such as those of `StandardMaterial`.

## Goes away when

Upstream no longer does this in any of the files, WESL replaces such a `let` by itself, or the oldest Safari to support has `texture_and_sampler_let`.
WebKit's main branch has it, but Safari 27.2 doesn't.
