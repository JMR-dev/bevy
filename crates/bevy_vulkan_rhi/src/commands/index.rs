//! Index buffer binding, and maintenance5 rendering-area granularity.

use alloc::sync::Arc;

use ash::vk;

use super::queue_rules::GRAPHICS;
use super::recorder::{check_range, CommandRecorder};
use super::CommandError;
use crate::buffer::Buffer;
use crate::device::DeviceShared;
use crate::error::VulkanError;

/// The width of each index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexType {
    /// 16-bit indices.
    U16,
    /// 32-bit indices.
    U32,
}

impl IndexType {
    fn raw(self) -> vk::IndexType {
        match self {
            Self::U16 => vk::IndexType::UINT16,
            Self::U32 => vk::IndexType::UINT32,
        }
    }

    fn bytes(self) -> u64 {
        match self {
            Self::U16 => 2,
            Self::U32 => 4,
        }
    }
}

impl CommandRecorder<'_> {
    /// Binds `buffer` from `offset` as the index buffer for later draws. With
    /// `size`, a whole number of indices, draws can't read past
    /// `offset + size`; that needs `VK_KHR_maintenance5`.
    pub fn bind_index_buffer(
        &mut self,
        buffer: &Arc<Buffer>,
        offset: u64,
        size: Option<u64>,
        index_type: IndexType,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        self.require_usage(buffer, vk::BufferUsageFlags::INDEX_BUFFER, "INDEX_BUFFER")?;
        if !offset.is_multiple_of(index_type.bytes()) {
            return Err(CommandError::Misaligned(
                "index buffer offsets are multiples of the index size",
            )
            .into());
        }
        let maintenance5 = self.device_shared().maintenance5();
        match (size, maintenance5) {
            (None, _) => {
                check_range(buffer, offset, index_type.bytes())?;
                // SAFETY: usage, alignment and range were checked; the buffer
                // is tracked below.
                unsafe {
                    self.device().cmd_bind_index_buffer(
                        self.raw(),
                        buffer.raw(),
                        offset,
                        index_type.raw(),
                    );
                }
            }
            (Some(size), Some(fns)) => {
                if !size.is_multiple_of(index_type.bytes()) {
                    return Err(CommandError::Misaligned(
                        "index buffer sizes are multiples of the index size",
                    )
                    .into());
                }
                // Even with no size, the offset must be inside the buffer.
                check_range(buffer, offset, size.max(1))?;
                // SAFETY: as above, with whole indices inside the buffer.
                unsafe {
                    fns.cmd_bind_index_buffer2(
                        self.raw(),
                        buffer.raw(),
                        offset,
                        size,
                        index_type.raw(),
                    );
                }
            }
            (Some(_), None) => {
                return Err(CommandError::NeedsExtension("VK_KHR_maintenance5").into())
            }
        }
        self.track_buffer(buffer);
        Ok(())
    }
}

/// The granularity that keeps a render area efficient for rendering the
/// views of `view_mask` to attachments of these formats, `UNDEFINED` where
/// there is none. `None` without `VK_KHR_maintenance5`, and for more colors than
/// the device can render to.
pub fn rendering_area_granularity(
    device: &DeviceShared,
    view_mask: u32,
    colors: &[vk::Format],
    depth: vk::Format,
    stencil: vk::Format,
) -> Option<vk::Extent2D> {
    let fns = device.maintenance5()?;
    if colors.len() > device.limits().max_color_attachments as usize {
        return None;
    }
    let info = vk::RenderingAreaInfoKHR::default()
        .view_mask(view_mask)
        .color_attachment_formats(colors)
        .depth_attachment_format(depth)
        .stencil_attachment_format(stencil);
    // SAFETY: the extension is enabled, and the info outlives the call.
    Some(unsafe { fns.get_rendering_area_granularity(&info) })
}
