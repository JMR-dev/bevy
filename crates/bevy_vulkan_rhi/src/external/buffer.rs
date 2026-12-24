//! Buffers whose memory is shared through opaque fds or dma-bufs.

use alloc::sync::Arc;
use std::os::fd::{AsRawFd, OwnedFd};

use ash::vk;

use super::fd::each_bit;
use super::fd_rules::{check_export, check_import_size};
use super::memory_fd::{dma_buf_size, export_memory_fd, fd_type_bits, hand_over_on_success};
use super::rules::{check_one, check_support, Direction};
use super::support::{buffer_support, needs_extension_for};
use crate::buffer::{Buffer, BufferDesc};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::memory::{MemoryAllocator, RawExternal};

const OPAQUE_FD: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD;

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
