//! Checks and queries shared by every resource whose memory goes through
//! an fd: the extension each handle type needs, and the memory types an
//! fd can be imported into.

use core::ffi::CStr;
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::os::fd::OwnedFd;

use ash::vk;

use super::rules::ExternalError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// `VK_KHR_external_memory_fd`'s functions, if the device enabled it.
pub(crate) fn memory_fd(
    device: &DeviceShared,
) -> Result<&ash::khr::external_memory_fd::Device, ExternalError> {
    device
        .extension_fns
        .external_memory_fd
        .as_ref()
        .ok_or(ExternalError::NeedsExtension("VK_KHR_external_memory_fd"))
}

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

/// The memory types the open descriptor `fd` of `handle` may be imported
/// into. Opaque fds can't be asked.
pub(crate) fn fd_type_bits(
    device: &DeviceShared,
    handle: vk::ExternalMemoryHandleTypeFlags,
    fd: i32,
) -> Result<u32, VulkanError> {
    let mut properties = vk::MemoryFdPropertiesKHR::default();
    // SAFETY: the caller's `fd` is open and of this one handle type.
    unsafe { memory_fd(device)?.get_memory_fd_properties(handle, fd, &mut properties) }
        .during("vkGetMemoryFdPropertiesKHR")?;
    Ok(properties.memory_type_bits)
}

/// The size of a dma-buf, which reports it as the position of its end.
pub(crate) fn dma_buf_size(fd: &OwnedFd) -> Result<u64, ExternalError> {
    fd.try_clone()
        .and_then(|fd| File::from(fd).seek(SeekFrom::End(0)))
        .map_err(|error| {
            tracing::error!("reading a dma-buf's size failed: {error}");
            ExternalError::Unsupported("a dma-buf that doesn't report its size")
        })
}
