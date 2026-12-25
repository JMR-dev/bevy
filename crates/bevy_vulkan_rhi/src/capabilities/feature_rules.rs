//! `vkCreateDevice`'s rules that tie enabled features to extensions and to
//! each other.

use core::ffi::CStr;

use ash::vk;

use crate::capabilities::capability::{Capability, Feature};
use crate::capabilities::feature_set::FeatureSet;
use crate::capabilities::resolver::ResolvedExtensions;

type EnableVulkan12 =
    fn(vk::PhysicalDeviceVulkan12Features<'static>) -> vk::PhysicalDeviceVulkan12Features<'static>;

/// Extensions Vulkan 1.2 made features of. Enabling one by name needs its
/// feature on when `VkPhysicalDeviceVulkan12Features` is chained, as it
/// always is (VUID-VkDeviceCreateInfo-ppEnabledExtensionNames-02831 to
/// -02835). Where core stands in for one, only the feature provides it.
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

/// Features that need another one of the same struct
/// (VUID-VkDeviceCreateInfo-None-04896 to -04898,
/// -sparseImageFloat32AtomicMinMax-04975,
/// VUID-VkPhysicalDeviceMultiviewFeatures-multiviewGeometryShader-00580,
/// -multiviewTessellationShader-00581,
/// VUID-VkPhysicalDeviceVariablePointersFeatures-variablePointers-01431 and
/// VUID-VkPhysicalDeviceRayTracingPipelineFeaturesKHR-rayTracingPipelineShaderGroupHandleCaptureReplayMixed-03575).
const NEEDED_BESIDE: [(Feature, Feature); 8] = [
    (
        Feature::SPARSE_IMAGE_INT64_ATOMICS,
        Feature::SHADER_IMAGE_INT64_ATOMICS,
    ),
    (
        Feature::SPARSE_IMAGE_FLOAT32_ATOMICS,
        Feature::SHADER_IMAGE_FLOAT32_ATOMICS,
    ),
    (
        Feature::SPARSE_IMAGE_FLOAT32_ATOMIC_ADD,
        Feature::SHADER_IMAGE_FLOAT32_ATOMIC_ADD,
    ),
    (
        Feature::SPARSE_IMAGE_FLOAT32_ATOMIC_MIN_MAX,
        Feature::SHADER_IMAGE_FLOAT32_ATOMIC_MIN_MAX,
    ),
    (Feature::MULTIVIEW_GEOMETRY_SHADER, Feature::MULTIVIEW),
    (Feature::MULTIVIEW_TESSELLATION_SHADER, Feature::MULTIVIEW),
    (
        Feature::VARIABLE_POINTERS,
        Feature::VARIABLE_POINTERS_STORAGE_BUFFER,
    ),
    (
        Feature::RAY_TRACING_PIPELINE_SHADER_GROUP_HANDLE_CAPTURE_REPLAY_MIXED,
        Feature::RAY_TRACING_PIPELINE_SHADER_GROUP_HANDLE_CAPTURE_REPLAY,
    ),
];

/// Features that need one of another struct, with what turns that one on
/// (VUID-VkPhysicalDeviceRobustness2FeaturesKHR-robustBufferAccess2-04000,
/// VUID-VkPhysicalDeviceMeshShaderFeaturesEXT-multiviewMeshShader-07032 and
/// -primitiveFragmentShadingRateMeshShader-07033).
const NEEDED_ELSEWHERE: [(Feature, fn(&mut FeatureSet)); 3] = [
    (Feature::ROBUST_BUFFER_ACCESS2, |features| {
        features.enable_core(|f| f.robust_buffer_access(true));
    }),
    (Feature::MULTIVIEW_MESH_SHADER, enable_multiview),
    (
        Feature::PRIMITIVE_FRAGMENT_SHADING_RATE_MESH_SHADER,
        |features| {
            features.enable(|f: vk::PhysicalDeviceFragmentShadingRateFeaturesKHR| {
                f.primitive_fragment_shading_rate(true)
            });
        },
    ),
];

/// Turns multiview on in the Vulkan 1.1 struct if `features` holds that, or
/// in the feature's own, which can't be chained with it.
fn enable_multiview(features: &mut FeatureSet) {
    if features
        .get::<vk::PhysicalDeviceVulkan11Features>()
        .is_some()
    {
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    } else {
        features.enable(|f: vk::PhysicalDeviceMultiviewFeatures| f.multiview(true));
    }
}

/// Extensions and features that can't be enabled together
/// (VUID-VkDeviceCreateInfo-ppEnabledExtensionNames-03328, -None-08095,
/// -shadingRateImage-04478 to -04480 and -fragmentDensityMap-04481 to
/// -04483).
const EXCLUSIVE: [(Capability, Capability); 8] = [
    (
        Capability::Extension(ash::khr::buffer_device_address::NAME),
        Capability::Extension(ash::ext::buffer_device_address::NAME),
    ),
    (
        Capability::Feature(Feature::DESCRIPTOR_BUFFER),
        Capability::Extension(ash::amd::shader_fragment_mask::NAME),
    ),
    (
        Capability::Feature(Feature::SHADING_RATE_IMAGE),
        Capability::Feature(Feature::PIPELINE_FRAGMENT_SHADING_RATE),
    ),
    (
        Capability::Feature(Feature::SHADING_RATE_IMAGE),
        Capability::Feature(Feature::PRIMITIVE_FRAGMENT_SHADING_RATE),
    ),
    (
        Capability::Feature(Feature::SHADING_RATE_IMAGE),
        Capability::Feature(Feature::ATTACHMENT_FRAGMENT_SHADING_RATE),
    ),
    (
        Capability::Feature(Feature::FRAGMENT_DENSITY_MAP),
        Capability::Feature(Feature::PIPELINE_FRAGMENT_SHADING_RATE),
    ),
    (
        Capability::Feature(Feature::FRAGMENT_DENSITY_MAP),
        Capability::Feature(Feature::PRIMITIVE_FRAGMENT_SHADING_RATE),
    ),
    (
        Capability::Feature(Feature::FRAGMENT_DENSITY_MAP),
        Capability::Feature(Feature::ATTACHMENT_FRAGMENT_SHADING_RATE),
    ),
];

/// Turns on the features that `extensions` and the features already on need.
pub(crate) fn enable_needed_features(features: &mut FeatureSet, extensions: &ResolvedExtensions) {
    for (extension, enable) in VULKAN_12_FEATURES {
        if extensions.enabled.contains(&extension) || extensions.in_core.contains(&extension) {
            features.enable(enable);
        }
    }
    enable_draw_parameters(features, extensions);
    for (feature, needed) in NEEDED_BESIDE {
        features.enable_beside(feature, needed);
    }
    for (feature, enable) in NEEDED_ELSEWHERE {
        if features.has(feature) {
            enable(features);
        }
    }
}

/// Turns on `shaderDrawParameters` where `VK_KHR_shader_draw_parameters`
/// needs it: in the Vulkan 1.1 struct if `features` holds that
/// (VUID-VkDeviceCreateInfo-ppEnabledExtensionNames-04476), and in its own
/// where core stands in for the extension, which has no feature itself.
fn enable_draw_parameters(features: &mut FeatureSet, extensions: &ResolvedExtensions) {
    let name = ash::khr::shader_draw_parameters::NAME;
    let in_core = extensions.in_core.contains(&name);
    if !in_core && !extensions.enabled.contains(&name) {
        return;
    }
    if features
        .get::<vk::PhysicalDeviceVulkan11Features>()
        .is_some()
    {
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.shader_draw_parameters(true));
    } else if in_core {
        features.enable(|f: vk::PhysicalDeviceShaderDrawParametersFeatures| {
            f.shader_draw_parameters(true)
        });
    }
}

