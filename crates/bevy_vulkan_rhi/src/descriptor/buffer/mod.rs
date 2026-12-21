//! Descriptors written into buffers with `VK_EXT_descriptor_buffer`,
//! behind the same set layout descriptions as pooled sets.

mod math;
#[cfg(test)]
mod math_tests;

pub use self::math::{
    heap_needs, next_slot, DescriptorBufferLimits, DescriptorSizes, HeapKind, Placement,
};
