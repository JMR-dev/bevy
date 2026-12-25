//! Device tests for buffers whose memory is shared through opaque fds and
//! dma-bufs.

use alloc::sync::Arc;

use ash::vk;

use super::host_tests::{desc, SIZE};
use super::ExternalError;
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, MemoryAllocator, MemoryError, MemoryUsage};
use crate::pipeline::triangle_scene::submit_and_wait;
use crate::queue_selection::QueueRole;
use crate::test_support::{skip, test_device_offering, TestDevice};

fn memory_device(test_name: &'static str) -> Option<(TestDevice, Arc<MemoryAllocator>)> {
    let mut request = DeviceRequest::default();
    request.extensions.extend([
        ash::khr::external_memory_fd::NAME,
        ash::ext::external_memory_dma_buf::NAME,
    ]);
    let test = test_device_offering(test_name, &request)?;
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    Some((test, allocator))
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

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_unrequested_exports() {
    let Some((test, allocator)) = memory_device("refuses_unrequested_exports") else {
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
    drop((plain, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_to_export_with_a_priority_out_of_range() {
    let test_name = "refuses_to_export_with_a_priority_out_of_range";
    let Some((test, allocator)) = memory_device(test_name) else {
        return;
    };
    let handle = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD;
    for priority in [-0.1, 5.0, f32::NAN] {
        let desc = BufferDesc {
            priority: Some(priority),
            ..desc(vk::BufferUsageFlags::TRANSFER_DST)
        };
        let refused = Buffer::new_exportable(&allocator, &desc, handle);
        assert!(
            matches!(
                refused,
                Err(VulkanError::Memory(MemoryError::InvalidPriority(_)))
            ),
            "{priority}: {refused:?}"
        );
    }
    drop(allocator);
    test.finish();
}
