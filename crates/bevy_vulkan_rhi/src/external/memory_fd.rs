//! Moving memory's descriptors in and out of Vulkan: exporting a block,
//! asking what a descriptor can be imported as, and handing it over only
//! once an import has taken it.

use core::cell::Cell;
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

use ash::vk;

use super::fd_rules::check_exportable;
use super::rules::ExternalError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::memory::MemoryBlock;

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

/// Exports `block` as `handle_type`, one of the types it was allocated
/// exportable as.
pub(crate) fn export_memory_fd(
    block: &MemoryBlock,
    handle_type: vk::ExternalMemoryHandleTypeFlags,
) -> Result<OwnedFd, VulkanError> {
    let exportable = block
        .export_info()
        .map_or(vk::ExternalMemoryHandleTypeFlags::empty(), |(types, ..)| {
            types
        });
    check_exportable(exportable.as_raw(), handle_type.as_raw())?;
    let info = vk::MemoryGetFdInfoKHR::default()
        .memory(block.memory())
        .handle_type(handle_type);
    // SAFETY: the memory was allocated exportable as `handle_type`.
    let raw =
        unsafe { memory_fd(block.device())?.get_memory_fd(&info) }.during("vkGetMemoryFdKHR")?;
    // SAFETY: the export just made this descriptor for us alone.
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}

/// Runs `import` with `fd`'s raw descriptor. The import sets the flag it
/// is given once Vulkan owns the descriptor or has closed it; until then a
/// failure closes it here.
pub(crate) fn hand_over_on_success<T>(
    fd: OwnedFd,
    import: impl FnOnce(i32, &Cell<bool>) -> Result<T, VulkanError>,
) -> Result<T, VulkanError> {
    let taken = Cell::new(false);
    let made = import(fd.as_raw_fd(), &taken);
    if taken.get() {
        // Closing it is up to the driver now.
        let _owned_by_vulkan = fd.into_raw_fd();
    }
    made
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
