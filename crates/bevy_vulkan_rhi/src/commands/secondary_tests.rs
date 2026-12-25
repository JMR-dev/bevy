//! Device tests for secondary command lists.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::gate::while_pending;
use super::{CommandError, CommandPool, QueueTimeline, SecondaryUsage};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::test_device;

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
const WAIT: Duration = Duration::from_secs(10);

fn readback(allocator: &Arc<MemoryAllocator>) -> Arc<Buffer> {
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    let desc = BufferDesc {
        name: "readback",
        size: 64,
        usage,
        memory: MemoryUsage::Readback,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

fn read(buffer: &Buffer) -> [u8; 64] {
    let mut bytes = [0_u8; 64];
    buffer.map().unwrap().read(0, &mut bytes).unwrap();
    bytes
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn executes_standalone_secondary_lists() {
    let Some(test) = test_device("executes_standalone_secondary_lists") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let target = readback(&allocator);
    let mut secondary_pool = CommandPool::new(&timeline, "secondary").unwrap();
    let mut secondary = secondary_pool
        .begin_secondary(&SecondaryUsage::Standalone)
        .unwrap();
    // SAFETY: the primary orders the fill before the host read.
    unsafe { secondary.fill_buffer(&target, 0, 64, 0x0908_0706) }.unwrap();
    let secondary = secondary.finish().unwrap();
    // SAFETY: the list is refused before anything is submitted.
    let refused = unsafe { timeline.submit(vec![secondary], &[], &[]) };
    assert!(matches!(
        refused,
        Err(VulkanError::Command(CommandError::WrongLevel))
    ));

    let mut secondary = secondary_pool
        .begin_secondary(&SecondaryUsage::Standalone)
        .unwrap();
    // SAFETY: as above.
    unsafe { secondary.fill_buffer(&target, 0, 64, 0x0908_0706) }.unwrap();
    let secondary = secondary.finish().unwrap();
    let mut pool = CommandPool::new(&timeline, "primary").unwrap();
    let mut primary = pool.begin().unwrap();
    let nested = pool_list(&mut secondary_pool);
    // SAFETY: refused before recording.
    let primary_list = unsafe { primary.execute_commands(vec![nested]) };
    assert!(matches!(
        primary_list,
        Err(VulkanError::Command(CommandError::WrongLevel))
    ));
    // SAFETY: a standalone list, executed outside rendering.
    unsafe { primary.execute_commands(vec![secondary]) }.unwrap();
    primary
        .buffer_barrier(&target, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    let list = primary.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());
    assert!(read(&target).chunks(4).all(|word| word == [6, 7, 8, 9]));
    timeline.maintain(usize::MAX);
    secondary_pool.reset().unwrap();
    drop((target, pool, secondary_pool, timeline, allocator));
    test.finish();
}

/// A finished primary list, to show that only secondaries can be executed.
fn pool_list(pool: &mut CommandPool) -> super::CommandList {
    pool.begin().unwrap().finish().unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_primary_keeps_the_lists_it_executes_until_it_finishes() {
    let Some(test) = test_device("a_primary_keeps_the_lists_it_executes_until_it_finishes") else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut secondary_pool = CommandPool::new(&timeline, "secondary").unwrap();
    let mut secondary = secondary_pool
        .begin_secondary(&SecondaryUsage::Standalone)
        .unwrap();
    let kept = Arc::new(0_u8);
    let watched = Arc::downgrade(&kept);
    secondary.retain(kept);
    let secondary = secondary.finish().unwrap();

    let mut pool = CommandPool::new(&timeline, "primary").unwrap();
    let mut primary = pool.begin().unwrap();
    // SAFETY: a standalone list with no commands, executed outside rendering.
    unsafe { primary.execute_commands(vec![secondary]) }.unwrap();
    // Checked before submitting, so a list that was dropped never runs.
    assert_eq!(watched.strong_count(), 1, "while recording");
    let list = primary.finish().unwrap();
    assert_eq!(watched.strong_count(), 1, "once recorded");
    let (kept_count, reset) = while_pending(&test, &timeline, list, || {
        (watched.strong_count(), secondary_pool.reset())
    });
    assert_eq!(kept_count, 1, "while pending");
    assert!(
        matches!(reset, Err(VulkanError::Command(CommandError::PoolBusy))),
        "{reset:?}"
    );
    assert_eq!(watched.strong_count(), 0, "once finished");
    secondary_pool.reset().unwrap();
    drop((pool, secondary_pool, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn executes_secondary_lists_inside_rendering() {
    let Some(test) = test_device("executes_secondary_lists_inside_rendering") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let target = readback(&allocator);
    let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
    let extent = vk::Extent3D {
        width: 4,
        height: 4,
        depth: 1,
    };
    let image = Image::new(
        &allocator,
        &ImageDesc {
            extent,
            ..ImageDesc::new("target", RGBA8, usage)
        },
    )
    .unwrap();
    let view = ImageView::new(
        &image,
        &ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D),
    )
    .unwrap();
    let area = vk::Rect2D::default().extent(vk::Extent2D {
        width: 4,
        height: 4,
    });

    let mut secondary_pool = CommandPool::new(&timeline, "secondary").unwrap();
    let formats = [RGBA8];
    let inside = SecondaryUsage::InsideRendering {
        color_formats: &formats,
        depth_format: vk::Format::UNDEFINED,
        stencil_format: vk::Format::UNDEFINED,
        samples: vk::SampleCountFlags::TYPE_1,
    };
    let mut secondary = secondary_pool.begin_secondary(&inside).unwrap();
    let clear = [vk::ClearAttachment {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        color_attachment: 0,
        clear_value: vk::ClearValue {
            color: vk::ClearColorValue {
                float32: [0.0, 1.0, 0.0, 1.0],
            },
        },
    }];
    let rect = [vk::ClearRect {
        rect: area,
        base_array_layer: 0,
        layer_count: 1,
    }];
    // SAFETY: refused before recording, since rendering is in progress.
    let nested = unsafe { secondary.begin_rendering(&vk::RenderingInfo::default()) };
    assert!(
        matches!(
            nested,
            Err(VulkanError::Command(CommandError::InsideRendering(
                "renderings"
            )))
        ),
        "{nested:?}"
    );
    // SAFETY: the list runs inside the primary's rendering, over its area.
    unsafe { secondary.clear_attachments(&clear, &rect) }.unwrap();
    let secondary = secondary.finish().unwrap();
    let misplaced = secondary_pool
        .begin_secondary(&inside)
        .unwrap()
        .finish()
        .unwrap();

    let mut pool = CommandPool::new(&timeline, "primary").unwrap();
    let mut primary = pool.begin().unwrap();
    // SAFETY: refused before recording.
    let cleared = unsafe { primary.clear_attachments(&clear, &rect) };
    assert!(
        matches!(
            cleared,
            Err(VulkanError::Command(CommandError::OutsideRendering(
                "attachment clears"
            )))
        ),
        "{cleared:?}"
    );
    // SAFETY: refused before recording.
    let outside = unsafe { primary.execute_commands(vec![misplaced]) };
    assert!(matches!(
        outside,
        Err(VulkanError::Command(CommandError::SecondaryContext(_)))
    ));
    let attachment = [vk::RenderingAttachmentInfo::default()
        .image_view(view.raw())
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::DONT_CARE)
        .store_op(vk::AttachmentStoreOp::STORE)];
    let info = vk::RenderingInfo::default()
        .flags(vk::RenderingFlags::CONTENTS_SECONDARY_COMMAND_BUFFERS)
        .render_area(area)
        .layer_count(1)
        .color_attachments(&attachment);
    let range = full_range(&image);
    let region = vk::BufferImageCopy::default()
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1),
        )
        .image_extent(extent);
    // SAFETY: the image moves through its layouts in order; the view is
    // retained for the rendering.
    unsafe {
        primary
            .image_barrier_on(
                &image,
                range,
                &[],
                &[Access::ColorAttachmentWrite],
                Contents::Discard,
            )
            .unwrap();
        primary.retain(view.clone());
        primary.begin_rendering(&info).unwrap();
        primary.execute_commands(vec![secondary]).unwrap();
        primary.end_rendering();
        primary
            .image_barrier_on(
                &image,
                range,
                &[Access::ColorAttachmentWrite],
                &[Access::TransferRead],
                Contents::Keep,
            )
            .unwrap();
        primary
            .copy_image_to_buffer(
                &image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                &target,
                &[region],
            )
            .unwrap();
    }
    primary
        .buffer_barrier(&target, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    let list = primary.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());
    assert!(read(&target)
        .chunks(4)
        .all(|texel| texel == [0, 255, 0, 255]));
    timeline.maintain(usize::MAX);
    drop((
        target,
        view,
        image,
        pool,
        secondary_pool,
        timeline,
        allocator,
    ));
    test.finish();
}
