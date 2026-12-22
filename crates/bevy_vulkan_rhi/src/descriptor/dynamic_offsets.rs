//! Dynamic offset checks, kept free of Vulkan calls so they can be unit
//! tested. Without robustness, an offset past the buffer lets shaders read
//! other memory, so these are checked on the host.

use ash::vk;

use super::write_check::BufferLimits;
use super::DescriptorError;

/// One dynamic descriptor of a bound set, in binding and element order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynamicSlot {
    /// `UNIFORM_BUFFER_DYNAMIC` or `STORAGE_BUFFER_DYNAMIC`.
    pub kind: vk::DescriptorType,
    /// The written offset and range, and the buffer size. `None` if the
    /// descriptor was never written, or came from an update template, whose
    /// caller vouches for the offsets.
    pub extent: Option<(u64, u64, u64)>,
}

/// Checks `offsets` against the dynamic descriptors of the sets being bound.
pub fn check_dynamic_offsets(
    slots: &[DynamicSlot],
    offsets: &[u32],
    limits: &BufferLimits,
) -> Result<(), DescriptorError> {
    if slots.len() != offsets.len() {
        return Err(DescriptorError::Invalid(
            "one dynamic offset is needed per dynamic descriptor",
        ));
    }
    for (slot, &offset) in slots.iter().zip(offsets) {
        let offset = u64::from(offset);
        let alignment = if slot.kind == vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC {
            limits.uniform_alignment
        } else {
            limits.storage_alignment
        };
        if !offset.is_multiple_of(alignment) {
            return Err(DescriptorError::Invalid(
                "dynamic offsets need the device's offset alignment",
            ));
        }
        if let Some((base, range, size)) = slot.extent {
            let end = base
                .checked_add(offset)
                .and_then(|start| start.checked_add(range));
            if end.is_none_or(|end| end > size) {
                return Err(DescriptorError::Invalid(
                    "a dynamic offset moves the descriptor past its buffer",
                ));
            }
        }
    }
    Ok(())
}
