//! Device tests for what video coding scopes hold: only video work, in
//! primary lists.

use alloc::sync::Arc;

use ash::vk;

use super::device_tests::{
    decode_fixture, decode_profile, empty_parameters, session_desc, video_device, RESET,
};
use super::{video_capabilities, VideoSession};
use crate::buffer::Buffer;
use crate::commands::{CommandError, CommandPool, CommandRecorder, SecondaryUsage};
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::MemoryUsage;
use crate::test_fixture::Fixture;

const LAYOUT: vk::ImageLayout = vk::ImageLayout::GENERAL;

fn command_error(result: Result<(), VulkanError>) -> CommandError {
    match result {
        Err(VulkanError::Command(error)) => error,
        other => panic!("refused by a check: {other:?}"),
    }
}

fn transfer_image(fixture: &Fixture) -> Arc<Image> {
    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    let desc = ImageDesc::new("transfers", vk::Format::R8G8B8A8_UNORM, usage);
    Image::new(&fixture.allocator, &desc).unwrap()
}

/// What each transfer between `buffer` and `image` returns.
fn try_transfers(
    recorder: &mut CommandRecorder<'_>,
    buffer: &Arc<Buffer>,
    image: &Arc<Image>,
) -> [Result<(), VulkanError>; 10] {
    let color = vk::ClearColorValue::default();
    let depth = vk::ClearDepthStencilValue::default();
    let ranges = [full_range(image)];
    let nearest = vk::Filter::NEAREST;
    // SAFETY: the callers' scope makes each of these refuse to record, and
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
#[ignore = "needs a Vulkan device"]
fn coding_scopes_refuse_transfers() {
    let Some(test) = video_device("coding_scopes_refuse_transfers") else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let fixture = decode_fixture(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let parameters = empty_parameters(&session);
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    let buffer = fixture.buffer(&[0; 16], usage, MemoryUsage::Upload);
    let image = transfer_image(&fixture);
    fixture.run(|recorder| {
        // SAFETY: the session is reset before anything else.
        unsafe {
            recorder
                .begin_video_coding(&session, Some(&parameters), &[], None)
                .unwrap();
            recorder.control_video_coding(&RESET).unwrap();
        }
        for (index, result) in try_transfers(recorder, &buffer, &image)
            .into_iter()
            .enumerate()
        {
            let refused = command_error(result);
            assert!(
                matches!(
                    refused,
                    CommandError::Invalid("transfers record outside video coding")
                ),
                "transfer {index}: {refused:?}"
            );
        }
        recorder.end_video_coding().unwrap();
    });
    drop((parameters, session, buffer, image, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn coding_scopes_begin_in_primary_lists() {
    let Some(test) = video_device("coding_scopes_begin_in_primary_lists") else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let fixture = decode_fixture(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let parameters = empty_parameters(&session);
    let mut pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let mut recorder = pool.begin_secondary(&SecondaryUsage::Standalone).unwrap();
    // SAFETY: the call is refused before it records.
    let begun = unsafe { recorder.begin_video_coding(&session, Some(&parameters), &[], None) };
    let refused = command_error(begun);
    assert!(
        matches!(
            refused,
            CommandError::Invalid("video coding records in primary lists")
        ),
        "{refused:?}"
    );
    drop(recorder.finish().unwrap());
    drop((pool, parameters, session, fixture));
    test.finish();
}
