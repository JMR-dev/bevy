//! Descriptor pool sizing, kept free of Vulkan calls so it can be unit
//! tested.

use alloc::vec::Vec;

use ash::vk;

use super::PoolSizes;

/// Sets in a bucket's first pool.
pub const FIRST_CAPACITY: u32 = 64;
/// The most sets one pool holds.
pub const MAX_CAPACITY: u32 = 512;

/// Sets the next pool of a bucket holds: doubling from [`FIRST_CAPACITY`]
/// to [`MAX_CAPACITY`]. Variable-count sets are large and few, so each gets
/// a pool sized for it alone.
pub fn next_capacity(previous: Option<u32>, variable_count: bool) -> u32 {
    if variable_count {
        return 1;
    }
    previous.map_or(FIRST_CAPACITY, |previous| {
        previous.saturating_mul(2).min(MAX_CAPACITY)
    })
}

/// The pool sizes for `capacity` sets needing `per_set` each, and the
/// inline uniform block bindings they need. Types with no descriptors are
/// left out, as Vulkan requires.
pub fn pool_sizes(per_set: &PoolSizes, capacity: u32) -> (Vec<vk::DescriptorPoolSize>, u32) {
    let sizes = per_set
        .counts
        .iter()
        .filter(|(_, count)| *count > 0)
        .map(|&(ty, count)| vk::DescriptorPoolSize {
            ty,
            descriptor_count: count.saturating_mul(capacity),
        })
        .collect();
    (sizes, per_set.inline_blocks.saturating_mul(capacity))
}
