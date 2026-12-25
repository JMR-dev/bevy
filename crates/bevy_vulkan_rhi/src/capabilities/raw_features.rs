//! Reads and writes feature structs as lists of `VkBool32`, and builds raw
//! `pNext` chains from those lists.
//!
//! This works because every struct that extends `VkPhysicalDeviceFeatures2` is
//! a header followed only by `VkBool32` members. The generator checks that in
//! vk.xml, and a const assertion in the generated tables checks each ash
//! struct's size against it.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::size_of;
use core::{ptr, slice};

use ash::vk;

use crate::capabilities::generated::CORE_FEATURE_MEMBERS;
use crate::capabilities::registry::feature_struct;

/// A struct that can be chained into `VkPhysicalDeviceFeatures2`.
pub trait FeatureStruct:
    vk::TaggedStructure + vk::ExtendsPhysicalDeviceFeatures2 + Default
{
}

impl<T> FeatureStruct for T where
    T: vk::TaggedStructure + vk::ExtendsPhysicalDeviceFeatures2 + Default
{
}

/// `sType` and `pNext`, which precede the members of every feature struct.
const HEADER_BYTES: usize = size_of::<vk::BaseOutStructure<'static>>();

/// The number of `VkBool32` members of `T`, checked against its size.
fn member_count<T: FeatureStruct>() -> usize {
    let info = feature_struct(T::STRUCTURE_TYPE)
        .expect("the generated table lists every ExtendsPhysicalDeviceFeatures2 struct");
    let count = info.members.len();
    assert!(HEADER_BYTES + count * size_of::<vk::Bool32>() <= size_of::<T>());
    count
}

/// `T`'s members as a list.
pub(crate) fn struct_to_bools<T: FeatureStruct>(value: &T) -> Vec<vk::Bool32> {
    let count = member_count::<T>();
    let first = ptr::from_ref(value).cast::<u8>().wrapping_add(HEADER_BYTES);
    // SAFETY: `T` is `#[repr(C)]` with `count` `VkBool32` members right after the
    // header (checked by `member_count`), and the slice only borrows `value`.
    unsafe { slice::from_raw_parts(first.cast::<vk::Bool32>(), count) }.to_vec()
}

/// A `T` with its members set from `bools`, and a null `pNext`.
pub(crate) fn struct_from_bools<T: FeatureStruct>(bools: &[vk::Bool32]) -> T {
    let count = member_count::<T>();
    assert_eq!(
        bools.len(),
        count,
        "member count of {:?}",
        T::STRUCTURE_TYPE
    );
    let mut value = T::default();
    let first = ptr::from_mut(&mut value)
        .cast::<u8>()
        .wrapping_add(HEADER_BYTES);
    // SAFETY: as in `struct_to_bools`; the writes stay within `value`'s members.
    unsafe { slice::from_raw_parts_mut(first.cast::<vk::Bool32>(), count) }.copy_from_slice(bools);
    value
}

/// The core features as a list.
pub(crate) fn core_to_bools(features: &vk::PhysicalDeviceFeatures) -> Vec<vk::Bool32> {
    let first = ptr::from_ref(features).cast::<vk::Bool32>();
    // SAFETY: `VkPhysicalDeviceFeatures` is `#[repr(C)]` and made only of
    // `VkBool32`s, one per registry member (asserted in the generated tables).
    unsafe { slice::from_raw_parts(first, CORE_FEATURE_MEMBERS.len()) }.to_vec()
}

/// Core features set from `bools`.
pub(crate) fn core_from_bools(bools: &[vk::Bool32]) -> vk::PhysicalDeviceFeatures {
    assert_eq!(bools.len(), CORE_FEATURE_MEMBERS.len());
    let mut features = vk::PhysicalDeviceFeatures::default();
    let first = ptr::from_mut(&mut features).cast::<vk::Bool32>();
    // SAFETY: as in `core_to_bools`; the writes stay within `features`.
    unsafe { slice::from_raw_parts_mut(first, CORE_FEATURE_MEMBERS.len()) }.copy_from_slice(bools);
    features
}

/// Feature structs laid out in owned, 8-byte aligned buffers and linked
/// through `pNext`, for `vkGetPhysicalDeviceFeatures2` and `vkCreateDevice`.
pub(crate) struct RawFeatureChain {
    /// Boxed so each struct keeps its address while the list grows.
    structs: Vec<(vk::StructureType, usize, Box<[u64]>)>,
}

