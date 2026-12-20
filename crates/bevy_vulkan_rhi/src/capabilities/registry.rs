//! Lookups into the generated extension and feature-struct tables.
//!
//! Lookups scan the tables linearly: they hold a few hundred entries and are
//! read while creating an instance or device, not per frame.

use core::ffi::CStr;

use ash::vk;

use crate::capabilities::extension_info::ExtensionInfo;
use crate::capabilities::feature_info::FeatureStructInfo;
use crate::capabilities::generated::{EXTENSION_TABLES, FEATURE_STRUCT_TABLES};

/// Every Vulkan extension ash 0.38 knows.
pub fn extensions() -> impl Iterator<Item = &'static ExtensionInfo> {
    EXTENSION_TABLES.iter().flat_map(|table| table.iter())
}

/// The registry entry for the extension called `name`.
pub fn extension(name: &CStr) -> Option<&'static ExtensionInfo> {
    extensions().find(|info| info.name == name)
}

/// Every struct ash 0.38 can chain into `VkPhysicalDeviceFeatures2`.
pub fn feature_structs() -> impl Iterator<Item = &'static FeatureStructInfo> {
    FEATURE_STRUCT_TABLES.iter().flat_map(|table| table.iter())
}

/// The feature struct whose `sType` is `s_type`.
pub fn feature_struct(s_type: vk::StructureType) -> Option<&'static FeatureStructInfo> {
    feature_structs().find(|info| info.s_type == s_type)
}

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeSet;

    use ash::vk;

    use super::*;
    use crate::capabilities::extension_info::{Depends, ExtensionKind, Replacement};

    #[test]
    fn lists_every_vulkan_extension_once() {
        let names: BTreeSet<_> = extensions().map(|extension| extension.name).collect();
        assert_eq!(names.len(), extensions().count());
        // ash 0.38 has 371 modules; VK_ANDROID_native_buffer is disabled in the registry.
        assert_eq!(names.len(), 370);
    }

    #[test]
    fn finds_extensions_by_name() {
        let swapchain = extension(ash::khr::swapchain::NAME).unwrap();
        assert_eq!(swapchain.kind, ExtensionKind::Device);
        assert_eq!(
            swapchain.depends,
            Some(Depends::Extension(ash::khr::surface::NAME))
        );
        assert!(extension(c"VK_NOT_an_extension").is_none());
    }

    #[test]
    fn records_promotion_to_core() {
        let dynamic_rendering = extension(ash::khr::dynamic_rendering::NAME).unwrap();
        assert_eq!(
            dynamic_rendering.promoted_to,
            Some(Replacement::Core(vk::API_VERSION_1_3))
        );
    }

    #[test]
    fn folds_mixed_operators_left_to_right() {
        // The registry writes VK_KHR_swapchain+VK_KHR_get_physical_device_properties2,VK_VERSION_1_1.
        let present_id = extension(ash::khr::present_id::NAME).unwrap();
        let expected = Depends::Any(&[
            Depends::All(&[
                Depends::Extension(ash::khr::swapchain::NAME),
                Depends::Extension(ash::khr::get_physical_device_properties2::NAME),
            ]),
            Depends::Version(vk::API_VERSION_1_1),
        ]);
        assert_eq!(present_id.depends, Some(expected));
    }

    #[test]
    fn every_dependency_names_a_listed_extension() {
        for extension_info in extensions() {
            let mut pending: Vec<Depends> = extension_info.depends.into_iter().collect();
            // Bounded by the size of one registry expression.
            while let Some(depends) = pending.pop() {
                match depends {
                    Depends::Extension(name) => assert!(
                        extension(name).is_some(),
                        "{:?} depends on unknown {name:?}",
                        extension_info.name
                    ),
                    Depends::Version(_) => {}
                    Depends::All(operands) | Depends::Any(operands) => {
                        pending.extend_from_slice(operands);
                    }
                }
            }
        }
    }

    #[test]
    fn finds_feature_structs_by_structure_type() {
        // ash 0.38 implements ExtendsPhysicalDeviceFeatures2 for 187 structs.
        assert_eq!(feature_structs().count(), 187);
        let vulkan12 =
            feature_struct(vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_2_FEATURES).unwrap();
        assert_eq!(vulkan12.name, "VkPhysicalDeviceVulkan12Features");
        assert!(vulkan12.members.contains(&"timelineSemaphore"));
        assert!(feature_struct(vk::StructureType::APPLICATION_INFO).is_none());
    }

    #[test]
    fn feature_struct_types_are_unique() {
        let types: BTreeSet<_> = feature_structs().map(|info| info.s_type.as_raw()).collect();
        assert_eq!(types.len(), feature_structs().count());
    }
}
