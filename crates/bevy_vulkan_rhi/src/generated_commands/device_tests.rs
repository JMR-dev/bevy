//! Device tests for NVIDIA's device-generated commands: draws the GPU
//! reads from a stream, with and without explicit preprocessing, and the
//! checks that refuse bad layouts and executions.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::{
    GeneratedCommands, IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind,
};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandError, CommandPool, CommandRecorder, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::triangle_scene::{
    area, pixel, submit_and_wait, viewport, TriangleScene, SIZE,
};
use crate::pipeline::Pipeline;
use crate::queue_selection::QueueRole;
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

const BLANK: [u8; 4] = [0; 4];
/// One `VkDrawIndirectCommand` drawing the triangle once.
pub(super) const TRIANGLE: [u32; 4] = [3, 1, 0, 0];
const DRAW_STRIDE: u32 = 16;

/// A device with generated graphics commands, or `None` without them.
pub(super) fn generated_device(test_name: &'static str) -> Option<TestDevice> {
    let extension = ash::nv::device_generated_commands::NAME;
    support_for(test_name, &[extension], &["deviceGeneratedCommands"])?;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceDeviceGeneratedCommandsFeaturesNV| {
        f.device_generated_commands(true)
    });
    test_device_with(test_name, &request)
}

pub(super) fn draw_layout(
    test: &TestDevice,
    usage: Usage,
) -> Result<Arc<IndirectCommandsLayout>, VulkanError> {
    let tokens = [Token {
        kind: TokenKind::Draw,
        stream: 0,
        offset: 0,
    }];
    IndirectCommandsLayout::new(
        &test.device,
        &IndirectCommandsLayoutDesc {
            name: "generated draw",
            bind_point: vk::PipelineBindPoint::GRAPHICS,
            usage,
            tokens: &tokens,
            strides: &[DRAW_STRIDE],
        },
    )
}

/// A buffer of `size` bytes for `usage`.
pub(super) fn buffer(
    test: &TestDevice,
    size: u64,
    usage: vk::BufferUsageFlags,
    memory: MemoryUsage,
) -> Arc<Buffer> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = BufferDesc {
        name: "generated commands",
        size,
        usage,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&allocator, &desc).unwrap()
}

/// A host-written stream of `words`.
pub(super) fn stream(test: &TestDevice, words: &[u32]) -> Arc<Buffer> {
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let stream = buffer(test, bytes.len() as u64, usage, MemoryUsage::Upload);
    stream.map().unwrap().write(0, &bytes).unwrap();
    stream
}

/// Preprocess memory for `sequences` sequences of `layout` with
/// `pipeline`.
pub(super) fn preprocess_buffer(
    test: &TestDevice,
    layout: &IndirectCommandsLayout,
    pipeline: Option<&Pipeline>,
    sequences: u32,
) -> Arc<Buffer> {
    let requirements = layout.memory_requirements(pipeline, sequences).unwrap();
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    buffer(test, requirements.size, usage, MemoryUsage::DeviceLocal)
}

