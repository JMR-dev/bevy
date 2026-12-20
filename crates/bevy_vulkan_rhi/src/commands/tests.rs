//! Device tests for recording, submission and retention.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{CommandError, CommandPool, QueueTimeline};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryError, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, TestDevice};

const WAIT: Duration = Duration::from_secs(10);

struct Fixture {
    allocator: Arc<MemoryAllocator>,
    timeline: Arc<QueueTimeline>,
}

fn fixture(test: &TestDevice) -> Fixture {
    let config = AllocatorConfig {
        device_block_size: 4 << 20,
        host_block_size: 4 << 20,
        transient_block_size: 4 << 20,
        dedicated_threshold: 1 << 20,
    };
    Fixture {
        allocator: MemoryAllocator::new(&test.device, config).expect("allocator"),
        timeline: QueueTimeline::new(&test.device, QueueRole::Graphics).expect("timeline"),
    }
}

fn buffer(fixture: &Fixture, name: &str, size: u64, memory: MemoryUsage) -> Arc<Buffer> {
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    let desc = BufferDesc {
        name,
        size,
        usage,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&fixture.allocator, &desc).expect("buffer")
}

/// A timeline semaphore the host signals, to hold a submission back.
struct Gate {
    device: Arc<crate::device::DeviceShared>,
    semaphore: vk::Semaphore,
}

impl Gate {
    fn new(test: &TestDevice) -> Self {
        let mut kind =
            vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
        // SAFETY: plain object creation on a live device.
        let semaphore = unsafe { test.device.raw().create_semaphore(&info, None) }.unwrap();
        Self {
            device: test.device.clone(),
            semaphore,
        }
    }

