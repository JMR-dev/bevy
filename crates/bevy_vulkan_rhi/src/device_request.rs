//! What to open a device with, checked against what a physical device offers
//! before `vkCreateDevice`, so a failure names the missing piece.

use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;

use crate::capabilities::extension_info::{ExtensionKind, Platform};
use crate::capabilities::feature_rules::{enable_needed_features, exclusive_pair};
use crate::capabilities::feature_set::{FeatureConflict, FeatureSet, MissingFeature};
use crate::capabilities::query::DeviceSupport;
use crate::capabilities::registry::feature_struct;
use crate::capabilities::resolver::{
    resolve_extensions, ResolveError, ResolveRequest, ResolvedExtensions,
};
use crate::device_selection::Presentation;
use crate::queue_selection::{
    select_queues, QueueAssignment, QueueFamily, QueueRole, QueueSelectionError,
};

/// The lowest API version this crate opens devices for.
pub const MIN_API_VERSION: u32 = vk::API_VERSION_1_3;

/// What a device must be opened with, beyond the baseline every device gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRequest {
    /// Device extensions to enable; their dependencies are added.
    pub extensions: Vec<&'static CStr>,
    /// Features to enable, on top of [`baseline_features`]; those that an
    /// extension or another feature needs are added.
    pub features: FeatureSet,
    /// Queue roles to create queues for; graphics is always included.
    pub queue_roles: Vec<QueueRole>,
    /// Platforms whose extensions may be enabled.
    pub platforms: Vec<Platform>,
}

impl Default for DeviceRequest {
    fn default() -> Self {
        Self {
            extensions: Vec::new(),
            features: FeatureSet::default(),
            queue_roles: alloc::vec![QueueRole::Graphics],
            platforms: Vec::new(),
        }
    }
}

/// A request checked against one physical device: exactly what to create.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedRequest {
    /// Extensions to enable, dependencies included.
    pub extensions: ResolvedExtensions,
    /// Features to enable, the baseline included.
    pub features: FeatureSet,
    /// The queue serving each role.
    pub queues: QueueAssignment,
}

/// Why a physical device can't serve a request.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DeviceRequestError {
    /// The device's usable API version is below [`MIN_API_VERSION`].
    #[error("API version {0:#x} is below Vulkan 1.3")]
    ApiVersionTooLow(u32),
    /// An extension can't be enabled.
    #[error(transparent)]
    Extensions(#[from] ResolveError),
    /// A requested feature struct's extension isn't enabled and its core
    /// version is above the device's.
    #[error("{0} needs its extension enabled")]
    StructNotEnabled(&'static str),
    /// Requested features the device doesn't support.
    #[error("unsupported features: {0:?}")]
    MissingFeatures(Vec<MissingFeature>),
    /// Version structs chained with structs their version absorbed.
    #[error("conflicting feature structs: {0:?}")]
    FeatureConflicts(Vec<FeatureConflict>),
    /// Two extensions or features Vulkan doesn't allow on one device, or an
    /// extension and a version that replaced it.
    #[error("{0} and {1} can't be enabled together")]
    Exclusive(&'static str, &'static str),
    /// A queue role no family serves.
    #[error(transparent)]
    Queues(#[from] QueueSelectionError),
}

/// Everything [`validate_request`] checks a request against.
#[derive(Clone, Copy, Debug)]
pub struct RequestContext<'a> {
    /// The request.
    pub request: &'a DeviceRequest,
    /// What the physical device offers.
    pub support: &'a DeviceSupport,
    /// Its queue families.
    pub families: &'a [QueueFamily],
    /// Extensions enabled on the instance.
    pub instance_extensions: &'a [&'a CStr],
    /// Whether the device must present.
    pub presentation: Presentation,
}

/// The features every device this crate opens enables.
pub fn baseline_features() -> FeatureSet {
    let mut features = FeatureSet::default();
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.timeline_semaphore(true));
    features.enable(|f: vk::PhysicalDeviceVulkan13Features| {
        f.dynamic_rendering(true).synchronization2(true)
    });
    features
}

