//! `vkAllocateMemory` for allocations gpu-allocator can't make: those with
//! structures it doesn't chain, such as a memory priority or an external
//! handle to export or import.

use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::NonNull;

use ash::vk;

use super::placement::{fallback_type, find_memory_type};
use super::retry::first_with_room;
use super::{AllocationRequest, MemoryAllocator, MemoryError, MemoryTarget};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// One `VkDeviceMemory` of its own, mapped for its lifetime when host visible
/// and not imported from host memory.
#[derive(Debug)]
pub(super) struct RawMemory {
    pub memory: vk::DeviceMemory,
    pub size: u64,
    pub type_index: u32,
    pub properties: vk::MemoryPropertyFlags,
    pub exportable: vk::ExternalMemoryHandleTypeFlags,
    pub mapped: Option<NonNull<c_void>>,
}

/// What to chain to a raw allocation besides the dedicated resource.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RawOptions<'a> {
    pub(crate) priority: Option<f32>,
    pub(crate) external: RawExternal<'a>,
}

/// An external handle a raw allocation exports or imports.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum RawExternal<'a> {
    #[default]
    None,
    /// Memory that can be exported as these handle types.
    Export(vk::ExternalMemoryHandleTypeFlags),
    /// Memory imported from `fd`, which Vulkan owns once `taken` is set.
    /// `type_bits` limits the memory types; `size` overrides the
    /// requirement, as an opaque fd needs its exporter's size.
    #[cfg_attr(not(unix), expect(dead_code, reason = "only Unix imports descriptors"))]
    ImportFd {
        handle_type: vk::ExternalMemoryHandleTypeFlags,
        fd: i32,
        type_bits: u32,
        size: Option<u64>,
        /// Set once `fd` is no longer the caller's to close, even if the
        /// allocation fails later, as when mapping it does.
        taken: &'a Cell<bool>,
    },
    /// Memory imported from the `size` bytes of a host allocation at
    /// `pointer`, which must outlive it.
    ImportHost {
        pointer: NonNull<c_void>,
        type_bits: u32,
        size: u64,
    },
}

impl RawExternal<'_> {
    /// Whether this imports a descriptor that can't be used again.
    pub(super) fn is_spent(&self) -> bool {
        matches!(self, Self::ImportFd { taken, .. } if taken.get())
    }
}

// SAFETY: the mapped pointer is only dereferenced through `HostMapping`,
// which `MemoryBlock` hands out to one user at a time.
unsafe impl Send for RawMemory {}
// SAFETY: as above; shared references never touch the pointer.
unsafe impl Sync for RawMemory {}

