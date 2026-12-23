//! Device tests for buffers whose memory is shared through opaque fds and
//! dma-bufs, or imported from a host allocation.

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
use crate::test_support::{skip, test_device_offering, TestDevice};

const SIZE: u64 = 64 * 1024;

fn memory_device(test_name: &'static str) -> Option<(TestDevice, Arc<MemoryAllocator>)> {
    let mut request = DeviceRequest::default();
    request.extensions.extend([
        ash::khr::external_memory_fd::NAME,
        ash::ext::external_memory_dma_buf::NAME,
        ash::ext::external_memory_host::NAME,
    ]);
    let test = test_device_offering(test_name, &request)?;
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    Some((test, allocator))
}

fn desc(usage: vk::BufferUsageFlags) -> BufferDesc<'static> {
    BufferDesc {
        name: "shared",
        size: SIZE,
        usage,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn shares_buffer_memory_through_opaque_fds_and_dma_bufs() {
    let test_name = "shares_buffer_memory_through_opaque_fds_and_dma_bufs";
    let Some((test, allocator)) = memory_device(test_name) else {
        return;
    };
    let desc = desc(vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST);
    for handle in [
        vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD,
        vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
    ] {
        let source = match Buffer::new_exportable(&allocator, &desc, handle) {
            Err(VulkanError::External(ExternalError::Unsupported(what))) => {
                skip(test_name, &format_args!("{handle:?}: {what}"));
                continue;
            }
            made => made.unwrap(),
        };
        let pattern: Vec<u8> = (0..SIZE).map(|byte| (byte % 251) as u8).collect();
        source.map().unwrap().write(0, &pattern).unwrap();
        let exported = source.export_memory(handle).unwrap();
        // An opaque fd repeats the exporter's memory type; a dma-buf takes
        // the types the driver allows, only device-local ones on NVIDIA.
        let import_desc = if handle == vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD {
            desc
        } else {
            BufferDesc {
                memory: MemoryUsage::DeviceLocal,
                ..desc
            }
        };
        // SAFETY: just exported on this device from a buffer like this one.
        let imported = unsafe { Buffer::import_memory(&allocator, &import_desc, exported) }
            .unwrap_or_else(|error| panic!("{handle:?}: {error}"));
        let read = read_through_gpu(&test, &allocator, &imported);
        assert!(read == pattern, "{handle:?}: the import sees other bytes");
        drop((source, imported));
    }
    drop(allocator);
    test.finish();
}

/// Drivers may share memory as either type and still not as both.
#[test]
#[ignore = "needs a Vulkan device"]
fn makes_buffers_exportable_only_as_types_that_go_together() {
    let test_name = "makes_buffers_exportable_only_as_types_that_go_together";
    let Some((test, allocator)) = memory_device(test_name) else {
        return;
    };
    let both = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD
        | vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let desc = desc(vk::BufferUsageFlags::TRANSFER_SRC);
    match Buffer::new_exportable(&allocator, &desc, both) {
        Ok(buffer) => {
            let refused = buffer.export_memory(both);
            assert!(
                matches!(
                    refused,
                    Err(VulkanError::External(ExternalError::Unsupported(
                        "one handle type"
                    )))
                ),
                "{refused:?}"
            );
        }
        Err(VulkanError::External(ExternalError::Unsupported("handle types together"))) => {}
        Err(error) => panic!("{error}"),
    }
    drop(allocator);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_an_opaque_fd_smaller_than_the_buffer() {
    let test_name = "refuses_an_opaque_fd_smaller_than_the_buffer";
    let Some((test, allocator)) = memory_device(test_name) else {
        return;
    };
    let handle = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD;
    let desc = desc(vk::BufferUsageFlags::TRANSFER_DST);
    let source = Buffer::new_exportable(&allocator, &desc, handle).unwrap();
    let exported = source.export_memory(handle).unwrap();
    let larger = BufferDesc {
        size: exported.size * 16,
        ..desc
    };
    // SAFETY: refused before Vulkan sees the descriptor.
    let refused = unsafe { Buffer::import_memory(&allocator, &larger, exported) };
    assert!(
        matches!(
            refused,
            Err(VulkanError::External(ExternalError::Unsupported(
                "imported memory smaller than the resource needs"
            )))
        ),
        "{refused:?}"
    );
    drop((source, allocator));
    test.finish();
}

/// `buffer`'s bytes, copied by the GPU into a buffer the host reads.
fn read_through_gpu(
    test: &TestDevice,
    allocator: &Arc<MemoryAllocator>,
    buffer: &Arc<Buffer>,
) -> Vec<u8> {
    let readback = Buffer::new(
        allocator,
        &BufferDesc {
            memory: MemoryUsage::Readback,
            ..desc(vk::BufferUsageFlags::TRANSFER_DST)
        },
    )
    .unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "read back").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the host wrote the source before this submission, which makes
    // the write visible; the barrier orders the copy before the host read.
    unsafe { recorder.copy_buffer(buffer, &readback, &[vk::BufferCopy::default().size(SIZE)]) }
        .unwrap();
    recorder
        .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    submit_and_wait(&timeline, recorder.finish().unwrap());
    let mut read = vec![0_u8; SIZE as usize];
    readback.map().unwrap().read(0, &mut read).unwrap();
    read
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
    let Some((test, allocator)) = memory_device("imports_host_memory_the_gpu_then_fills") else {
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
fn refuses_unrequested_exports_and_misaligned_host_memory() {
    let test_name = "refuses_unrequested_exports_and_misaligned_host_memory";
    let Some((test, allocator)) = memory_device(test_name) else {
        return;
    };
    let plain = Buffer::new(&allocator, &desc(vk::BufferUsageFlags::TRANSFER_DST)).unwrap();
    let refused = plain.export_memory(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
    assert!(
        matches!(
            refused,
            Err(VulkanError::External(ExternalError::Unsupported(
                "a handle type the object was made to export"
            )))
        ),
        "{refused:?}"
    );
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
    drop((plain, allocator));
    drop(region);
    test.finish();
}
