//! `vkCreateDevice`'s rules that tie enabled features to extensions and to
//! each other.

use core::ffi::CStr;

use ash::vk;

use crate::capabilities::feature_set::FeatureSet;

type EnableVulkan12 =
    fn(vk::PhysicalDeviceVulkan12Features<'static>) -> vk::PhysicalDeviceVulkan12Features<'static>;

/// Extensions Vulkan 1.2 made features of. Enabling one by name needs its
/// feature on when `VkPhysicalDeviceVulkan12Features` is chained, as it
/// always is (VUID-VkDeviceCreateInfo-ppEnabledExtensionNames-02831 to
/// -02835).
const VULKAN_12_FEATURES: [(&CStr, EnableVulkan12); 5] = [
    (ash::khr::draw_indirect_count::NAME, |f| {
        f.draw_indirect_count(true)
    }),
    (ash::khr::sampler_mirror_clamp_to_edge::NAME, |f| {
        f.sampler_mirror_clamp_to_edge(true)
    }),
    (ash::ext::descriptor_indexing::NAME, |f| {
        f.descriptor_indexing(true)
    }),
    (ash::ext::sampler_filter_minmax::NAME, |f| {
        f.sampler_filter_minmax(true)
    }),
    (ash::ext::shader_viewport_index_layer::NAME, |f| {
        f.shader_output_viewport_index(true)
            .shader_output_layer(true)
    }),
];

/// Features that need another one, with what turns that one on
/// (VUID-VkDeviceCreateInfo-None-04896 to -04898 and
/// -sparseImageFloat32AtomicMinMax-04975).
const NEEDED_FEATURES: [(&str, fn(&mut FeatureSet)); 4] = [
    ("sparseImageInt64Atomics", |features| {
        features.enable(|f: vk::PhysicalDeviceShaderImageAtomicInt64FeaturesEXT| {
            f.shader_image_int64_atomics(true)
        });
    }),
    ("sparseImageFloat32Atomics", |features| {
        features.enable(|f: vk::PhysicalDeviceShaderAtomicFloatFeaturesEXT| {
            f.shader_image_float32_atomics(true)
        });
    }),
    ("sparseImageFloat32AtomicAdd", |features| {
        features.enable(|f: vk::PhysicalDeviceShaderAtomicFloatFeaturesEXT| {
            f.shader_image_float32_atomic_add(true)
        });
    }),
    ("sparseImageFloat32AtomicMinMax", |features| {
        features.enable(|f: vk::PhysicalDeviceShaderAtomicFloat2FeaturesEXT| {
            f.shader_image_float32_atomic_min_max(true)
        });
    }),
];

/// Extensions and features that can't be enabled together
/// (VUID-VkDeviceCreateInfo-ppEnabledExtensionNames-03328, -None-08095,
/// -shadingRateImage-04478 to -04480 and -fragmentDensityMap-04481 to
/// -04483).
const EXCLUSIVE: [(&str, &str); 8] = [
    (
        "VK_KHR_buffer_device_address",
        "VK_EXT_buffer_device_address",
    ),
    ("descriptorBuffer", "VK_AMD_shader_fragment_mask"),
    ("shadingRateImage", "pipelineFragmentShadingRate"),
    ("shadingRateImage", "primitiveFragmentShadingRate"),
    ("shadingRateImage", "attachmentFragmentShadingRate"),
    ("fragmentDensityMap", "pipelineFragmentShadingRate"),
    ("fragmentDensityMap", "primitiveFragmentShadingRate"),
    ("fragmentDensityMap", "attachmentFragmentShadingRate"),
];

/// Turns on the features that `extensions` and the features already on need.
pub(crate) fn enable_needed_features(features: &mut FeatureSet, extensions: &[&CStr]) {
    for (extension, enable) in VULKAN_12_FEATURES {
        if extensions.contains(&extension) {
            features.enable(enable);
        }
    }
    // VUID-VkDeviceCreateInfo-ppEnabledExtensionNames-04476.
    if extensions.contains(&ash::khr::shader_draw_parameters::NAME)
        && features
            .get::<vk::PhysicalDeviceVulkan11Features>()
            .is_some()
    {
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.shader_draw_parameters(true));
    }
    for (feature, enable) in NEEDED_FEATURES {
        if features.is_on(feature) {
            enable(features);
        }
    }
}

/// The first two of `features` and `extensions` that can't be enabled
/// together, if any.
pub(crate) fn exclusive_pair(
    features: &FeatureSet,
    extensions: &[&CStr],
) -> Option<(&'static str, &'static str)> {
    // VUID-VkDeviceCreateInfo-pNext-04748. The extension's own struct has a
    // member of the same name, which is fine.
    let core_addresses = features
        .get::<vk::PhysicalDeviceVulkan12Features>()
        .is_some_and(|f| f.buffer_device_address == vk::TRUE);
    if core_addresses && extensions.contains(&ash::ext::buffer_device_address::NAME) {
        return Some(("bufferDeviceAddress", "VK_EXT_buffer_device_address"));
    }
    let is_on = |name: &str| {
        features.is_on(name)
            || extensions
                .iter()
                .any(|extension| extension.to_bytes() == name.as_bytes())
    };
    EXCLUSIVE
        .into_iter()
        .find(|(first, second)| is_on(first) && is_on(second))
}

