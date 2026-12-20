//! What the Vulkan registry says about each feature struct, as constants.

use core::mem::{align_of, size_of};

use ash::vk;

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
}

impl FeatureStructInfo {
    /// Describes `T`. Fails to compile when `T`'s size doesn't match a header
    /// followed by one `VkBool32` per member, which is what the Bool32 view of
    /// feature structs relies on.
    pub const fn new<T>(name: &'static str, members: &'static [&'static str]) -> Self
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
        }
    }
}
