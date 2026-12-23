//! Device tests for what video coding scopes hold: only video work, in
//! primary lists.

use alloc::sync::Arc;

use ash::vk;

use super::decode_device_tests::status_pool;
use super::device_tests::{
    decode_fixture, decode_profile, empty_parameters, inline_query_device, session_desc,
    video_device, RESET,
};
use super::{video_capabilities, VideoSession, VideoSessionDesc};
use crate::buffer::Buffer;
use crate::commands::inside_rendering_tests::{assert_refused_inside_rendering, row};
use crate::commands::{CommandError, CommandPool, CommandRecorder, SecondaryUsage};
use crate::descriptor::{BindingDesc, PipelineLayout, SetBacking, SetLayoutCache, SetLayoutDesc};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::MemoryUsage;
use crate::pipeline::test_modules::test_module;
use crate::pipeline::{ComputePipelineDesc, Pipeline, ShaderStage};
use crate::test_fixture::Fixture;

const SCALE: &[u8] = include_bytes!("../test_shaders/scale.comp.spv");
const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const LAYOUT: vk::ImageLayout = vk::ImageLayout::GENERAL;

fn command_error(result: Result<(), VulkanError>) -> CommandError {
    match result {
        Err(VulkanError::Command(error)) => error,
        other => panic!("refused by a check: {other:?}"),
    }
}

/// Whether `error` refuses a command because a coding scope is active.
fn in_a_scope(error: &CommandError) -> bool {
    matches!(
        error,
        CommandError::Invalid("transfers and binds record outside video coding")
    )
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
            assert!(in_a_scope(&refused), "transfer {index}: {refused:?}");
        }
        recorder.end_video_coding().unwrap();
    });
    drop((parameters, session, buffer, image, fixture));
    test.finish();
}

/// A compute pipeline, which any device can make.
fn compute_pipeline(device: &Arc<DeviceShared>) -> Arc<Pipeline> {
    let binding = |number| BindingDesc::new(number, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE);
    let set_desc = SetLayoutDesc {
        bindings: alloc::vec![binding(0), binding(1)],
        backing: SetBacking::Pool,
    };
    let set_layout = SetLayoutCache::new(device).get(&set_desc).unwrap();
    let push = vk::PushConstantRange {
        stage_flags: COMPUTE,
        offset: 0,
        size: 4,
    };
    let layout = PipelineLayout::new(device, "layout", &[set_layout], &[push]).unwrap();
    let module = test_module(device, "scale", SCALE);
    let stage = ShaderStage::new(COMPUTE, &module);
    Pipeline::compute(&ComputePipelineDesc::new("scale", &layout, stage)).unwrap()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn coding_scopes_refuse_binds() {
    let Some(test) = video_device("coding_scopes_refuse_binds") else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let fixture = decode_fixture(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let parameters = empty_parameters(&session);
    let pipeline = compute_pipeline(&test.device);
    fixture.run(|recorder| {
        // SAFETY: the session is reset before anything else.
        unsafe {
            recorder
                .begin_video_coding(&session, Some(&parameters), &[], None)
                .unwrap();
            recorder.control_video_coding(&RESET).unwrap();
        }
        let binds = [
            recorder.bind_pipeline(&pipeline),
            recorder.bind_shaders(&[(COMPUTE, None)]),
        ];
        for (index, result) in binds.into_iter().enumerate() {
            let refused = command_error(result);
            assert!(in_a_scope(&refused), "bind {index}: {refused:?}");
        }
        recorder.end_video_coding().unwrap();
    });
    drop((parameters, session, pipeline, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn inline_query_sessions_refuse_begun_queries() {
    let name = "inline_query_sessions_refuse_begun_queries";
    let Some(test) = inline_query_device(name) else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let fixture = decode_fixture(&test);
    let Some(status) = status_pool(name, &test, &fixture) else {
        return;
    };
    let desc = VideoSessionDesc {
        flags: vk::VideoSessionCreateFlagsKHR::INLINE_QUERIES,
        ..session_desc(&test, &caps)
    };
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let parameters = empty_parameters(&session);
    fixture.run(|recorder| {
        // SAFETY: the session and the query are reset before any use.
        let begun = unsafe {
            recorder.reset_queries(&status, 0, 1).unwrap();
            recorder
                .begin_video_coding(&session, Some(&parameters), &[], None)
                .unwrap();
            recorder.control_video_coding(&RESET).unwrap();
            recorder.begin_query(&status, 0, false)
        };
        let refused = command_error(begun);
        assert!(
            matches!(
                refused,
                CommandError::Invalid("queries don't begin with an inline query session bound")
            ),
            "{refused:?}"
        );
        recorder.end_video_coding().unwrap();
    });
    drop((parameters, session, status, fixture));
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

#[test]
#[ignore = "needs a Vulkan device"]
fn rendering_refuses_coding_scopes() {
    let Some(test) = video_device("rendering_refuses_coding_scopes") else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let fixture = decode_fixture(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let begin = row("begin_video_coding", "video coding scopes", |recorder| {
        // SAFETY: the scope is refused before it records.
        unsafe { recorder.begin_video_coding(&session, None, &[], None) }
    });
    let graphics = Fixture::new(&test);
    assert_refused_inside_rendering(&graphics.timeline, vec![begin]);
    drop((session, graphics, fixture));
    test.finish();
}