/// Checks the request against one physical device.
pub fn validate_request(
    context: &RequestContext<'_>,
) -> Result<ValidatedRequest, DeviceRequestError> {
    let support = context.support;
    if support.api_version < MIN_API_VERSION {
        return Err(DeviceRequestError::ApiVersionTooLow(support.api_version));
    }
    let extensions = resolve(context)?;
    let mut features = baseline_features();
    features.union_with(&context.request.features);
    enable_needed_features(&mut features, &extensions);
    check_structs_enabled(&features, support.api_version, &extensions.enabled)?;
    let missing = features.missing_from(&support.features);
    if !missing.is_empty() {
        return Err(DeviceRequestError::MissingFeatures(missing));
    }
    let conflicts = features.conflicts();
    if !conflicts.is_empty() {
        return Err(DeviceRequestError::FeatureConflicts(conflicts));
    }
    if let Some((first, second)) = exclusive_pair(&features, &extensions.enabled) {
        return Err(DeviceRequestError::Exclusive(first, second));
    }
    let mut roles = context.request.queue_roles.clone();
    roles.push(QueueRole::Graphics);
    let queues = select_queues(context.families, &roles, context.presentation)?;
    Ok(ValidatedRequest {
        extensions,
        features,
        queues,
    })
}

fn resolve(context: &RequestContext<'_>) -> Result<ResolvedExtensions, ResolveError> {
    let mut requested = context.request.extensions.clone();
    if context.presentation == Presentation::Required {
        requested.push(ash::khr::swapchain::NAME);
    }
    let available = context.support.extension_names();
    resolve_extensions(&ResolveRequest {
        kind: ExtensionKind::Device,
        requested: &requested,
        available: &available,
        api_version: context.support.api_version,
        instance_extensions: context.instance_extensions,
        platforms: &context.request.platforms,
    })
}

