//! `vkAllocateMemory` for allocations gpu-allocator can't make: those with
//! structures it doesn't chain, such as a memory priority.

use core::ffi::c_void;
use core::ptr::NonNull;

use ash::vk;

use super::placement::find_memory_type;
use super::{AllocationRequest, MemoryAllocator, MemoryError, MemoryTarget};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// One `VkDeviceMemory` of its own, mapped for its lifetime when host visible.
#[derive(Debug)]
pub(super) struct RawMemory {
    pub memory: vk::DeviceMemory,
    pub size: u64,
    pub properties: vk::MemoryPropertyFlags,
    pub mapped: Option<NonNull<c_void>>,
}

// SAFETY: the mapped pointer is only dereferenced through `HostMapping`,
// which `MemoryBlock` hands out to one user at a time.
unsafe impl Send for RawMemory {}
// SAFETY: as above; shared references never touch the pointer.
unsafe impl Sync for RawMemory {}

/// Allocates dedicated memory for `request.buffer`, with `priority` chained.
pub(super) fn allocate(
    allocator: &MemoryAllocator,
    request: &AllocationRequest<'_>,
    priority: Option<f32>,
) -> Result<RawMemory, VulkanError> {
    let required = request.usage.required_flags();
    let type_index = find_memory_type(
        request.requirements.memory_type_bits,
        required,
        request.usage.preferred_flags(),
        &allocator.memory_types,
    )
    .ok_or(MemoryError::NoMemoryType(required))?;
    let mut dedicated = match request.target {
        MemoryTarget::Buffer(buffer) => vk::MemoryDedicatedAllocateInfo::default().buffer(buffer),
        MemoryTarget::Image(image) => vk::MemoryDedicatedAllocateInfo::default().image(image),
    };
    let mut priority_info =
        vk::MemoryPriorityAllocateInfoEXT::default().priority(priority.unwrap_or(0.5));
    let mut flags =
        vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
    let mut info = vk::MemoryAllocateInfo::default()
        .allocation_size(request.requirements.size)
        .memory_type_index(type_index)
        .push_next(&mut dedicated);
    if priority.is_some() {
        info = info.push_next(&mut priority_info);
    }
    if request.device_address {
        info = info.push_next(&mut flags);
    }
    let device = &allocator.device;
    // SAFETY: the type index is in range for this device, and the chained
    // structures' features and extensions were checked by the caller.
    let memory =
        unsafe { device.device.allocate_memory(&info, None) }.during("vkAllocateMemory")?;
    let properties = allocator.memory_types[type_index as usize];
    let mut raw = RawMemory {
        memory,
        size: request.requirements.size,
        properties,
        mapped: None,
    };
    if properties.contains(vk::MemoryPropertyFlags::HOST_VISIBLE) {
        match map(device, &raw) {
            Ok(pointer) => raw.mapped = Some(pointer),
            Err(error) => {
                // SAFETY: the memory was just allocated and is unused.
                unsafe { device.device.free_memory(memory, None) };
                return Err(error);
            }
        }
    }
    Ok(raw)
}

/// Maps the whole allocation, through `vkMapMemory2KHR` when it is enabled.
fn map(device: &DeviceShared, raw: &RawMemory) -> Result<NonNull<c_void>, VulkanError> {
    let mut pointer = core::ptr::null_mut();
    match &device.extension_fns.map_memory2 {
        Some(map_memory2) => {
            let info = vk::MemoryMapInfoKHR::default()
                .memory(raw.memory)
                .offset(0)
                .size(vk::WHOLE_SIZE);
            // SAFETY: the memory is host visible and not mapped yet.
            unsafe {
                (map_memory2.fp().map_memory2_khr)(device.device.handle(), &info, &mut pointer)
            }
            .result()
            .during("vkMapMemory2KHR")?;
        }
        None => {
            // SAFETY: the memory is host visible and not mapped yet.
            pointer = unsafe {
                device
                    .device
                    .map_memory(raw.memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())
            }
            .during("vkMapMemory")?;
        }
    }
    NonNull::new(pointer).ok_or(VulkanError::Call {
        call: "vkMapMemory (returned null)",
        result: vk::Result::ERROR_MEMORY_MAP_FAILED,
    })
}

/// Unmaps and frees `raw`.
///
/// # Safety
/// No resource bound to the memory may be in use, and nothing may use the
/// mapped pointer afterward.
pub(super) unsafe fn free(device: &DeviceShared, raw: &RawMemory) {
    if raw.mapped.is_some() {
        unmap(device, raw.memory);
    }
    // SAFETY: the caller guarantees nothing uses the memory.
    unsafe { device.device.free_memory(raw.memory, None) };
}

fn unmap(device: &DeviceShared, memory: vk::DeviceMemory) {
    match &device.extension_fns.map_memory2 {
        Some(map_memory2) => {
            let info = vk::MemoryUnmapInfoKHR::default().memory(memory);
            // SAFETY: the memory is mapped, and the caller of `free` stopped using it.
            let result =
                unsafe { (map_memory2.fp().unmap_memory2_khr)(device.device.handle(), &info) };
            if let Err(error) = result.result() {
                tracing::error!("vkUnmapMemory2KHR failed: {error}");
            }
        }
        // SAFETY: as above.
        None => unsafe { device.device.unmap_memory(memory) },
    }
}
