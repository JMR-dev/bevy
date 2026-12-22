//! Descriptors written into buffers with `VK_EXT_descriptor_buffer`,
//! behind the same set layout descriptions as pooled sets.

mod heap;
mod math;
#[cfg(test)]
mod math_tests;
#[expect(unsafe_code, reason = "gets descriptor bytes from the driver")]
mod set;

#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits command lists")]
mod device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "writes sets")]
mod write_tests;
pub use self::heap::DescriptorHeap;
pub use self::math::{
    heap_needs, next_slot, DescriptorBufferLimits, DescriptorSizes, HeapKind, Placement,
};
pub use self::set::DescriptorBufferSet;
