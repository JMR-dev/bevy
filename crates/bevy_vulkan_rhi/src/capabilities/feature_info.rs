//! What the Vulkan registry says about each feature struct, as constants.

use core::ffi::CStr;
use core::mem::{align_of, size_of};

use ash::vk;

/// A core version or extension that defines a feature struct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    /// A core API version (a `vk::API_VERSION_*` value).
    Core(u32),
    /// A device extension.
    Extension(&'static CStr),
}

/// A struct that extends `VkPhysicalDeviceFeatures2`, whose members after
/// `sType` and `pNext` are all `VkBool32`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureStructInfo {
    /// The C name, for diagnostics.
    pub name: &'static str,
    /// The struct's `sType`.
    pub s_type: vk::StructureType,
    /// The `VkBool32` member names, in declaration order.
    pub members: &'static [&'static str],
    /// The core versions and extensions that define it.
    pub providers: &'static [Provider],
}

impl FeatureStructInfo {
    /// Describes `T`. Fails to compile when `T`'s size doesn't match a header
    /// followed by one `VkBool32` per member, which is what the Bool32 view of
    /// feature structs relies on.
    pub const fn new<T>(
        name: &'static str,
        members: &'static [&'static str],
        providers: &'static [Provider],
    ) -> Self
    where
        T: vk::TaggedStructure + vk::ExtendsPhysicalDeviceFeatures2,
    {
        let unpadded =
            size_of::<vk::BaseOutStructure<'static>>() + members.len() * size_of::<vk::Bool32>();
        assert!(
            size_of::<T>() == unpadded.next_multiple_of(align_of::<T>()),
            "feature struct layout differs from its registry members"
        );
        Self {
            name,
            s_type: T::STRUCTURE_TYPE,
            members,
            providers,
        }
    }

    /// Whether a device at `api_version` that offers `extensions` defines this
    /// struct, so that it may be queried or chained.
    pub fn is_provided(&self, api_version: u32, extensions: &[&CStr]) -> bool {
        self.providers.iter().any(|provider| match *provider {
            Provider::Core(version) => api_version >= version,
            Provider::Extension(name) => extensions.contains(&name),
        })
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use crate::capabilities::registry::feature_struct;

    #[test]
    fn a_struct_is_provided_by_its_core_version_or_extension() {
        let storage =
            feature_struct(vk::StructureType::PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES).unwrap();
        assert!(storage.is_provided(vk::API_VERSION_1_1, &[]));
        assert!(!storage.is_provided(vk::API_VERSION_1_0, &[]));
        assert!(storage.is_provided(vk::API_VERSION_1_0, &[ash::khr::_16bit_storage::NAME]));

        let mesh =
            feature_struct(vk::StructureType::PHYSICAL_DEVICE_MESH_SHADER_FEATURES_EXT).unwrap();
        assert!(!mesh.is_provided(vk::API_VERSION_1_3, &[ash::khr::swapchain::NAME]));
        assert!(mesh.is_provided(vk::API_VERSION_1_3, &[ash::ext::mesh_shader::NAME]));
    }
}
