//! The versions of the enabled extensions that the driver offers, for
//! commands a later version of an extension added.

use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;

use crate::error::{VkResultExt, VulkanError};

/// The driver's version of each enabled extension it offers.
#[derive(Debug, Default)]
pub(super) struct ExtensionVersions(Vec<(&'static CStr, u32)>);

impl ExtensionVersions {
    /// Asks the driver of `physical`, which must come from `instance`.
    pub(super) fn query(
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
        enabled: &[&'static CStr],
    ) -> Result<Self, VulkanError> {
        // SAFETY: `physical` was enumerated from `instance`, which is alive.
        let offered = unsafe { instance.enumerate_device_extension_properties(physical) }
            .during("vkEnumerateDeviceExtensionProperties")?;
        Ok(Self::of(&offered, enabled))
    }

    fn of(offered: &[vk::ExtensionProperties], enabled: &[&'static CStr]) -> Self {
        let version = |name: &CStr| {
            offered
                .iter()
                .find(|extension| extension.extension_name_as_c_str() == Ok(name))
                .map(|extension| extension.spec_version)
        };
        Self(
            enabled
                .iter()
                .filter_map(|&name| Some((name, version(name)?)))
                .collect(),
        )
    }

    /// The version of `extension`, or 0 when it isn't enabled or only a
    /// layer provides it.
    pub(super) fn get(&self, extension: &CStr) -> u32 {
        self.0
            .iter()
            .find(|(name, _)| *name == extension)
            .map_or(0, |&(_, version)| version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_the_drivers_for_enabled_extensions_only() {
        let offered = [
            (ash::nv::scissor_exclusive::NAME, 1),
            (ash::ext::discard_rectangles::NAME, 2),
        ]
        .map(|(name, version)| {
            vk::ExtensionProperties::default()
                .extension_name(name)
                .unwrap()
                .spec_version(version)
        });
        let versions = ExtensionVersions::of(
            &offered,
            &[
                ash::nv::scissor_exclusive::NAME,
                ash::ext::validation_cache::NAME,
            ],
        );
        assert_eq!(versions.get(ash::nv::scissor_exclusive::NAME), 1);
        assert_eq!(versions.get(ash::ext::discard_rectangles::NAME), 0);
        assert_eq!(versions.get(ash::ext::validation_cache::NAME), 0);
    }
}
