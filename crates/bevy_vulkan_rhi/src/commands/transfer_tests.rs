//! Device tests for what every transfer needs: something to do, and a
//! place in the list where transfers may record.

use alloc::sync::Arc;

use ash::vk;

use super::{CommandError, CommandPool, CommandRecorder};
use crate::buffer::Buffer;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::MemoryUsage;
use crate::pipeline::triangle_scene::area;
use crate::test_fixture::Fixture;
use crate::test_support::test_device;

const LAYOUT: vk::ImageLayout = vk::ImageLayout::GENERAL;

/// A buffer of 16 bytes that transfers read and write.
pub(crate) fn transfer_buffer(fixture: &Fixture) -> Arc<Buffer> {
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    fixture.buffer(&[0; 16], usage, MemoryUsage::Upload)
}

/// A color image that transfers read and write, with `samples`.
pub(crate) fn transfer_image(fixture: &Fixture, samples: vk::SampleCountFlags) -> Arc<Image> {
    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    let desc = ImageDesc {
        samples,
        ..ImageDesc::new("transfers", vk::Format::R8G8B8A8_UNORM, usage)
    };
    Image::new(&fixture.allocator, &desc).unwrap()
}

/// What each transfer between `buffer` and `image` returns.
///
/// # Safety
/// `recorder` must be where no transfer may record.
pub(crate) unsafe fn try_transfers(
    recorder: &mut CommandRecorder<'_>,
    buffer: &Arc<Buffer>,
    image: &Arc<Image>,
) -> [Result<(), VulkanError>; 10] {
    let color = vk::ClearColorValue::default();
    let depth = vk::ClearDepthStencilValue::default();
    let ranges = [full_range(image)];
    let nearest = vk::Filter::NEAREST;
    // SAFETY: the caller vouches that each of these refuses to record, and
    // none names a region.
    unsafe {
        [
            recorder.copy_buffer(buffer, buffer, &[]),
            recorder.fill_buffer(buffer, 0, 4, 0),
            recorder.update_buffer(buffer, 0, &[0; 4]),
            recorder.copy_buffer_to_image(buffer, image, LAYOUT, &[]),
            recorder.copy_image_to_buffer(image, LAYOUT, buffer, &[]),
            recorder.clear_color_image(image, LAYOUT, color, &ranges),
            recorder.clear_depth_stencil_image(image, LAYOUT, depth, &ranges),
            recorder.copy_image(image, LAYOUT, image, LAYOUT, &[]),
            recorder.blit_image(image, LAYOUT, image, LAYOUT, &[], nearest),
            recorder.resolve_image(image, LAYOUT, image, LAYOUT, &[]),
        ]
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn rendering_refuses_transfers() {
    let Some(test) = test_device("rendering_refuses_transfers") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let buffer = transfer_buffer(&fixture);
    let image = transfer_image(&fixture, vk::SampleCountFlags::TYPE_1);
    let mut pool = CommandPool::new(&fixture.timeline, "rendering").unwrap();
    let mut recorder = pool.begin().unwrap();
    let info = vk::RenderingInfo::default()
        .render_area(area())
        .layer_count(1);
    // SAFETY: the rendering has no attachments, and refuses transfers.
    let refusals = unsafe {
        recorder.begin_rendering(&info);
        let refusals = try_transfers(&mut recorder, &buffer, &image);
        recorder.end_rendering();
        refusals
    };
    for (index, refused) in refusals.into_iter().enumerate() {
        assert!(
            matches!(
                refused,
                Err(VulkanError::Command(CommandError::InsideRendering(
                    "transfers"
                )))
            ),
            "transfer {index}: {refused:?}"
        );
    }
    drop(recorder.finish().unwrap());
    drop((buffer, image, pool, fixture));
    test.finish();
}

/// What each transfer returns when told to do nothing, and why it refuses.
fn try_empty_transfers(
    recorder: &mut CommandRecorder<'_>,
    buffer: &Arc<Buffer>,
    [image, many]: [&Arc<Image>; 2],
) -> [(Result<(), VulkanError>, &'static str); 12] {
    let regions = "a transfer names at least one region";
    let no_bytes = "a copied region has at least one byte";
    let color = vk::ClearColorValue::default();
    let depth = vk::ClearDepthStencilValue::default();
    let nearest = vk::Filter::NEAREST;
    let none = [vk::BufferCopy::default()];
    // SAFETY: each of these refuses to record, and none touches a resource.
    unsafe {
        [
            (recorder.copy_buffer(buffer, buffer, &[]), regions),
            (recorder.copy_buffer(buffer, buffer, &none), no_bytes),
            (
                recorder.fill_buffer(buffer, 0, 0, 0),
                "a fill writes at least 4 bytes",
            ),
            (
                recorder.update_buffer(buffer, 0, &[]),
                "an update writes at least 4 bytes",
            ),
            (
                recorder.copy_buffer_to_image(buffer, image, LAYOUT, &[]),
                regions,
            ),
            (
                recorder.copy_image_to_buffer(image, LAYOUT, buffer, &[]),
                regions,
            ),
            (
                recorder.clear_color_image(image, LAYOUT, color, &[]),
                regions,
            ),
            (
                recorder.clear_depth_stencil_image(image, LAYOUT, depth, &[]),
                regions,
            ),
            (
                recorder.copy_image(image, LAYOUT, image, LAYOUT, &[]),
                regions,
            ),
            (
                recorder.blit_image(image, LAYOUT, image, LAYOUT, &[], nearest),
                regions,
            ),
            (
                recorder.resolve_image(many, LAYOUT, image, LAYOUT, &[]),
                regions,
            ),
            (
                recorder.execute_commands(Vec::new()),
                "execute at least one list",
            ),
        ]
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_transfers_of_nothing() {
    let Some(test) = test_device("refuses_transfers_of_nothing") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let buffer = transfer_buffer(&fixture);
    let image = transfer_image(&fixture, vk::SampleCountFlags::TYPE_1);
    let many = transfer_image(&fixture, vk::SampleCountFlags::TYPE_4);
    let mut pool = CommandPool::new(&fixture.timeline, "nothing").unwrap();
    let mut recorder = pool.begin().unwrap();
    let refusals = try_empty_transfers(&mut recorder, &buffer, [&image, &many]);
    for (index, (refused, reason)) in refusals.into_iter().enumerate() {
        assert!(
            matches!(
                refused,
                Err(VulkanError::Command(CommandError::Invalid(why))) if why == reason
            ),
            "transfer {index}: {refused:?}"
        );
    }
    drop(recorder.finish().unwrap());
    drop((buffer, image, many, pool, fixture));
    test.finish();
}