/// Allocates memory for `request`'s resource alone, with `options` chained.
pub(super) fn allocate(
    allocator: &MemoryAllocator,
    request: &AllocationRequest<'_>,
    options: &RawOptions<'_>,
) -> Result<RawMemory, VulkanError> {
    let (type_bits, size) = match options.external {
        RawExternal::ImportFd {
            type_bits, size, ..
        } => (type_bits, size),
        RawExternal::ImportHost {
            type_bits, size, ..
        } => (type_bits, Some(size)),
        RawExternal::None | RawExternal::Export(_) => (u32::MAX, None),
    };
    let size = size.unwrap_or(request.requirements.size);
    let first = choose_type(allocator, request, type_bits)?;
    let fallback = match options.external {
        RawExternal::None | RawExternal::Export(_) => fallback_type(
            request.usage,
            request.requirements.memory_type_bits,
            &allocator.memory_types,
        ),
        // Memory to import is where it is.
        RawExternal::ImportFd { .. } | RawExternal::ImportHost { .. } => None,
    };
    let (type_index, memory) = first_with_room(first, fallback, |type_index| {
        allocate_chained(allocator, request, options, type_index, size)
    })?;
    let properties = allocator.memory_types[type_index as usize];
    let exportable = match options.external {
        RawExternal::Export(types) => types,
        _ => vk::ExternalMemoryHandleTypeFlags::empty(),
    };
    let mut raw = RawMemory {
        memory,
        size,
        type_index,
        properties,
        exportable,
        mapped: None,
    };
    let host_import = matches!(options.external, RawExternal::ImportHost { .. });
    let device = &allocator.device;
    if properties.contains(vk::MemoryPropertyFlags::HOST_VISIBLE) && !host_import {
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

/// The memory type for `request` among `type_bits`, which an import limits.
fn choose_type(
    allocator: &MemoryAllocator,
    request: &AllocationRequest<'_>,
    type_bits: u32,
) -> Result<u32, MemoryError> {
    let required = request.usage.required_flags();
    find_memory_type(
        request.requirements.memory_type_bits & type_bits,
        required,
        request.usage.preferred_flags(),
        &allocator.memory_types,
    )
    .ok_or(MemoryError::NoMemoryType(required))
}

/// `vkAllocateMemory` with the dedicated resource, priority, address flag
/// and external handle `options` and `request` ask for chained.
fn allocate_chained(
    allocator: &MemoryAllocator,
    request: &AllocationRequest<'_>,
    options: &RawOptions<'_>,
    type_index: u32,
    size: u64,
) -> Result<vk::DeviceMemory, VulkanError> {
    let mut dedicated = dedicated_to(request.target, options.external);
    let mut priority =
        vk::MemoryPriorityAllocateInfoEXT::default().priority(options.priority.unwrap_or(0.5));
    let mut flags =
        vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
    let mut export = vk::ExportMemoryAllocateInfo::default();
    let mut import_fd = vk::ImportMemoryFdInfoKHR::default();
    let mut import_host = vk::ImportMemoryHostPointerInfoEXT::default();
    let mut info = vk::MemoryAllocateInfo::default()
        .allocation_size(size)
        .memory_type_index(type_index);
    if let Some(dedicated) = dedicated.as_mut() {
        info = info.push_next(dedicated);
    }
    match options.external {
        RawExternal::None => {}
        RawExternal::Export(types) => {
            export = export.handle_types(types);
            info = info.push_next(&mut export);
        }
        RawExternal::ImportFd {
            handle_type, fd, ..
        } => {
            import_fd = import_fd.handle_type(handle_type).fd(fd);
            info = info.push_next(&mut import_fd);
        }
        RawExternal::ImportHost { pointer, .. } => {
            import_host = import_host
                .handle_type(vk::ExternalMemoryHandleTypeFlags::HOST_ALLOCATION_EXT)
                .host_pointer(pointer.as_ptr());
            info = info.push_next(&mut import_host);
        }
    }
    if options.priority.is_some() {
        info = info.push_next(&mut priority);
    }
    if request.device_address {
        info = info.push_next(&mut flags);
    }
    // SAFETY: the type index is in range for this device, and the chained
    // structures' features, extensions and handles were checked by the caller.
    let memory = unsafe { allocator.device.device.allocate_memory(&info, None) };
    if let RawExternal::ImportFd { taken, .. } = options.external {
        let failure_closes_it = allocator.device.workarounds().failed_import_closes_fd;
        taken.set(memory.is_ok() || failure_closes_it);
    }
    memory.during("vkAllocateMemory")
}

/// The resource the memory is dedicated to, if any. Host memory is
/// imported whole, and sparse pages back many places, so neither is
/// dedicated to one resource.
fn dedicated_to(
    target: MemoryTarget,
    external: RawExternal<'_>,
) -> Option<vk::MemoryDedicatedAllocateInfo<'static>> {
    let info = vk::MemoryDedicatedAllocateInfo::default();
    match (target, external) {
        (_, RawExternal::ImportHost { .. })
        | (MemoryTarget::Sparse { .. } | MemoryTarget::VideoSession, _) => None,
        (MemoryTarget::Buffer(buffer), _) => Some(info.buffer(buffer)),
        (MemoryTarget::Image(image), _) => Some(info.image(image)),
    }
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
