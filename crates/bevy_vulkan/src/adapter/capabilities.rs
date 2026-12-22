//! What naga may use, from the device's enabled features, so a shader using
//! something the device can't run fails here instead of reaching the driver.

use ash::vk;
use bevy_vulkan_rhi::capabilities::feature_set::FeatureSet;
use naga::back::spv::Capability;
use naga::valid::Capabilities as Caps;
use naga::FastHashSet;

/// What every Vulkan 1.3 device runs: push constants, early depth tests,
/// 32-bit storage image atomics, linear interpolation and the coherent and
/// volatile memory decorations.
pub const ALWAYS: Caps = Caps::IMMEDIATES
    .union(Caps::EARLY_DEPTH_TEST)
    .union(Caps::TEXTURE_ATOMIC)
    .union(Caps::LINEAR_INTERPOLATION)
    .union(Caps::MEMORY_DECORATION_COHERENT)
    .union(Caps::MEMORY_DECORATION_VOLATILE);

/// SPIR-V capabilities every Vulkan 1.3 device accepts.
const SPIRV_ALWAYS: [Capability; 9] = [
    Capability::Shader,
    Capability::Matrix,
    Capability::Sampled1D,
    Capability::Image1D,
    Capability::ImageQuery,
    Capability::DerivativeControl,
    Capability::StorageImageExtendedFormats,
    Capability::StorageImageWriteWithoutFormat,
    Capability::ShaderNonUniform,
];

/// SPIR-V capabilities that need a Vulkan feature, and the feature. One
/// listed twice needs either.
const SPIRV_BY_FEATURE: [(Capability, &str); 19] = [
    (Capability::SampledCubeArray, "imageCubeArray"),
    (Capability::ImageCubeArray, "imageCubeArray"),
    (Capability::SampleRateShading, "sampleRateShading"),
    (Capability::MultiView, "multiview"),
    (Capability::Geometry, "geometryShader"),
    (Capability::Tessellation, "tessellationShader"),
    (Capability::Int8, "shaderInt8"),
    (Capability::Int16, "shaderInt16"),
    (Capability::Int64, "shaderInt64"),
    (Capability::Int64Atomics, "shaderBufferInt64Atomics"),
    (Capability::Int64Atomics, "shaderSharedInt64Atomics"),
    (Capability::Float16, "shaderFloat16"),
    (Capability::Float64, "shaderFloat64"),
    (Capability::ClipDistance, "shaderClipDistance"),
    (Capability::CullDistance, "shaderCullDistance"),
    (Capability::DrawParameters, "shaderDrawParameters"),
    (Capability::RuntimeDescriptorArray, "runtimeDescriptorArray"),
    (Capability::DotProduct, "shaderIntegerDotProduct"),
    (
        Capability::DotProductInput4x8BitPacked,
        "shaderIntegerDotProduct",
    ),
];

/// What a device's shaders may use, from its enabled features.
#[derive(Clone, Debug)]
pub struct ShaderSupport {
    /// What naga's validation lets a shader use.
    pub validation: Caps,
    /// What the SPIR-V naga writes may declare. naga works around some
    /// missing ones, and refuses a shader that needs another.
    pub spirv: FastHashSet<Capability>,
    /// Whether 16-bit shader inputs and outputs may stay 16-bit; naga
    /// widens them to 32 bits otherwise.
    pub storage_input_output_16: bool,
}

impl ShaderSupport {
    /// What `features` allow.
    pub fn new(features: &FeatureSet) -> Self {
        let by_feature = SPIRV_BY_FEATURE
            .into_iter()
            .filter(|(_, feature)| features.is_on(feature))
            .map(|(capability, _)| capability);
        Self {
            validation: naga_capabilities(features),
            spirv: SPIRV_ALWAYS.into_iter().chain(by_feature).collect(),
            storage_input_output_16: features.is_on("storageInputOutput16"),
        }
    }
}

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
    // naga declares 16-bit buffer access for any 16-bit type.
    let storage16 =
        on(v11.storage_buffer16_bit_access) && on(v11.uniform_and_storage_buffer16_bit_access);
    let table = [
        (Caps::FLOAT64, on(core.shader_float64)),
        (Caps::SHADER_INT64, on(core.shader_int64)),
        (Caps::SHADER_INT16, on(core.shader_int16) && storage16),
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
        (Caps::SHADER_FLOAT16, on(v12.shader_float16) && storage16),
        (
            Caps::SHADER_INT64_ATOMIC_MIN_MAX | Caps::SHADER_INT64_ATOMIC_ALL_OPS,
            // naga's capability covers buffers and workgroup variables alike.
            on(v12.shader_buffer_int64_atomics) && on(v12.shader_shared_int64_atomics),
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
