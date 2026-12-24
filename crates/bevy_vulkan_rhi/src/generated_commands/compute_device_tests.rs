//! Device tests for NVIDIA's generated compute commands: dispatches whose
//! push constants, and even pipelines, the GPU reads from a stream.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::device_tests::{buffer, preprocess_buffer, stream};
use super::{
    GeneratedCommands, IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind,
};
use crate::barrier::{Access, Shader};
use crate::buffer::Buffer;
use crate::commands::{CommandError, CommandRecorder};
use crate::descriptor::{DescriptorAllocator, PipelineLayout};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, MemoryAllocator, MemoryUsage};
use crate::pipeline::compute_tests::{scale_layout, scale_set, storage, COMPUTE, SCALE, VALUES};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::{ComputePipelineDesc, Pipeline, ShaderStage};
use crate::test_fixture::Fixture;
use crate::test_support::{skip_under_gpu_assisted, support_for, test_device_with, TestDevice};

const MULTIPLIER: u32 = 3;
const GROUPS: u32 = VALUES / 64;

/// A device with generated compute commands that bind pipelines, or
/// `None` without them.
pub(super) fn compute_device(test_name: &'static str) -> Option<TestDevice> {
    let extensions = [
        ash::nv::device_generated_commands::NAME,
        ash::nv::device_generated_commands_compute::NAME,
    ];
    let features = [
        "deviceGeneratedCommands",
        "deviceGeneratedCompute",
        "deviceGeneratedComputePipelines",
    ];
    support_for(test_name, &extensions, &features)?;
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceDeviceGeneratedCommandsFeaturesNV| {
        f.device_generated_commands(true)
    });
    features.enable(
        |f: vk::PhysicalDeviceDeviceGeneratedCommandsComputeFeaturesNV| {
            f.device_generated_compute(true)
                .device_generated_compute_pipelines(true)
        },
    );
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
    test_device_with(test_name, &request)
}

/// A compute device for tests that run generated dispatches. GPU-assisted
/// validation (layer 1.4.363) stalls the GPU on them, as its
/// instrumentation doesn't reach dispatches built from pipeline metadata.
fn dispatch_device(test_name: &'static str) -> Option<TestDevice> {
    if skip_under_gpu_assisted(test_name, "stalls generated dispatches") {
        return None;
    }
    compute_device(test_name)
}

/// The scale shader as a pipeline generated commands can bind, with its
/// metadata buffer.
pub(super) fn indirect_scale(
    test: &TestDevice,
    layout: &Arc<PipelineLayout>,
) -> (Arc<Pipeline>, Arc<Buffer>) {
    let module = test_module(&test.device, "scale", SCALE);
    let desc =
        ComputePipelineDesc::new("indirect scale", layout, ShaderStage::new(COMPUTE, &module));
    let requirements = test_pipelines::compute_indirect_requirements(&desc).unwrap();
    let usage = vk::BufferUsageFlags::TRANSFER_DST
        | vk::BufferUsageFlags::INDIRECT_BUFFER
        | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let metadata = buffer(test, requirements.size, usage, MemoryUsage::DeviceLocal);
    let pipeline = test_pipelines::compute_indirect(&desc, (&metadata, 0)).unwrap();
    (pipeline, metadata)
}

pub(super) fn layout_of(
    test: &TestDevice,
    tokens: &[Token<'_>],
    stride: u32,
) -> Arc<IndirectCommandsLayout> {
    let desc = IndirectCommandsLayoutDesc {
        name: "generated dispatch",
        bind_point: vk::PipelineBindPoint::COMPUTE,
        usage: Usage::empty(),
        tokens,
        strides: &[stride],
    };
    IndirectCommandsLayout::new(&test.device, &desc).unwrap()
}

/// Scales `0..VALUES` with `record` making the dispatch, after the scale
/// set is bound, and returns what the shader wrote.
fn scaled_by(
    test: &TestDevice,
    layout: &Arc<PipelineLayout>,
    record: impl FnOnce(&mut CommandRecorder<'_>),
) -> Vec<u32> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let source = storage(&allocator, "source", MemoryUsage::Upload);
    let destination = storage(&allocator, "destination", MemoryUsage::Readback);
    let input: Vec<u8> = (0..VALUES).flat_map(u32::to_ne_bytes).collect();
    source.map().unwrap().write(0, &input).unwrap();
    let descriptors = DescriptorAllocator::new(&test.device);
    let set = scale_set(&descriptors, layout, (&source, &destination));
    Fixture::new(test).run(|recorder| {
        recorder
            .bind_descriptor_sets(vk::PipelineBindPoint::COMPUTE, layout, 0, &[&set], &[])
            .unwrap();
        record(recorder);
        let written = [Access::ShaderStorageWrite(Shader::Compute)];
        recorder
            .buffer_barrier(&destination, &written, &[Access::HostRead])
            .unwrap();
    });
    let mut output = vec![0_u8; input.len()];
    destination.map().unwrap().read(0, &mut output).unwrap();
    output
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| u32::from_ne_bytes(*bytes))
        .collect()
}

fn expected() -> Vec<u32> {
    (0..VALUES).map(|value| value * MULTIPLIER).collect()
}

pub(super) fn push_token<'a>(layout: &'a Arc<PipelineLayout>, offset: u32) -> Token<'a> {
    Token {
        kind: TokenKind::PushConstant {
            layout,
            stages: COMPUTE,
            offset: 0,
            size: 4,
        },
        stream: 0,
        offset,
    }
}

pub(super) fn dispatch_token(offset: u32) -> Token<'static> {
    Token {
        kind: TokenKind::Dispatch,
        stream: 0,
        offset,
    }
}