    fn wait_info(&self) -> vk::SemaphoreSubmitInfo<'static> {
        vk::SemaphoreSubmitInfo::default()
            .semaphore(self.semaphore)
            .value(1)
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
    }

    fn open(&self) {
        let info = vk::SemaphoreSignalInfo::default()
            .semaphore(self.semaphore)
            .value(1);
        // SAFETY: the semaphore is a timeline at 0, and 1 is greater.
        unsafe { self.device.raw().signal_semaphore(&info) }.unwrap();
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        // SAFETY: tests open the gate and wait for the work behind it first.
        unsafe { self.device.raw().destroy_semaphore(self.semaphore, None) };
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn copies_fills_and_updates_buffers() {
    let Some(test) = test_device("copies_fills_and_updates_buffers") else {
        return;
    };
    let fixture = fixture(&test);
    let upload = buffer(&fixture, "upload", 64, MemoryUsage::Upload);
    let local = buffer(&fixture, "local", 64, MemoryUsage::DeviceLocal);
    let readback = buffer(&fixture, "readback", 64, MemoryUsage::Readback);
    upload.map().unwrap().write(0, &[7; 64]).unwrap();

    let mut pool = CommandPool::new(&fixture.timeline, "copies").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: each transfer is separated from the next use by a barrier below.
    unsafe {
        recorder
            .memory_barrier(&[Access::HostWrite], &[Access::TransferRead])
            .unwrap();
        recorder
            .copy_buffer(&upload, &local, &[vk::BufferCopy::default().size(64)])
            .unwrap();
        recorder
            .buffer_barrier(&local, &[Access::TransferWrite], &[Access::TransferWrite])
            .unwrap();
        recorder.fill_buffer(&local, 16, 16, 0x0101_0101).unwrap();
        recorder
            .buffer_barrier(&local, &[Access::TransferWrite], &[Access::TransferWrite])
            .unwrap();
        recorder.update_buffer(&local, 32, &[2; 8]).unwrap();
        recorder
            .buffer_barrier(&local, &[Access::TransferWrite], &[Access::TransferRead])
            .unwrap();
        recorder
            .copy_buffer(&local, &readback, &[vk::BufferCopy::default().size(64)])
            .unwrap();
        recorder
            .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
            .unwrap();
    }
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores, and the list's commands are synchronized above.
    let submission = unsafe { fixture.timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(fixture.timeline.wait(submission, WAIT).unwrap());

    let mut out = [0_u8; 64];
    readback.map().unwrap().read(0, &mut out).unwrap();
    let mut expected = [7_u8; 64];
    expected[16..32].fill(1);
    expected[32..40].fill(2);
    assert_eq!(out, expected);
    drop((upload, local, readback, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn retains_resources_until_maintained_and_guards_host_access() {
    let Some(test) = test_device("retains_resources_until_maintained_and_guards_host_access")
    else {
        return;
    };
    let fixture = fixture(&test);
    let gate = Gate::new(&test);
    let readback = buffer(&fixture, "gated", 16, MemoryUsage::Readback);
    let weak = Arc::downgrade(&readback);
    let mut pool = CommandPool::new(&fixture.timeline, "gated").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the fill finishes before the host reads, by the wait below.
    unsafe { recorder.fill_buffer(&readback, 0, 16, 5).unwrap() };
    recorder
        .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    let list = recorder.finish().unwrap();
    // SAFETY: the gate is a timeline semaphore the host signals below.
    let submission = unsafe {
        fixture
            .timeline
            .submit(vec![list], &[gate.wait_info()], &[])
    }
    .unwrap();

    assert!(matches!(
        readback.map(),
        Err(VulkanError::Memory(MemoryError::InUseByGpu))
    ));
    assert!(matches!(
        pool.reset(),
        Err(VulkanError::Command(CommandError::PoolBusy))
    ));
    drop(readback);
    assert!(
        weak.upgrade().is_some(),
        "the submission keeps the buffer alive"
    );
    assert_eq!(fixture.timeline.maintain(usize::MAX), 0);

    gate.open();
    assert!(fixture.timeline.wait(submission, WAIT).unwrap());
    assert_eq!(fixture.timeline.maintain(usize::MAX), 1);
    assert!(weak.upgrade().is_none(), "maintain released the buffer");
    assert!(pool.reset().is_ok());
    drop((pool, gate, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn sync_validation_reports_a_missing_barrier() {
    const TEST: &str = "sync_validation_reports_a_missing_barrier";
    let Some(mut test) = test_device(TEST) else {
        return;
    };
    if !test.validation_enabled() {
        crate::test_support::skip(TEST, &"the validation layer is off");
        return test.finish();
    }
    let fixture = fixture(&test);
    let target = buffer(&fixture, "raced", 16, MemoryUsage::DeviceLocal);
    let mut pool = CommandPool::new(&fixture.timeline, "race").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: deliberately unsynchronized; the GPU writes the same bytes twice
    // in either order, which is harmless but a hazard by the spec.
    unsafe {
        recorder.fill_buffer(&target, 0, 16, 1).unwrap();
        recorder.fill_buffer(&target, 0, 16, 2).unwrap();
    }
    test.expect_validation_error("SYNC-HAZARD-WRITE-AFTER-WRITE");
    drop(recorder.finish().unwrap());
    drop((target, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn maintain_releases_at_most_its_budget() {
    let Some(test) = test_device("maintain_releases_at_most_its_budget") else {
        return;
    };
    let fixture = fixture(&test);
    let mut pool = CommandPool::new(&fixture.timeline, "budget").unwrap();
    let mut last = None;
    for _ in 0..3 {
        let list = pool.begin().unwrap().finish().unwrap();
        // SAFETY: empty command buffers, no semaphores.
        last = Some(unsafe { fixture.timeline.submit(vec![list], &[], &[]) }.unwrap());
    }
    assert!(fixture.timeline.wait(last.unwrap(), WAIT).unwrap());
    assert_eq!(fixture.timeline.maintain(1), 1);
    assert_eq!(test.device.maintain(usize::MAX), 2);
    assert!(pool.reset().is_ok());
    drop((pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn checks_recording_arguments() {
    let Some(test) = test_device("checks_recording_arguments") else {
        return;
    };
    let fixture = fixture(&test);
    assert!(matches!(
        QueueTimeline::new(&test.device, QueueRole::Graphics),
        Err(VulkanError::Command(CommandError::TimelineTaken))
    ));
    let small = buffer(&fixture, "small", 16, MemoryUsage::DeviceLocal);
    let mut pool = CommandPool::new(&fixture.timeline, "checks").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: every call below is rejected before it records anything.
    unsafe {
        let copy = [vk::BufferCopy::default().src_offset(8).size(16)];
        assert!(matches!(
            recorder.copy_buffer(&small, &small, &copy),
            Err(VulkanError::Command(CommandError::OutOfRange { .. }))
        ));
        assert!(matches!(
            recorder.fill_buffer(&small, 2, 4, 0),
            Err(VulkanError::Command(CommandError::Misaligned(_)))
        ));
        assert!(matches!(
            recorder.update_buffer(&small, 0, &[0; 3]),
            Err(VulkanError::Command(CommandError::Misaligned(_)))
        ));
    }
    drop(recorder.finish().unwrap());
    drop((small, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn clears_an_image_with_dynamic_rendering() {
    let Some(test) = test_device("clears_an_image_with_dynamic_rendering") else {
        return;
    };
    let fixture = fixture(&test);
    let target = RawTarget::new(&fixture);
    let range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1);
    let mut pool = CommandPool::new(&fixture.timeline, "render").unwrap();
    let mut recorder = pool.begin().unwrap();
    let attachment = [vk::RenderingAttachmentInfo::default()
        .image_view(target.view)
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)];
    let info = vk::RenderingInfo::default()
        .render_area(vk::Rect2D::default().extent(vk::Extent2D {
            width: 4,
            height: 4,
        }))
        .layer_count(1)
        .color_attachments(&attachment);
    // SAFETY: the image outlives the submission, which is waited on below, and
    // the barriers move it into and out of the attachment layout.
    unsafe {
        let discard = Contents::Discard;
        recorder
            .image_barrier(
                target.image,
                range,
                &[],
                &[Access::ColorAttachmentWrite],
                discard,
            )
            .unwrap();
        recorder.begin_rendering(&info);
        recorder.end_rendering();
        let after = [Access::TransferRead];
        let keep = Contents::Keep;
        recorder
            .image_barrier(
                target.image,
                range,
                &[Access::ColorAttachmentWrite],
                &after,
                keep,
            )
            .unwrap();
    }
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores; the list is synchronized above.
    let submission = unsafe { fixture.timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(fixture.timeline.wait(submission, WAIT).unwrap());
    drop((target, pool, fixture));
    test.finish();
}

/// A 4x4 color image made with raw calls, until the images slice wraps them.
struct RawTarget {
    device: Arc<crate::device::DeviceShared>,
    image: vk::Image,
    view: vk::ImageView,
    memory: vk::DeviceMemory,
}

impl RawTarget {
    fn new(fixture: &Fixture) -> Self {
        let device = fixture.allocator.device().clone();
        let raw = device.raw();
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::R8G8B8A8_UNORM)
            .extent(vk::Extent3D {
                width: 4,
                height: 4,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC);
        // SAFETY: plain object creation and binding on a live device; the
        // memory type comes from the image's own requirements.
        unsafe {
            let image = raw.create_image(&info, None).unwrap();
            let requirements = raw.get_image_memory_requirements(image);
            let type_index = requirements.memory_type_bits.trailing_zeros();
            let allocate = vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(type_index);
            let memory = raw.allocate_memory(&allocate, None).unwrap();
            raw.bind_image_memory(image, memory, 0).unwrap();
            let view_info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(vk::Format::R8G8B8A8_UNORM)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(1)
                        .layer_count(1),
                );
            let view = raw.create_image_view(&view_info, None).unwrap();
            Self {
                device,
                image,
                view,
                memory,
            }
        }
    }
}

impl Drop for RawTarget {
    fn drop(&mut self) {
        // SAFETY: the test waited for the work that used the image.
        unsafe {
            self.device.raw().destroy_image_view(self.view, None);
            self.device.raw().destroy_image(self.image, None);
            self.device.raw().free_memory(self.memory, None);
        }
    }
}
