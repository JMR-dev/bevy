//! Moving memory's descriptors in and out of Vulkan: exporting a block,
//! and handing a descriptor over only once an import has taken it.

use core::cell::Cell;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

use ash::vk;

use super::rules::check_exportable;
use super::support::memory_fd;
use crate::error::{VkResultExt, VulkanError};
use crate::memory::MemoryBlock;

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
/// is given once Vulkan owns the descriptor; until then a failure closes
/// it here.
pub(crate) fn hand_over_on_success<T>(
    fd: OwnedFd,
    import: impl FnOnce(i32, &Cell<bool>) -> Result<T, VulkanError>,
) -> Result<T, VulkanError> {
    let taken = Cell::new(false);
    let made = import(fd.as_raw_fd(), &taken);
    if taken.get() {
        // The allocation owns the descriptor now, and closes it when freed.
        let _owned_by_vulkan = fd.into_raw_fd();
    }
    made
}