fn check_structs_enabled(
    features: &FeatureSet,
    api_version: u32,
    enabled: &[&'static CStr],
) -> Result<(), DeviceRequestError> {
    let enabled: Vec<&CStr> = enabled.to_vec();
    for (s_type, _) in features.structs() {
        let info = feature_struct(s_type)
            .expect("a FeatureSet only holds structs from the generated table");
        if !info.is_provided(api_version, &enabled) {
            return Err(DeviceRequestError::StructNotEnabled(info.name));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use alloc::ffi::CString;

    use ash::vk;

    use super::*;
    use crate::capabilities::resolver::ResolveError;
    use crate::queue_selection::QueueSlot;

    fn support(api_version: u32, extensions: &[&CStr]) -> DeviceSupport {
        let mut features = baseline_features();
        features.enable(|f: vk::PhysicalDeviceMeshShaderFeaturesEXT| f.mesh_shader(true));
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
        features.enable(|f: vk::PhysicalDevice16BitStorageFeatures| {
            f.storage_buffer16_bit_access(true)
        });
        DeviceSupport {
            api_version,
            extensions: extensions.iter().map(|&name| CString::from(name)).collect(),
            features,
        }
    }

    fn capable() -> DeviceSupport {
        support(
            vk::API_VERSION_1_3,
            &[ash::khr::swapchain::NAME, ash::ext::mesh_shader::NAME],
        )
    }

    fn one_family() -> Vec<QueueFamily> {
        vec![QueueFamily {
            flags: vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE | vk::QueueFlags::TRANSFER,
            count: 2,
            can_present: true,
        }]
    }

    fn validate(
        request: &DeviceRequest,
        support: &DeviceSupport,
        presentation: Presentation,
    ) -> Result<ValidatedRequest, DeviceRequestError> {
        validate_request(&RequestContext {
            request,
            support,
            families: &one_family(),
            instance_extensions: &[ash::khr::surface::NAME],
            presentation,
        })
    }

    #[test]
    fn a_default_headless_request_needs_only_the_baseline() {
        let validated = validate(
            &DeviceRequest::default(),
            &capable(),
            Presentation::NotNeeded,
        )
        .unwrap();
        assert!(validated.extensions.enabled.is_empty());
        assert_eq!(
            validated.queues.slot(QueueRole::Graphics),
            Some(QueueSlot {
                family: 0,
                index: 0
            })
        );
        assert!(baseline_features()
            .missing_from(&validated.features)
            .is_empty());
    }

    #[test]
    fn presenting_enables_the_swapchain_extension() {
        let validated = validate(
            &DeviceRequest::default(),
            &capable(),
            Presentation::Required,
        )
        .unwrap();
        assert_eq!(validated.extensions.enabled, [ash::khr::swapchain::NAME]);
    }

    #[test]
    fn rejects_devices_below_vulkan_1_3() {
        let old = support(vk::API_VERSION_1_2, &[]);
        assert_eq!(
            validate(&DeviceRequest::default(), &old, Presentation::NotNeeded).unwrap_err(),
            DeviceRequestError::ApiVersionTooLow(vk::API_VERSION_1_2)
        );
    }

    #[test]
    fn names_missing_features() {
        let mut request = DeviceRequest::default();
        request.features.enable_core(|f| f.geometry_shader(true));
        let error = validate(&request, &capable(), Presentation::NotNeeded).unwrap_err();
        let DeviceRequestError::MissingFeatures(missing) = error else {
            panic!("expected missing features, got {error:?}");
        };
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].member, "geometryShader");
    }

    #[test]
    fn a_feature_struct_needs_its_extension_enabled() {
        let mut request = DeviceRequest::default();
        request
            .features
            .enable(|f: vk::PhysicalDeviceMeshShaderFeaturesEXT| f.mesh_shader(true));
        assert_eq!(
            validate(&request, &capable(), Presentation::NotNeeded).unwrap_err(),
            DeviceRequestError::StructNotEnabled("VkPhysicalDeviceMeshShaderFeaturesEXT")
        );
        request.extensions.push(ash::ext::mesh_shader::NAME);
        let validated = validate(&request, &capable(), Presentation::NotNeeded).unwrap();
        assert_eq!(validated.extensions.enabled, [ash::ext::mesh_shader::NAME]);
    }

    #[test]
    fn reports_unavailable_extensions() {
        let mut request = DeviceRequest::default();
        request.extensions.push(ash::khr::ray_query::NAME);
        assert_eq!(
            validate(&request, &capable(), Presentation::NotNeeded).unwrap_err(),
            DeviceRequestError::Extensions(ResolveError::Unavailable(ash::khr::ray_query::NAME))
        );
    }

    #[test]
    fn reports_conflicting_feature_structs() {
        let mut request = DeviceRequest::default();
        request
            .features
            .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
        request
            .features
            .enable(|f: vk::PhysicalDevice16BitStorageFeatures| {
                f.storage_buffer16_bit_access(true)
            });
        let error = validate(&request, &capable(), Presentation::NotNeeded).unwrap_err();
        assert!(
            matches!(error, DeviceRequestError::FeatureConflicts(ref conflicts) if conflicts.len() == 1),
            "{error:?}"
        );
    }

    #[test]
    fn an_extension_that_became_a_feature_needs_it_supported() {
        let name = ash::khr::draw_indirect_count::NAME;
        let mut request = DeviceRequest::default();
        request.extensions.push(name);
        // Vulkan 1.3 stands in for the extension where it isn't listed.
        for listed in [&[name] as &[_], &[]] {
            let mut device = support(vk::API_VERSION_1_3, listed);
            assert_eq!(
                validate(&request, &device, Presentation::NotNeeded).unwrap_err(),
                DeviceRequestError::MissingFeatures(vec![MissingFeature {
                    structure: "VkPhysicalDeviceVulkan12Features",
                    member: "drawIndirectCount",
                }])
            );
            device
                .features
                .enable(|f: vk::PhysicalDeviceVulkan12Features| f.draw_indirect_count(true));
            let validated = validate(&request, &device, Presentation::NotNeeded).unwrap();
            assert!(validated.features.is_on("drawIndirectCount"));
            assert_eq!(validated.extensions.enabled, listed);
        }
    }

    #[test]
    fn draw_parameters_without_their_extension_need_the_feature() {
        let mut request = DeviceRequest::default();
        request
            .extensions
            .push(ash::khr::shader_draw_parameters::NAME);
        let mut device = support(vk::API_VERSION_1_3, &[]);
        assert_eq!(
            validate(&request, &device, Presentation::NotNeeded).unwrap_err(),
            DeviceRequestError::MissingFeatures(vec![MissingFeature {
                structure: "VkPhysicalDeviceShaderDrawParametersFeatures",
                member: "shaderDrawParameters",
            }])
        );
        device
            .features
            .enable(|f: vk::PhysicalDeviceShaderDrawParametersFeatures| {
                f.shader_draw_parameters(true)
            });
        let validated = validate(&request, &device, Presentation::NotNeeded).unwrap();
        assert!(validated.features.is_on("shaderDrawParameters"));
    }

    #[test]
    fn a_feature_needs_the_one_it_turns_on_supported() {
        let name = ash::ext::robustness2::NAME;
        let robust =
            |f: vk::PhysicalDeviceRobustness2FeaturesEXT<'static>| f.robust_buffer_access2(true);
        let mut request = DeviceRequest::default();
        request.extensions.push(name);
        request.features.enable(robust);
        let mut device = support(vk::API_VERSION_1_3, &[name]);
        device.features.enable(robust);
        assert_eq!(
            validate(&request, &device, Presentation::NotNeeded).unwrap_err(),
            DeviceRequestError::MissingFeatures(vec![MissingFeature {
                structure: "VkPhysicalDeviceFeatures",
                member: "robustBufferAccess",
            }])
        );
        device
            .features
            .enable_core(|f| f.robust_buffer_access(true));
        let validated = validate(&request, &device, Presentation::NotNeeded).unwrap();
        assert!(validated.features.is_on("robustBufferAccess"));
    }

    #[test]
    fn refuses_extensions_that_exclude_each_other() {
        let names = [
            ash::khr::buffer_device_address::NAME,
            ash::ext::buffer_device_address::NAME,
        ];
        let request = DeviceRequest {
            extensions: names.to_vec(),
            ..DeviceRequest::default()
        };
        let device = support(vk::API_VERSION_1_3, &names);
        assert_eq!(
            validate(&request, &device, Presentation::NotNeeded).unwrap_err(),
            DeviceRequestError::Exclusive(
                "VK_KHR_buffer_device_address",
                "VK_EXT_buffer_device_address"
            )
        );
    }

    #[test]
    fn refuses_an_extension_vulkan_1_1_replaced() {
        let name = ash::amd::negative_viewport_height::NAME;
        let mut request = DeviceRequest::default();
        request.extensions.push(name);
        let device = support(vk::API_VERSION_1_3, &[name]);
        assert_eq!(
            validate(&request, &device, Presentation::NotNeeded).unwrap_err(),
            DeviceRequestError::Exclusive("VK_AMD_negative_viewport_height", "Vulkan 1.1")
        );
    }

    #[test]
    fn reports_queue_roles_no_family_serves() {
        let mut request = DeviceRequest::default();
        request.queue_roles.push(QueueRole::VideoDecode);
        assert_eq!(
            validate(&request, &capable(), Presentation::NotNeeded).unwrap_err(),
            DeviceRequestError::Queues(QueueSelectionError::NoFamilyFor(QueueRole::VideoDecode))
        );
    }
}