/// Saves `pipeline`'s metadata for generated commands, then orders that
/// write before them.
fn update_metadata(recorder: &mut CommandRecorder<'_>, pipeline: &Arc<Pipeline>) {
    // SAFETY: nothing in flight reads the metadata yet.
    unsafe { recorder.update_pipeline_indirect_buffer(pipeline) }.unwrap();
    recorder
        .memory_barrier(&[Access::TransferWrite], &[Access::IndirectBuffer])
        .unwrap();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn dispatches_push_constants_the_gpu_reads() {
    let Some(test) = dispatch_device("dispatches_push_constants_the_gpu_reads") else {
        return;
    };
    let (_layouts, layout) = scale_layout(&test);
    let (pipeline, metadata) = indirect_scale(&test, &layout);
    let tokens = [push_token(&layout, 0), dispatch_token(4)];
    let generated = layout_of(&test, &tokens, 16);
    let inputs = stream(&test, &[MULTIPLIER, GROUPS, 1, 1]);
    let preprocess = preprocess_buffer(&test, &generated, Some(&pipeline), 1);
    let streams = [(&inputs, 0)];
    let commands = GeneratedCommands::new(&generated, Some(&pipeline), &streams, 1, &preprocess);
    let output = scaled_by(&test, &layout, |recorder| {
        recorder.bind_pipeline(&pipeline).unwrap();
        update_metadata(recorder, &pipeline);
        // SAFETY: the stream holds a push and a dispatch of the bound
        // pipeline, whose set is bound.
        unsafe { recorder.execute_generated_commands(&commands, false) }.unwrap();
    });
    assert_eq!(output, expected());
    drop((inputs, preprocess, generated, pipeline, metadata, layout));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn dispatches_pipelines_the_gpu_picks() {
    let Some(test) = dispatch_device("dispatches_pipelines_the_gpu_picks") else {
        return;
    };
    let (_layouts, layout) = scale_layout(&test);
    let (pipeline, metadata) = indirect_scale(&test, &layout);
    let tokens = [
        Token {
            kind: TokenKind::Pipeline,
            stream: 0,
            offset: 0,
        },
        push_token(&layout, 8),
        dispatch_token(12),
    ];
    let generated = layout_of(&test, &tokens, 24);
    let address = pipeline.indirect_address().unwrap();
    let words = [
        address as u32,
        (address >> 32) as u32,
        MULTIPLIER,
        GROUPS,
        1,
        1,
    ];
    let inputs = stream(&test, &words);
    let preprocess = preprocess_buffer(&test, &generated, None, 1);
    let streams = [(&inputs, 0)];
    let commands = GeneratedCommands::new(&generated, None, &streams, 1, &preprocess);
    let output = scaled_by(&test, &layout, |recorder| {
        update_metadata(recorder, &pipeline);
        // SAFETY: the stream names the scale pipeline, kept alive below,
        // and holds its push and dispatch; its set is bound.
        unsafe { recorder.execute_generated_commands(&commands, false) }.unwrap();
    });
    assert_eq!(output, expected());
    drop((inputs, preprocess, generated, pipeline, metadata, layout));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_pipelines_without_metadata() {
    let Some(test) = compute_device("refuses_pipelines_without_metadata") else {
        return;
    };
    let (_layouts, layout) = scale_layout(&test);
    let module = test_module(&test.device, "scale", SCALE);
    let desc = ComputePipelineDesc::new("plain scale", &layout, ShaderStage::new(COMPUTE, &module));
    let plain = test_pipelines::compute(&desc).unwrap();
    assert!(matches!(
        plain.indirect_address(),
        Err(VulkanError::Command(CommandError::Invalid(_)))
    ));
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let no_transfer = buffer(&test, 4096, usage, MemoryUsage::DeviceLocal);
    assert!(matches!(
        test_pipelines::compute_indirect(&desc, (&no_transfer, 0)),
        Err(VulkanError::Command(CommandError::MissingUsage(_)))
    ));
    let usage = usage | vk::BufferUsageFlags::TRANSFER_DST;
    let metadata = buffer(&test, 4096, usage, MemoryUsage::DeviceLocal);
    assert!(matches!(
        test_pipelines::compute_indirect(&desc, (&metadata, u64::MAX)),
        Err(VulkanError::Command(CommandError::OutOfRange {
            offset: u64::MAX,
            buffer_size: 4096,
            ..
        }))
    ));
    let tokens = [push_token(&layout, 0), dispatch_token(4)];
    let generated = layout_of(&test, &tokens, 16);
    let inputs = stream(&test, &[MULTIPLIER, GROUPS, 1, 1]);
    let preprocess = buffer(
        &test,
        1 << 20,
        vk::BufferUsageFlags::INDIRECT_BUFFER,
        MemoryUsage::DeviceLocal,
    );
    let streams = [(&inputs, 0)];
    let commands = GeneratedCommands::new(&generated, Some(&plain), &streams, 1, &preprocess);
    Fixture::new(&test).run(|recorder| {
        // SAFETY: refused before recording.
        let refused = unsafe { recorder.update_pipeline_indirect_buffer(&plain) };
        assert!(matches!(
            refused,
            Err(VulkanError::Command(CommandError::Invalid(_)))
        ));
        recorder.bind_pipeline(&plain).unwrap();
        // SAFETY: refused before recording.
        let refused = unsafe { recorder.execute_generated_commands(&commands, false) };
        assert!(matches!(
            refused,
            Err(VulkanError::Command(CommandError::Invalid(_)))
        ));
    });
    drop((inputs, preprocess, generated, plain, no_transfer, layout));
    test.finish();
}