/// The first two of `features`, `extensions` and the Vulkan version that
/// can't be enabled together, if any. Every device here has Vulkan 1.3.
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
    // VUID-VkDeviceCreateInfo-ppEnabledExtensionNames-01840. Vulkan 1.1 has
    // negative viewport heights of its own.
    if extensions.contains(&ash::amd::negative_viewport_height::NAME) {
        return Some(("VK_AMD_negative_viewport_height", "Vulkan 1.1"));
    }
    let has = |capability: Capability| match capability {
        Capability::Feature(feature) => features.has(feature),
        Capability::Extension(name) => extensions.contains(&name),
    };
    EXCLUSIVE
        .into_iter()
        .find(|&(first, second)| has(first) && has(second))
        .map(|(first, second)| (first.name(), second.name()))
}

/// `robustBufferAccess` and a feature that updates buffers after binding,
/// if both are on and the device's `robustBufferAccessUpdateAfterBind`,
/// `updates_stay_robust`, doesn't allow it
/// (VUID-VkDeviceCreateInfo-robustBufferAccess-10247).
pub(crate) fn unrobust_update(
    features: &FeatureSet,
    updates_stay_robust: bool,
) -> Option<(&'static str, &'static str)> {
    const BUFFER_UPDATES: [Feature; 4] = [
        Feature::DESCRIPTOR_BINDING_UNIFORM_BUFFER_UPDATE_AFTER_BIND,
        Feature::DESCRIPTOR_BINDING_STORAGE_BUFFER_UPDATE_AFTER_BIND,
        Feature::DESCRIPTOR_BINDING_UNIFORM_TEXEL_BUFFER_UPDATE_AFTER_BIND,
        Feature::DESCRIPTOR_BINDING_STORAGE_TEXEL_BUFFER_UPDATE_AFTER_BIND,
    ];
    let robust = Feature::ROBUST_BUFFER_ACCESS;
    if updates_stay_robust || !features.has(robust) {
        return None;
    }
    BUFFER_UPDATES
        .into_iter()
        .find(|update| features.has(*update))
        .map(|update| (robust.name(), update.name()))
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    fn needed(extensions: &[&'static CStr], mut features: FeatureSet) -> FeatureSet {
        let extensions = ResolvedExtensions {
            enabled: extensions.to_vec(),
            in_core: Vec::new(),
        };
        enable_needed_features(&mut features, &extensions);
        features
    }

    #[test]
    fn a_promoted_extension_turns_its_feature_on() {
        let cases: [(&'static CStr, &[&str]); 5] = [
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
    fn a_feature_turns_on_the_one_it_needs() {
        let cases: [(&str, fn(&mut FeatureSet)); 7] = [
            ("robustBufferAccess", |features| {
                features.enable(|f: vk::PhysicalDeviceRobustness2FeaturesEXT| {
                    f.robust_buffer_access2(true)
                });
            }),
            ("multiview", |features| {
                features.enable(|f: vk::PhysicalDeviceMultiviewFeatures| {
                    f.multiview_geometry_shader(true)
                });
            }),
            ("multiview", |features| {
                features.enable(|f: vk::PhysicalDeviceVulkan11Features| {
                    f.multiview_tessellation_shader(true)
                });
            }),
            ("variablePointersStorageBuffer", |features| {
                features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.variable_pointers(true));
            }),
            (
                "rayTracingPipelineShaderGroupHandleCaptureReplay",
                |features| {
                    features.enable(|f: vk::PhysicalDeviceRayTracingPipelineFeaturesKHR| {
                        f.ray_tracing_pipeline_shader_group_handle_capture_replay_mixed(true)
                    });
                },
            ),
            ("multiview", |features| {
                features.enable(|f: vk::PhysicalDeviceMeshShaderFeaturesEXT| {
                    f.multiview_mesh_shader(true)
                });
            }),
            ("primitiveFragmentShadingRate", |features| {
                features.enable(|f: vk::PhysicalDeviceMeshShaderFeaturesEXT| {
                    f.primitive_fragment_shading_rate_mesh_shader(true)
                });
            }),
        ];
        for (member, enable) in cases {
            let mut features = FeatureSet::default();
            enable(&mut features);
            let features = needed(&[], features);
            assert!(features.is_on(member), "{member}: {features:?}");
            assert_eq!(features.conflicts(), []);
        }
    }

    #[test]
    fn multiview_for_mesh_shaders_joins_the_vulkan_1_1_struct() {
        let mut features = FeatureSet::default();
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.shader_draw_parameters(true));
        features.enable(|f: vk::PhysicalDeviceMeshShaderFeaturesEXT| f.multiview_mesh_shader(true));
        let features = needed(&[], features);
        assert!(features.is_on("multiview"));
        assert_eq!(features.conflicts(), []);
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
