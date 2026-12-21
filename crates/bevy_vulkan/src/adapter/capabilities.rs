//! naga validation capabilities from the device's enabled features, so a
//! shader using something the device can't run fails validation instead
//! of reaching the driver.

use ash::vk;
use bevy_vulkan_rhi::capabilities::feature_set::FeatureSet;
use naga::valid::Capabilities as Caps;

/// What every Vulkan 1.3 device runs: push constants, early depth tests,
/// 32-bit storage image atomics, linear interpolation and the coherent and
/// volatile memory decorations.
pub const ALWAYS: Caps = Caps::IMMEDIATES
    .union(Caps::EARLY_DEPTH_TEST)
    .union(Caps::TEXTURE_ATOMIC)
    .union(Caps::LINEAR_INTERPOLATION)
    .union(Caps::MEMORY_DECORATION_COHERENT)
    .union(Caps::MEMORY_DECORATION_VOLATILE);

/// [`ALWAYS`], plus each capability whose Vulkan features are enabled.
/// Subgroups, ray tracing, mesh shading and the other extension features
/// stay off until the work that wraps them derives them too.
pub fn naga_capabilities(features: &FeatureSet) -> Caps {
    let core = features.core();
    let v11 = features
        .get::<vk::PhysicalDeviceVulkan11Features>()
        .unwrap_or_default();
    let v12 = features
        .get::<vk::PhysicalDeviceVulkan12Features>()
        .unwrap_or_default();
    let on = |flag: vk::Bool32| flag == vk::TRUE;
    let table = [
        (Caps::FLOAT64, on(core.shader_float64)),
        (Caps::SHADER_INT64, on(core.shader_int64)),
        (Caps::SHADER_INT16, on(core.shader_int16)),
        (Caps::PRIMITIVE_INDEX, on(core.geometry_shader)),
        (Caps::CLIP_DISTANCES, on(core.shader_clip_distance)),
        (Caps::CULL_DISTANCE, on(core.shader_cull_distance)),
        (
            Caps::STORAGE_TEXTURE_16BIT_NORM_FORMATS,
            on(core.shader_storage_image_extended_formats),
        ),
        (Caps::MULTISAMPLED_SHADING, on(core.sample_rate_shading)),
        (Caps::DUAL_SOURCE_BLENDING, on(core.dual_src_blend)),
        (Caps::CUBE_ARRAY_TEXTURES, on(core.image_cube_array)),
        (
            Caps::TEXTURE_AND_SAMPLER_BINDING_ARRAY,
            on(core.shader_sampled_image_array_dynamic_indexing),
        ),
        (
            Caps::BUFFER_BINDING_ARRAY,
            on(core.shader_uniform_buffer_array_dynamic_indexing),
        ),
        (
            Caps::STORAGE_TEXTURE_BINDING_ARRAY,
            on(core.shader_storage_image_array_dynamic_indexing),
        ),
        (
            Caps::STORAGE_BUFFER_BINDING_ARRAY,
            on(core.shader_storage_buffer_array_dynamic_indexing),
        ),
        (Caps::MULTIVIEW, on(v11.multiview)),
        (Caps::DRAW_INDEX, on(v11.shader_draw_parameters)),
        (
            Caps::SHADER_FLOAT16,
            on(v12.shader_float16)
                && on(v11.storage_buffer16_bit_access)
                && on(v11.uniform_and_storage_buffer16_bit_access),
        ),
        (
            Caps::SHADER_INT64_ATOMIC_MIN_MAX | Caps::SHADER_INT64_ATOMIC_ALL_OPS,
            on(v12.shader_buffer_int64_atomics),
        ),
        (
            Caps::TEXTURE_AND_SAMPLER_BINDING_ARRAY_NON_UNIFORM_INDEXING,
            on(v12.shader_sampled_image_array_non_uniform_indexing),
        ),
        (
            Caps::BUFFER_BINDING_ARRAY_NON_UNIFORM_INDEXING,
            on(v12.shader_uniform_buffer_array_non_uniform_indexing),
        ),
        (
            Caps::STORAGE_TEXTURE_BINDING_ARRAY_NON_UNIFORM_INDEXING,
            on(v12.shader_storage_image_array_non_uniform_indexing),
        ),
        (
            Caps::STORAGE_BUFFER_BINDING_ARRAY_NON_UNIFORM_INDEXING,
            on(v12.shader_storage_buffer_array_non_uniform_indexing),
        ),
    ];
    table
        .iter()
        .filter(|(_, enabled)| *enabled)
        .fold(ALWAYS, |caps, (flag, _)| caps | *flag)
}
