//! Device tests for graphics pipelines with NVIDIA shader groups: generated
//! commands and the recorder pick which group draws.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::device_tests::{buffer, generated_device, preprocess_buffer, stream};
use super::{
    GeneratedCommands, IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind,
};
use crate::commands::CommandError;
use crate::error::VulkanError;
use crate::memory::MemoryUsage;
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::{pixel, TriangleScene, SIZE, VERTEX};
use crate::pipeline::{Pipeline, ShaderStage};
use crate::test_support::TestDevice;

const SOLID_BLUE: &[u8] = include_bytes!("../test_shaders/solid_blue.frag.spv");
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// The triangle pipeline with a second shader group drawing solid blue.
///
/// Validation layer 1.4.363 reports VUID 02877 (indirectly bindable
/// pipelines need `deviceGeneratedCommands`) even with the NV feature on:
/// it reads the EXT extension's feature of the same name. The error is
/// expected here; the NV execution checks of that feature stay quiet.
fn grouped_pipeline(
    test: &mut TestDevice,
    scene: &TriangleScene,
) -> Result<Arc<Pipeline>, VulkanError> {
    let pipeline = grouped_pipeline_with_layer_bug(test, scene)?;
    if test.validation_enabled() {
        test.expect_validation_error("VUID-VkGraphicsPipelineCreateInfo-flags-02877");
    }
    Ok(pipeline)
}

fn grouped_pipeline_with_layer_bug(
    test: &TestDevice,
    scene: &TriangleScene,
) -> Result<Arc<Pipeline>, VulkanError> {
    let vertex = test_module(&test.device, "vertex", VERTEX);
    let blue = test_module(&test.device, "blue", SOLID_BLUE);
    let stages = [
        ShaderStage::new(vk::ShaderStageFlags::VERTEX, &vertex),
        ShaderStage::new(vk::ShaderStageFlags::FRAGMENT, &blue),
    ];
    let groups = [&stages[..]];
    scene.with_desc(
        test,
        |_| {},
        |desc| {
            let mut grouped = *desc;
            grouped.state.shader_groups = &groups;
            test_pipelines::graphics(&grouped)
        },
    )
}

fn group_layout(test: &TestDevice) -> Arc<IndirectCommandsLayout> {
    let tokens = [
        Token {
            kind: TokenKind::ShaderGroup,
            stream: 0,
            offset: 0,
        },
        Token {
            kind: TokenKind::Draw,
            stream: 0,
            offset: 4,
        },
    ];
    let desc = IndirectCommandsLayoutDesc {
        name: "grouped draw",
        bind_point: vk::PipelineBindPoint::GRAPHICS,
        usage: Usage::empty(),
        tokens: &tokens,
        strides: &[20],
    };
    IndirectCommandsLayout::new(&test.device, &desc).unwrap()
}

fn center(scene: &TriangleScene) -> [u8; 4] {
    pixel(&scene.pixels(), SIZE / 2, SIZE / 2)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn draws_with_the_shader_group_the_gpu_picks() {
    let Some(mut test) = generated_device("draws_with_the_shader_group_the_gpu_picks") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = grouped_pipeline(&mut test, &scene).unwrap();
    assert_eq!(pipeline.group_count(), 2);
    let layout = group_layout(&test);
    let inputs = stream(&test, &[1, 3, 1, 0, 0]);
    let preprocess = preprocess_buffer(&test, &layout, Some(&pipeline), 1);
    let streams = [(&inputs, 0)];
    let commands = GeneratedCommands::new(&layout, Some(&pipeline), &streams, 1, &preprocess);
    scene.record_with(&test, &pipeline, |recorder| {
        // SAFETY: the stream picks group 1 and draws the bound triangle.
        unsafe { recorder.execute_generated_commands(&commands, false) }.unwrap();
    });
    assert_eq!(center(&scene), BLUE);
    drop((inputs, preprocess, layout, pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn binds_a_shader_group_while_recording() {
    let Some(mut test) = generated_device("binds_a_shader_group_while_recording") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = grouped_pipeline(&mut test, &scene).unwrap();
    scene.draw_with(&test, &pipeline, |recorder| {
        let refused = recorder.bind_pipeline_shader_group(&pipeline, 2);
        assert!(matches!(
            refused,
            Err(VulkanError::Command(CommandError::Invalid(_)))
        ));
        recorder.bind_pipeline_shader_group(&pipeline, 1).unwrap();
    });
    assert_eq!(center(&scene), BLUE);
    drop((pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_group_tokens_for_pipelines_without_groups() {
    let Some(test) = generated_device("refuses_group_tokens_for_pipelines_without_groups") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let plain = scene.pipeline(&test, |_| {}).unwrap();
    let layout = group_layout(&test);
    let inputs = stream(&test, &[0, 3, 1, 0, 0]);
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let preprocess = buffer(&test, 1 << 20, usage, MemoryUsage::DeviceLocal);
    let streams = [(&inputs, 0)];
    let commands = GeneratedCommands::new(&layout, Some(&plain), &streams, 1, &preprocess);
    scene.record_with(&test, &plain, |recorder| {
        // SAFETY: refused before recording.
        let refused = unsafe { recorder.execute_generated_commands(&commands, false) };
        assert!(matches!(
            refused,
            Err(VulkanError::Command(CommandError::Invalid(_)))
        ));
    });
    drop((inputs, preprocess, layout, plain, scene));
    test.finish();
}
