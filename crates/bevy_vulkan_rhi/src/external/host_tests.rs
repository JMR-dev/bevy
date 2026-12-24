//! Device tests for buffers bound to memory imported from a host allocation.

use alloc::alloc::{alloc_zeroed, dealloc};
use alloc::sync::Arc;
use core::alloc::Layout;
use core::ffi::c_void;
use core::ptr::NonNull;

use ash::vk;

use super::{host_import_alignment, ExternalError};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::triangle_scene::submit_and_wait;
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device_offering, TestDevice};

pub(super) const SIZE: u64 = 64 * 1024;

fn host_device(test_name: &'static str) -> Option<(TestDevice, Arc<MemoryAllocator>)> {
    let mut request = DeviceRequest::default();
    request
        .extensions
        .push(ash::ext::external_memory_host::NAME);
    let test = test_device_offering(test_name, &request)?;
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    Some((test, allocator))
}

pub(super) fn desc(usage: vk::BufferUsageFlags) -> BufferDesc<'static> {
    BufferDesc {
        name: "shared",
        size: SIZE,
        usage,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    }
}

/// A zeroed, aligned host allocation, freed on drop.
struct HostRegion {
    pointer: NonNull<u8>,
    layout: Layout,
}

impl HostRegion {
    fn new(size: usize, alignment: usize) -> Self {
        let layout = Layout::from_size_align(size, alignment).unwrap();
        // SAFETY: the layout has a nonzero size.
        let pointer = NonNull::new(unsafe { alloc_zeroed(layout) }).expect("host memory");
        Self { pointer, layout }
    }

    fn words(&self) -> &[u32] {
        // SAFETY: the region is initialized, aligned for u32 and alive.
        unsafe { core::slice::from_raw_parts(self.pointer.as_ptr().cast(), self.layout.size() / 4) }
    }
}

impl Drop for HostRegion {
    fn drop(&mut self) {
        // SAFETY: allocated with this layout; the buffer using it is gone.
        unsafe { dealloc(self.pointer.as_ptr(), self.layout) };
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn imports_host_memory_the_gpu_then_fills() {
    let Some((test, allocator)) = host_device("imports_host_memory_the_gpu_then_fills") else {
        return;
    };
    let alignment = host_import_alignment(&test.device).unwrap();
    let region = HostRegion::new(SIZE as usize, alignment as usize);
    let desc = desc(vk::BufferUsageFlags::TRANSFER_DST);
    let pointer: NonNull<c_void> = region.pointer.cast();
    // SAFETY: the region outlives the buffer, and the host only reads it
    // after the GPU work below has finished.
    let buffer = unsafe { Buffer::import_host_memory(&allocator, &desc, pointer) }.unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "host import").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: nothing else uses the buffer; the barrier makes the fill
    // visible to the host read after the wait.
    unsafe { recorder.fill_buffer(&buffer, 0, SIZE, 0x5eed_5eed) }.unwrap();
    recorder
        .buffer_barrier(&buffer, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    submit_and_wait(&timeline, recorder.finish().unwrap());
    assert!(region.words().iter().all(|&word| word == 0x5eed_5eed));
    drop((pool, timeline, buffer, allocator));
    drop(region);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_misaligned_host_memory() {
    let Some((test, allocator)) = host_device("refuses_misaligned_host_memory") else {
        return;
    };
    let alignment = host_import_alignment(&test.device).unwrap();
    let region = HostRegion::new(2 * SIZE as usize, alignment as usize);
    // SAFETY: four bytes into the region, still inside it.
    let shifted = unsafe { NonNull::new_unchecked(region.pointer.as_ptr().add(4)) };
    // SAFETY: refused before Vulkan sees the pointer.
    let refused = unsafe {
        Buffer::import_host_memory(
            &allocator,
            &desc(vk::BufferUsageFlags::TRANSFER_DST),
            shifted.cast(),
        )
    };
    assert!(
        matches!(
            refused,
            Err(VulkanError::External(ExternalError::Misaligned { .. }))
        ),
        "{refused:?}"
    );
    drop(allocator);
    drop(region);
    test.finish();
}
