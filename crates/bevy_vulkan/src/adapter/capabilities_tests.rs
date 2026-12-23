//! Unit tests for naga capabilities derived from enabled features.

use ash::vk;
use bevy_vulkan_rhi::capabilities::feature_set::FeatureSet;
use bevy_vulkan_rhi::device_request::baseline_features;
use naga::valid::Capabilities as Caps;

use super::capabilities::{naga_capabilities, ALWAYS};

#[test]
fn the_baseline_gets_only_what_vulkan_always_offers() {
    assert_eq!(naga_capabilities(&baseline_features()), ALWAYS);
    assert!(ALWAYS.contains(Caps::IMMEDIATES | Caps::EARLY_DEPTH_TEST));
    assert!(!ALWAYS.intersects(Caps::FLOAT64 | Caps::MULTIVIEW | Caps::RAY_QUERY));
}

#[test]
fn each_feature_adds_its_capability() {
    let mut core = FeatureSet::default();
    core.enable_core(|f| {
        f.shader_float64(true)
            .shader_int64(true)
            .image_cube_array(true)
            .dual_src_blend(true)
    });
    let capabilities = naga_capabilities(&core);
    assert!(capabilities.contains(
        Caps::FLOAT64 | Caps::SHADER_INT64 | Caps::CUBE_ARRAY_TEXTURES | Caps::DUAL_SOURCE_BLENDING
    ));
    assert!(!capabilities.contains(Caps::MULTIVIEW));

    let mut vulkan11 = FeatureSet::default();
    vulkan11.enable(|f: vk::PhysicalDeviceVulkan11Features| {
        f.multiview(true).shader_draw_parameters(true)
    });
    assert!(naga_capabilities(&vulkan11).contains(Caps::MULTIVIEW | Caps::DRAW_INDEX));

    let mut indexing = FeatureSet::default();
    indexing.enable(|f: vk::PhysicalDeviceVulkan12Features| {
        f.shader_sampled_image_array_non_uniform_indexing(true)
    });
    assert!(naga_capabilities(&indexing)
        .contains(Caps::TEXTURE_AND_SAMPLER_BINDING_ARRAY_NON_UNIFORM_INDEXING));
}

#[test]
fn vulkan_1_1_features_can_come_from_their_own_structs() {
    let mut features = baseline_features();
    features.enable_core(|f| f.shader_int16(true));
    features.enable(|f: vk::PhysicalDeviceMultiviewFeatures| f.multiview(true));
    features
        .enable(|f: vk::PhysicalDeviceShaderDrawParametersFeatures| f.shader_draw_parameters(true));
    features.enable(|f: vk::PhysicalDevice16BitStorageFeatures| {
        f.storage_buffer16_bit_access(true)
            .uniform_and_storage_buffer16_bit_access(true)
    });
    assert_eq!(
        naga_capabilities(&features),
        ALWAYS | Caps::MULTIVIEW | Caps::DRAW_INDEX | Caps::SHADER_INT16
    );
}

#[test]
fn half_floats_need_shader_support_and_16_bit_storage() {
    let mut float16 = FeatureSet::default();
    float16.enable(|f: vk::PhysicalDeviceVulkan12Features| f.shader_float16(true));
    assert!(!naga_capabilities(&float16).contains(Caps::SHADER_FLOAT16));
    float16.enable(|f: vk::PhysicalDeviceVulkan11Features| {
        f.storage_buffer16_bit_access(true)
            .uniform_and_storage_buffer16_bit_access(true)
    });
    assert!(naga_capabilities(&float16).contains(Caps::SHADER_FLOAT16));
}

#[test]
fn short_integers_need_shader_support_and_16_bit_storage() {
    let mut int16 = FeatureSet::default();
    int16.enable_core(|f| f.shader_int16(true));
    assert!(!naga_capabilities(&int16).contains(Caps::SHADER_INT16));
    int16.enable(|f: vk::PhysicalDeviceVulkan11Features| {
        f.storage_buffer16_bit_access(true)
            .uniform_and_storage_buffer16_bit_access(true)
    });
    assert!(naga_capabilities(&int16).contains(Caps::SHADER_INT16));
}

#[test]
fn long_atomics_need_buffer_and_workgroup_support() {
    let atomics = Caps::SHADER_INT64_ATOMIC_MIN_MAX | Caps::SHADER_INT64_ATOMIC_ALL_OPS;
    let mut int64 = FeatureSet::default();
    int64.enable(|f: vk::PhysicalDeviceVulkan12Features| f.shader_buffer_int64_atomics(true));
    assert!(!naga_capabilities(&int64).intersects(atomics));
    int64.enable(|f: vk::PhysicalDeviceVulkan12Features| f.shader_shared_int64_atomics(true));
    assert!(naga_capabilities(&int64).contains(atomics));
}