impl RawFeatureChain {
    /// One struct per entry, members set from the lists, linked in order.
    pub(crate) fn new<'a>(
        entries: impl Iterator<Item = (vk::StructureType, &'a [vk::Bool32])>,
    ) -> Self {
        let mut structs: Vec<_> = entries
            .map(|(s_type, bools)| raw_struct(s_type, bools))
            .collect();
        let mut next: *mut vk::BaseOutStructure<'static> = ptr::null_mut();
        for (_, _, words) in structs.iter_mut().rev() {
            let base = words.as_mut_ptr().cast::<vk::BaseOutStructure<'static>>();
            // SAFETY: the buffer is at least header-sized and 8-byte aligned, so it
            // holds a `VkBaseOutStructure`; `next` is null or the next buffer.
            unsafe { (*base).p_next = next };
            next = base;
        }
        Self { structs }
    }

    /// The first struct, for a `pNext` field; null when the chain is empty.
    pub(crate) fn head(&mut self) -> *mut c_void {
        self.structs
            .first_mut()
            .map_or(ptr::null_mut(), |(_, _, words)| words.as_mut_ptr().cast())
    }

    /// Each struct's type and current members.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (vk::StructureType, Vec<vk::Bool32>)> {
        self.structs.iter().map(|(s_type, count, words)| {
            let first = words.as_ptr().cast::<u8>().wrapping_add(HEADER_BYTES);
            // SAFETY: `raw_struct` sized the buffer for `count` members after the header.
            let bools = unsafe { slice::from_raw_parts(first.cast::<vk::Bool32>(), *count) };
            (*s_type, bools.to_vec())
        })
    }
}

fn raw_struct(
    s_type: vk::StructureType,
    bools: &[vk::Bool32],
) -> (vk::StructureType, usize, Box<[u64]>) {
    let bytes = HEADER_BYTES + size_of_val(bools);
    let mut words = alloc::vec![0_u64; bytes.div_ceil(size_of::<u64>())].into_boxed_slice();
    let base = words.as_mut_ptr().cast::<vk::BaseOutStructure<'static>>();
    // From `base`, since borrowing `words` again would invalidate it.
    let first = base.cast::<u8>().wrapping_add(HEADER_BYTES);
    // SAFETY: the buffer holds the header and `bools.len()` members after it, and
    // is 8-byte aligned, which covers both.
    unsafe {
        (*base).s_type = s_type;
        slice::from_raw_parts_mut(first.cast::<vk::Bool32>(), bools.len()).copy_from_slice(bools);
    }
    (s_type, bools.len(), words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_round_trips_through_bools() {
        let value = vk::PhysicalDeviceVulkan13Features::default()
            .dynamic_rendering(true)
            .maintenance4(true);
        let bools = struct_to_bools(&value);
        assert_eq!(bools.len(), 15);
        let back: vk::PhysicalDeviceVulkan13Features = struct_from_bools(&bools);
        assert_eq!(back.dynamic_rendering, vk::TRUE);
        assert_eq!(back.maintenance4, vk::TRUE);
        assert_eq!(back.synchronization2, vk::FALSE);
    }

    #[test]
    fn chain_links_structs_in_order_and_keeps_members() {
        let vulkan12 = [vk::TRUE; 47];
        let mesh = [vk::FALSE, vk::TRUE, vk::FALSE, vk::TRUE, vk::FALSE];
        let mut chain = RawFeatureChain::new(
            [
                (
                    vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_2_FEATURES,
                    &vulkan12[..],
                ),
                (
                    vk::StructureType::PHYSICAL_DEVICE_MESH_SHADER_FEATURES_EXT,
                    &mesh[..],
                ),
            ]
            .into_iter(),
        );
        let head = chain.head().cast_const();
        let [first_at, second_at] = [0, 1].map(|index| {
            let (_, _, words) = &chain.structs[index];
            words.as_ptr().cast::<vk::BaseOutStructure<'static>>()
        });
        // SAFETY: the chain owns both structs and outlives these reads.
        let (first, second) = unsafe { (first_at.read(), second_at.read()) };
        assert_eq!(head, first_at.cast());
        assert_eq!(first.p_next.cast_const(), second_at);
        assert_eq!(
            first.s_type,
            vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_2_FEATURES
        );
        assert_eq!(
            second.s_type,
            vk::StructureType::PHYSICAL_DEVICE_MESH_SHADER_FEATURES_EXT
        );
        assert!(second.p_next.is_null());
        let entries: Vec<_> = chain.entries().collect();
        assert_eq!(entries[1].1, mesh);
    }
}
