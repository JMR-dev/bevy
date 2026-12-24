//! Buffers bound to memory imported from a host allocation
//! (`VK_EXT_external_memory_host`), which every platform may offer.

use alloc::sync::Arc;
use core::ffi::c_void;
use core::ptr::NonNull;

use ash::vk;

use super::rules::{check_host_import, check_support, Direction, ExternalError};
use super::support::buffer_support;
use crate::buffer::{Buffer, BufferDesc};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::memory::{MemoryAllocator, RawExternal};

const HOST: vk::ExternalMemoryHandleTypeFlags =
    vk::ExternalMemoryHandleTypeFlags::HOST_ALLOCATION_EXT;

impl Buffer {
    /// A buffer bound to the `desc.size` bytes of host memory at `pointer`.
    ///
    /// # Safety
    /// The host memory must stay allocated until the buffer drops, and the
    /// host must not touch it while GPU work using the buffer may run.
    pub unsafe fn import_host_memory(
        allocator: &Arc<MemoryAllocator>,
        desc: &BufferDesc<'_>,
        pointer: NonNull<c_void>,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        let alignment = host_import_alignment(device)?;
        check_host_import(pointer.as_ptr() as usize, desc.size, alignment)?;
        let support = buffer_support(device, desc.usage, HOST.as_raw());
        check_support(&support, HOST.as_raw(), Direction::Import)?;
        let type_bits = host_type_bits(device, pointer)?;
        Self::create(allocator, desc, HOST, &[], |request| {
            if request.requirements.size > desc.size {
                return Err(ExternalError::Misaligned { alignment }.into());
            }
            let external = RawExternal::ImportHost {
                pointer,
                type_bits,
                size: desc.size,
            };
            allocator.allocate_external(request, external)
        })
    }
}

/// `minImportedHostPointerAlignment`: host imports start and end on it.
pub fn host_import_alignment(device: &DeviceShared) -> Result<u64, VulkanError> {
    if device.extension_fns.external_memory_host.is_none() {
        return Err(ExternalError::NeedsExtension("VK_EXT_external_memory_host").into());
    }
    let mut host = vk::PhysicalDeviceExternalMemoryHostPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut host);
    // SAFETY: the physical device belongs to this instance.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_properties2(device.physical_device, &mut properties);
    }
    Ok(host.min_imported_host_pointer_alignment)
}

/// The memory types host memory at `pointer` may be imported into.
fn host_type_bits(device: &DeviceShared, pointer: NonNull<c_void>) -> Result<u32, VulkanError> {
    let host = device
        .extension_fns
        .external_memory_host
        .as_ref()
        .ok_or(ExternalError::NeedsExtension("VK_EXT_external_memory_host"))?;
    let mut properties = vk::MemoryHostPointerPropertiesEXT::default();
    // SAFETY: the caller of the import vouches for the host memory.
    unsafe {
        (host.fp().get_memory_host_pointer_properties_ext)(
            device.raw().handle(),
            HOST,
            pointer.as_ptr(),
            &raw mut properties,
        )
    }
    .result()
    .during("vkGetMemoryHostPointerPropertiesEXT")?;
    Ok(properties.memory_type_bits)
}