/// `robustBufferAccess` and a feature that updates buffers after binding,
/// if both are on and the device's `robustBufferAccessUpdateAfterBind`,
/// `updates_stay_robust`, doesn't allow it
/// (VUID-VkDeviceCreateInfo-robustBufferAccess-10247).
pub(crate) fn unrobust_update(
    features: &FeatureSet,
    updates_stay_robust: bool,
) -> Option<(&'static str, &'static str)> {
    const BUFFER_UPDATES: [&str; 4] = [
        "descriptorBindingUniformBufferUpdateAfterBind",
        "descriptorBindingStorageBufferUpdateAfterBind",
        "descriptorBindingUniformTexelBufferUpdateAfterBind",
        "descriptorBindingStorageTexelBufferUpdateAfterBind",
    ];
    if updates_stay_robust || !features.is_on("robustBufferAccess") {
        return None;
    }
    BUFFER_UPDATES
        .into_iter()
        .find(|update| features.is_on(update))
        .map(|update| ("robustBufferAccess", update))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needed(extensions: &[&CStr], mut features: FeatureSet) -> FeatureSet {
        enable_needed_features(&mut features, extensions);
        features
    }

    #[test]
    fn a_promoted_extension_turns_its_feature_on() {
        let cases: [(&CStr, &[&str]); 5] = [
            (ash::khr::draw_indirect_count::NAME, &["drawIndirectCount"]),
            (
                ash::khr::sampler_mirror_clamp_to_edge::NAME,
                &["samplerMirrorClampToEdge"],
            ),
            (ash::ext::descriptor_indexing::NAME, &["descriptorIndexing"]),
            (
                ash::ext::sampler_filter_minmax::NAME,
                &["samplerFilterMinmax"],
            ),
            (
                ash::ext::shader_viewport_index_layer::NAME,
                &["shaderOutputViewportIndex", "shaderOutputLayer"],
            ),
        ];
        for (extension, members) in cases {
            let features = needed(&[extension], FeatureSet::default());
            for member in members {
                assert!(features.is_on(member), "{extension:?}: {member}");
            }
        }
        assert_eq!(needed(&[], FeatureSet::default()), FeatureSet::default());
    }

    #[test]
    fn draw_parameters_are_turned_on_only_in_a_struct_already_held() {
        let extensions = [ash::khr::shader_draw_parameters::NAME];
        assert_eq!(
            needed(&extensions, FeatureSet::default()),
            FeatureSet::default()
        );
        let mut features = FeatureSet::default();
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
        assert!(needed(&extensions, features).is_on("shaderDrawParameters"));
    }

    #[test]
    fn sparse_image_atomics_turn_on_image_atomics() {
        let mut features = FeatureSet::default();
        features.enable(|f: vk::PhysicalDeviceShaderImageAtomicInt64FeaturesEXT| {
            f.sparse_image_int64_atomics(true)
        });
        features.enable(|f: vk::PhysicalDeviceShaderAtomicFloatFeaturesEXT| {
            f.sparse_image_float32_atomics(true)
                .sparse_image_float32_atomic_add(true)
        });
        features.enable(|f: vk::PhysicalDeviceShaderAtomicFloat2FeaturesEXT| {
            f.sparse_image_float32_atomic_min_max(true)
        });
        let features = needed(&[], features);
        for member in [
            "shaderImageInt64Atomics",
            "shaderImageFloat32Atomics",
            "shaderImageFloat32AtomicAdd",
            "shaderImageFloat32AtomicMinMax",
        ] {
            assert!(features.is_on(member), "{member}");
        }
    }

    #[test]
    fn names_features_that_exclude_each_other() {
        let mut features = FeatureSet::default();
        features
            .enable(|f: vk::PhysicalDeviceShadingRateImageFeaturesNV| f.shading_rate_image(true));
        assert_eq!(exclusive_pair(&features, &[]), None);
        features.enable(|f: vk::PhysicalDeviceFragmentShadingRateFeaturesKHR| {
            f.primitive_fragment_shading_rate(true)
        });
        assert_eq!(
            exclusive_pair(&features, &[]),
            Some(("shadingRateImage", "primitiveFragmentShadingRate"))
        );
    }

    #[test]
    fn robust_access_may_exclude_buffers_updated_after_binding() {
        let mut features = FeatureSet::default();
        features.enable(|f: vk::PhysicalDeviceVulkan12Features| {
            f.descriptor_binding_storage_buffer_update_after_bind(true)
        });
        assert_eq!(unrobust_update(&features, false), None);
        features.enable_core(|f| f.robust_buffer_access(true));
        assert_eq!(
            unrobust_update(&features, false),
            Some((
                "robustBufferAccess",
                "descriptorBindingStorageBufferUpdateAfterBind"
            ))
        );
        assert_eq!(unrobust_update(&features, true), None);

        let mut images = FeatureSet::default();
        images.enable_core(|f| f.robust_buffer_access(true));
        images.enable(|f: vk::PhysicalDeviceVulkan12Features| {
            f.descriptor_binding_sampled_image_update_after_bind(true)
        });
        assert_eq!(unrobust_update(&images, false), None);
    }

    #[test]
    fn only_one_kind_of_buffer_address_is_enabled() {
        let (khr, ext) = (
            ash::khr::buffer_device_address::NAME,
            ash::ext::buffer_device_address::NAME,
        );
        let mut features = FeatureSet::default();
        assert_eq!(
            exclusive_pair(&features, &[khr, ext]),
            Some((
                "VK_KHR_buffer_device_address",
                "VK_EXT_buffer_device_address"
            ))
        );
        features.enable(|f: vk::PhysicalDeviceBufferDeviceAddressFeaturesEXT| {
            f.buffer_device_address(true)
        });
        assert_eq!(exclusive_pair(&features, &[ext]), None);
        features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
        assert_eq!(
            exclusive_pair(&features, &[ext]),
            Some(("bufferDeviceAddress", "VK_EXT_buffer_device_address"))
        );
    }
}
