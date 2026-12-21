//! Buffers whose memory is shared through opaque fds or dma-bufs, or
//! imported from a host allocation.

use alloc::sync::Arc;
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use core::ptr::NonNull;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

use ash::vk;

use super::fd::each_bit;
use super::rules::{
    check_exportable, check_host_import, check_one, check_support, Direction, ExternalError,
    ExternalSupport,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::memory::{MemoryAllocator, RawExternal};

const OPAQUE_FD: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD;
const HOST: vk::ExternalMemoryHandleTypeFlags =
    vk::ExternalMemoryHandleTypeFlags::HOST_ALLOCATION_EXT;

/// Memory exported from a buffer, with what an importer needs to know.
#[derive(Debug)]
pub struct ExportedMemory {
    /// The handle; an import takes it over.
    pub fd: OwnedFd,
    /// The one handle type `fd` is.
    pub handle_type: vk::ExternalMemoryHandleTypeFlags,
    /// The exported allocation's size, which an opaque fd import repeats.
    pub size: u64,
    /// The exported allocation's memory type, which an opaque fd import
    /// repeats; the importer's device must match the exporter's.
    pub memory_type_index: u32,
}

impl Buffer {
    /// A buffer whose memory can be exported as the `handle_types`.
    pub fn new_exportable(
        allocator: &Arc<MemoryAllocator>,
        desc: &BufferDesc<'_>,
        handle_types: vk::ExternalMemoryHandleTypeFlags,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        for handle in each_bit(handle_types.as_raw()) {
            needs_extension_for(device, handle)?;
            let support = buffer_support(device, desc.usage, handle);
            check_support(&support, handle, Direction::Export)?;
        }
        Self::create(allocator, desc, handle_types, |request| {
            allocator.allocate_external(request, RawExternal::Export(handle_types))
        })
    }

    /// Exports the buffer's memory as `handle_type`, one of the types it
    /// was made exportable as.
    pub fn export_memory(
        &self,
        handle_type: vk::ExternalMemoryHandleTypeFlags,
    ) -> Result<ExportedMemory, VulkanError> {
        let (exportable, size, memory_type_index) = self.memory().export_info().unwrap_or((
            vk::ExternalMemoryHandleTypeFlags::empty(),
            0,
            0,
        ));
        check_exportable(exportable.as_raw(), handle_type.as_raw())?;
        let info = vk::MemoryGetFdInfoKHR::default()
            .memory(self.memory().memory())
            .handle_type(handle_type);
        let fns = memory_fd(self.memory().device())?;
        // SAFETY: the memory was allocated exportable as `handle_type`.
        let raw = unsafe { fns.get_memory_fd(&info) }.during("vkGetMemoryFdKHR")?;
        Ok(ExportedMemory {
            // SAFETY: the export just made this descriptor for us alone.
            fd: unsafe { OwnedFd::from_raw_fd(raw) },
            handle_type,
            size,
            memory_type_index,
        })
    }

    /// A buffer bound to imported `memory`. The import owns the descriptor
    /// once the memory is allocated; until then a failure closes it.
    pub fn import_memory(
        allocator: &Arc<MemoryAllocator>,
        desc: &BufferDesc<'_>,
        memory: ExportedMemory,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        let handle = memory.handle_type;
        check_one(handle.as_raw())?;
        needs_extension_for(device, handle.as_raw())?;
        let support = buffer_support(device, desc.usage, handle.as_raw());
        check_support(&support, handle.as_raw(), Direction::Import)?;
        let (type_bits, size) = import_type_bits(device, &memory)?;
        let external = RawExternal::ImportFd {
            handle_type: handle,
            fd: memory.fd.as_raw_fd(),
            type_bits,
            size,
        };
        let imported = Cell::new(false);
        let made = Self::create(allocator, desc, handle, |request| {
            let block = allocator.allocate_external(request, external)?;
            imported.set(true);
            Ok(block)
        });
        if imported.get() {
            // The allocation owns the descriptor now, and closes it when freed.
            let _taken = memory.fd.into_raw_fd();
        }
        made
    }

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
        Self::create(allocator, desc, HOST, |request| {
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

/// The memory types `memory` may be imported into, and the allocation
/// size an opaque fd must repeat.
fn import_type_bits(
    device: &DeviceShared,
    memory: &ExportedMemory,
) -> Result<(u32, Option<u64>), VulkanError> {
    if memory.handle_type == OPAQUE_FD {
        // Opaque fds can't be asked; they repeat the exporter's type.
        let bit = 1_u32.checked_shl(memory.memory_type_index).unwrap_or(0);
        return Ok((bit, Some(memory.size)));
    }
    let mut properties = vk::MemoryFdPropertiesKHR::default();
    // SAFETY: `fd` is open and of this one handle type.
    unsafe {
        memory_fd(device)?.get_memory_fd_properties(
            memory.handle_type,
            memory.fd.as_raw_fd(),
            &mut properties,
        )
    }
    .during("vkGetMemoryFdPropertiesKHR")?;
    Ok((properties.memory_type_bits, None))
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

fn memory_fd(
    device: &DeviceShared,
) -> Result<&ash::khr::external_memory_fd::Device, ExternalError> {
    device
        .extension_fns
        .external_memory_fd
        .as_ref()
        .ok_or(ExternalError::NeedsExtension("VK_KHR_external_memory_fd"))
}

/// Refuses an fd handle type whose extension the device didn't enable.
fn needs_extension_for(device: &DeviceShared, handle: u32) -> Result<(), ExternalError> {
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
fn buffer_support(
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
