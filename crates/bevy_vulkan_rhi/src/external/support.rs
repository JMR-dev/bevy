//! What external memory needs and what the device supports, for every
//! kind of handle.

use core::ffi::CStr;

use ash::vk;

use super::rules::{ExternalError, ExternalSupport};
use crate::device::DeviceShared;

/// Refuses an fd handle type whose extension the device didn't enable.
pub(crate) fn needs_extension_for(device: &DeviceShared, handle: u32) -> Result<(), ExternalError> {
    let needed: (&CStr, &'static str) =
        if handle == vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT.as_raw() {
            (
                ash::ext::external_memory_dma_buf::NAME,
                "VK_EXT_external_memory_dma_buf",
            )
        } else {
            (
                ash::khr::external_memory_fd::NAME,
                "VK_KHR_external_memory_fd",
            )
        };
    if device.enabled_extensions().contains(&needed.0) {
        Ok(())
    } else {
        Err(ExternalError::NeedsExtension(needed.1))
    }
}

/// What the device supports for buffers of `usage` and `handle`.
pub(super) fn buffer_support(
    device: &DeviceShared,
    usage: vk::BufferUsageFlags,
    handle: u32,
) -> ExternalSupport {
    let info = vk::PhysicalDeviceExternalBufferInfo::default()
        .usage(usage)
        .handle_type(vk::ExternalMemoryHandleTypeFlags::from_raw(handle));
    let mut properties = vk::ExternalBufferProperties::default();
    // SAFETY: the physical device belongs to this instance; `handle` is one
    // handle type.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_external_buffer_properties(
                device.physical_device,
                &info,
                &mut properties,
            );
    }
    ExternalSupport::from_memory(&properties.external_memory_properties)
}
