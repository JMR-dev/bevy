//! Index buffer binding, and maintenance5 rendering-area granularity.

use alloc::sync::Arc;

use ash::vk;

use super::recorder::{check_range, require_usage, CommandRecorder};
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
    /// `size`, draws can't read past `offset + size`; that needs
    /// `VK_KHR_maintenance5`.
    pub fn bind_index_buffer(
        &mut self,
        buffer: &Arc<Buffer>,
        offset: u64,
        size: Option<u64>,
        index_type: IndexType,
    ) -> Result<(), VulkanError> {
        require_usage(buffer, vk::BufferUsageFlags::INDEX_BUFFER, "INDEX_BUFFER")?;
        if !offset.is_multiple_of(index_type.bytes()) {
            return Err(CommandError::Misaligned(
                "index buffer offsets are multiples of the index size",
            )
            .into());
        }
        let maintenance5 = maintenance5(self.device_shared());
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
                check_range(buffer, offset, size)?;
                // SAFETY: as above, with the size inside the buffer.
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

/// The granularity that keeps a render area efficient for attachments like
/// `info`'s, or `None` without `VK_KHR_maintenance5`.
pub fn rendering_area_granularity(
    device: &DeviceShared,
    info: &vk::RenderingAreaInfoKHR<'_>,
) -> Option<vk::Extent2D> {
    let fns = maintenance5(device)?;
    // SAFETY: the extension is enabled; the info only describes formats.
    Some(unsafe { fns.get_rendering_area_granularity(info) })
}

/// The extension's functions, when it and its `maintenance5` feature are on.
fn maintenance5(device: &DeviceShared) -> Option<&ash::khr::maintenance5::Device> {
    let feature = device
        .enabled_features()
        .get::<vk::PhysicalDeviceMaintenance5FeaturesKHR>()
        .is_some_and(|f| f.maintenance5 == vk::TRUE);
    device
        .extension_fns
        .maintenance5
        .as_ref()
        .filter(|_| feature)
}