/// Draws into the scene's fresh target with `pipeline` bound, after
/// `before` records outside rendering and with `inside` making the draws.
fn record_scene(
    test: &TestDevice,
    scene: &TriangleScene,
    pipeline: &Arc<Pipeline>,
    before: impl FnOnce(&mut CommandRecorder<'_>),
    inside: impl FnOnce(&mut CommandRecorder<'_>),
) {
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "generated scene").unwrap();
    let mut recorder = pool.begin().unwrap();
    before(&mut recorder);
    // SAFETY: the target is fresh; `inside` draws with the state set here.
    unsafe {
        scene.begin(&mut recorder);
        recorder.bind_pipeline(pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        inside(&mut recorder);
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
}

#[test]
#[ignore = "needs a Vulkan device"]
fn executes_a_draw_the_gpu_reads() {
    let Some(test) = generated_device("executes_a_draw_the_gpu_reads") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let layout = draw_layout(&test, Usage::empty()).unwrap();
    let draws = stream(&test, &TRIANGLE);
    let preprocess = preprocess_buffer(&test, &layout, Some(&pipeline), 1);
    let streams = [(&draws, 0)];
    let commands = GeneratedCommands::new(&layout, Some(&pipeline), &streams, 1, &preprocess);
    record_scene(
        &test,
        &scene,
        &pipeline,
        |_| {},
        |recorder| {
            // SAFETY: the stream holds one draw of the bound triangle.
            unsafe { recorder.execute_generated_commands(&commands, false) }.unwrap();
        },
    );
    assert_ne!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), BLANK);
    drop((draws, preprocess, layout, pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn executes_draws_preprocessed_outside_rendering() {
    let Some(test) = generated_device("executes_draws_preprocessed_outside_rendering") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let layout = draw_layout(&test, Usage::EXPLICIT_PREPROCESS).unwrap();
    // The first sequence draws no instances; the second, the triangle.
    let draws = stream(&test, &[3, 0, 0, 0, 3, 1, 0, 0]);
    let preprocess = preprocess_buffer(&test, &layout, Some(&pipeline), 2);
    let streams = [(&draws, 0)];
    let commands = GeneratedCommands::new(&layout, Some(&pipeline), &streams, 2, &preprocess);
    let before = |recorder: &mut CommandRecorder<'_>| {
        recorder.bind_pipeline(&pipeline).unwrap();
        // SAFETY: the stream holds two draws of the bound triangle; the
        // barrier orders preprocessing before execution.
        unsafe { recorder.preprocess_generated_commands(&commands) }.unwrap();
        recorder
            .memory_barrier(&[Access::CommandPreprocessWrite], &[Access::IndirectBuffer])
            .unwrap();
    };
    record_scene(&test, &scene, &pipeline, before, |recorder| {
        // SAFETY: preprocessed above with the same inputs.
        unsafe { recorder.execute_generated_commands(&commands, true) }.unwrap();
    });
    assert_ne!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), BLANK);
    drop((draws, preprocess, layout, pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_executions_the_rules_forbid() {
    let Some(test) = generated_device("refuses_executions_the_rules_forbid") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let layout = draw_layout(&test, Usage::empty()).unwrap();
    let draws = stream(&test, &TRIANGLE);
    let preprocess = preprocess_buffer(&test, &layout, Some(&pipeline), 1);
    let streams = [(&draws, 0)];
    let commands = GeneratedCommands::new(&layout, Some(&pipeline), &streams, 1, &preprocess);
    let no_streams = GeneratedCommands {
        streams: &[],
        ..commands
    };
    let cramped = GeneratedCommands {
        preprocess_size: 4,
        ..commands
    };
    let past_stream = GeneratedCommands {
        sequences: 2,
        ..commands
    };
    let outside = |recorder: &mut CommandRecorder<'_>| {
        // SAFETY: each call is refused before recording.
        unsafe {
            let refused = recorder.execute_generated_commands(&commands, false);
            assert!(matches!(
                refused,
                Err(VulkanError::Command(CommandError::OutsideRendering(_)))
            ));
            let refused = recorder.preprocess_generated_commands(&commands);
            assert!(matches!(
                refused,
                Err(VulkanError::Command(CommandError::Invalid(_)))
            ));
        }
    };
    record_scene(&test, &scene, &pipeline, outside, |recorder| {
        // SAFETY: each call is refused before recording.
        unsafe {
            for bad in [&no_streams, &cramped] {
                let refused = recorder.execute_generated_commands(bad, false);
                assert!(matches!(
                    refused,
                    Err(VulkanError::Command(CommandError::Invalid(_)))
                ));
            }
            let refused = recorder.execute_generated_commands(&past_stream, false);
            assert!(matches!(
                refused,
                Err(VulkanError::Command(CommandError::OutOfRange { .. }))
            ));
        }
    });
    drop((draws, preprocess, layout, pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_layouts_the_rules_forbid() {
    let Some(test) = generated_device("refuses_layouts_the_rules_forbid") else {
        return;
    };
    let tokens = [Token {
        kind: TokenKind::Draw,
        stream: 0,
        offset: 4,
    }];
    let desc = IndirectCommandsLayoutDesc {
        name: "too narrow",
        bind_point: vk::PipelineBindPoint::GRAPHICS,
        usage: Usage::empty(),
        tokens: &tokens,
        strides: &[DRAW_STRIDE],
    };
    let refused = IndirectCommandsLayout::new(&test.device, &desc);
    assert!(matches!(
        refused,
        Err(VulkanError::Command(CommandError::Invalid(_)))
    ));
    let compute = IndirectCommandsLayoutDesc {
        bind_point: vk::PipelineBindPoint::COMPUTE,
        tokens: &[Token {
            kind: TokenKind::Dispatch,
            stream: 0,
            offset: 0,
        }],
        ..desc
    };
    let refused = IndirectCommandsLayout::new(&test.device, &compute);
    assert!(matches!(
        refused,
        Err(VulkanError::Command(CommandError::FeatureNotEnabled(
            "deviceGeneratedCompute"
        )))
    ));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn generated_commands_need_the_extension() {
    let Some(test) = test_device("generated_commands_need_the_extension") else {
        return;
    };
    let refused = draw_layout(&test, Usage::empty());
    assert!(matches!(
        refused,
        Err(VulkanError::Command(CommandError::NeedsExtension(_)))
    ));
    test.finish();
}
