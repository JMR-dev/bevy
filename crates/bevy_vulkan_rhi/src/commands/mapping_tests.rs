//! Device tests that a submission and the host never hold a buffer at once.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{CommandList, CommandPool, QueueTimeline};
use crate::buffer::{Buffer, BufferDesc};
use crate::error::VulkanError;
use crate::memory::{
    AllocatorConfig, HostAccess, Lifetime, MemoryAllocator, MemoryError, MemoryUsage,
};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, TestDevice};

const WAIT: Duration = Duration::from_secs(10);
const SIZE: u64 = 16;

fn buffer(test: &TestDevice, memory: MemoryUsage) -> Arc<Buffer> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = BufferDesc {
        name: "mapped",
        size: SIZE,
        usage: vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&allocator, &desc).unwrap()
}

fn copy(pool: &mut CommandPool, from: &Arc<Buffer>, to: &Arc<Buffer>) -> CommandList {
    let mut recorder = pool.begin().unwrap();
    let whole = vk::BufferCopy::default().size(SIZE);
    // SAFETY: nothing else in the list uses the buffers.
    unsafe { recorder.copy_buffer(from, to, &[whole]) }.unwrap();
    recorder.finish().unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn submitting_is_refused_while_the_host_maps_a_buffer() {
    let Some(test) = test_device("submitting_is_refused_while_the_host_maps_a_buffer") else {
        return;
    };
    let source = buffer(&test, MemoryUsage::Upload);
    let target = buffer(&test, MemoryUsage::Readback);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "mapped").unwrap();

    for mapped in [&source, &target] {
        let list = copy(&mut pool, &source, &target);
        let mapping = mapped.map().unwrap();
        // SAFETY: the submission needs no semaphores.
        let refused = unsafe { timeline.submit(vec![list], &[], &[]) };
        assert!(
            matches!(
                refused,
                Err(VulkanError::Memory(MemoryError::AlreadyMapped))
            ),
            "{refused:?}"
        );
        drop(mapping);
        assert!(source.map().is_ok(), "the refusal released the source");
        assert!(target.map().is_ok(), "the refusal released the target");
    }

    source.map().unwrap().write(0, &[3; 16]).unwrap();
    let list = copy(&mut pool, &source, &target);
    // SAFETY: the submission needs no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());
    let mut copied = [0; 16];
    target.map().unwrap().read(0, &mut copied).unwrap();
    assert_eq!(copied, [3; 16]);
    drop((pool, timeline, source, target));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn submitting_is_allowed_while_the_host_writes_unused_parts() {
    let Some(test) = test_device("submitting_is_allowed_while_the_host_writes_unused_parts") else {
        return;
    };
    let source = buffer(&test, MemoryUsage::Upload);
    let target = buffer(&test, MemoryUsage::Readback);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "unused parts").unwrap();
    let list = copy(&mut pool, &source, &target);
    let block = source.bound_memory().unwrap();
    let mapping = block.map(HostAccess::UnusedParts).unwrap();
    // SAFETY: the submission needs no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    drop(mapping);
    assert!(timeline.wait(submission, WAIT).unwrap());
    drop((pool, timeline, source, target));
    test.finish();
}
