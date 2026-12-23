//! Buffers whose memory is shared through opaque fds or dma-bufs, or
//! imported from a host allocation.

use alloc::sync::Arc;
use core::ffi::c_void;
use core::ptr::NonNull;
use std::os::fd::{AsRawFd, OwnedFd};

use ash::vk;

use super::fd::each_bit;
use super::memory_fd::{export_memory_fd, hand_over_on_success};
use super::rules::{
    check_export, check_host_import, check_import_size, check_one, check_support, Direction,
    ExternalError, ExternalSupport,
};
use super::support::{dma_buf_size, fd_type_bits, needs_extension_for};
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
    /// A buffer whose memory can be exported as each of the `handle_types`,
    /// which the device must support together.
    pub fn new_exportable(
        allocator: &Arc<MemoryAllocator>,
        desc: &BufferDesc<'_>,
        handle_types: vk::ExternalMemoryHandleTypeFlags,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        for handle in each_bit(handle_types.as_raw()) {
            needs_extension_for(device, handle)?;
            let support = buffer_support(device, desc.usage, handle);
            check_export(&support, handle, handle_types.as_raw())?;
        }
        Self::create(allocator, desc, handle_types, &[], |request| {
            allocator.allocate_external(request, RawExternal::Export(handle_types))
        })
    }

    /// Exports the buffer's memory as `handle_type`, one of the types it
    /// was made exportable as.
    pub fn export_memory(
        &self,
        handle_type: vk::ExternalMemoryHandleTypeFlags,
    ) -> Result<ExportedMemory, VulkanError> {
        let fd = export_memory_fd(self.bound_memory()?, handle_type)?;
        let (_, size, memory_type_index) = self.bound_memory()?.export_info().unwrap_or_default();
        Ok(ExportedMemory {
            fd,
            handle_type,
            size,
            memory_type_index,
        })
    }

    /// A buffer bound to imported `memory`. The import owns the descriptor
    /// once the memory is allocated; until then a failure closes it.
    ///
    /// # Safety
    /// `memory.fd` must be of type `memory.handle_type`. An opaque fd must
    /// come from [`Buffer::export_memory`] or its like on the same physical
    /// device and driver, with the size and memory type of that export, and
    /// from a buffer made with the same size, usage and handle types.
    pub unsafe fn import_memory(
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
        let available = match size {
            Some(size) => size,
            None => dma_buf_size(&memory.fd)?,
        };
        hand_over_on_success(memory.fd, |fd, taken| {
            let external = RawExternal::ImportFd {
                handle_type: handle,
                fd,
                type_bits,
                size,
                taken,
            };
            Self::create(allocator, desc, handle, &[], |request| {
                check_import_size(available, request.requirements.size)?;
                allocator.allocate_external(request, external)
            })
        })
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
    let bits = fd_type_bits(device, memory.handle_type, memory.fd.as_raw_fd())?;
    Ok((bits, None))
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
