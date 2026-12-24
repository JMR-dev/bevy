//! Device tests for generated mesh draws: each mesh token draws with the
//! mesh shaders it is for, and layouts refuse pipelines of the other kind.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::device_tests::{preprocess_buffer, stream};
use super::{
    GeneratedCommands, IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind,
};
use crate::commands::{CommandError, CommandPool, CommandRecorder, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::{pixel, TriangleScene, INSIDE, SIZE};
use crate::pipeline::{Pipeline, ShaderStage};
use crate::queue_selection::QueueRole;
use crate::test_support::{support_for, test_device_with, TestDevice};

const MESH: &[u8] = include_bytes!("../test_shaders/triangle.mesh.spv");
const NV_MESH: &[u8] = include_bytes!("../test_shaders/triangle_nv.mesh.spv");

/// A device with generated commands and mesh shaders, NVIDIA's own too
/// when `nv` is set, or `None` when the GPU lacks one.
fn mesh_device(test_name: &'static str, nv: bool) -> Option<TestDevice> {
    let mut extensions = vec![
        ash::nv::device_generated_commands::NAME,
        ash::ext::mesh_shader::NAME,
    ];
    if nv {
        extensions.push(ash::nv::mesh_shader::NAME);
    }
    let features = ["deviceGeneratedCommands", "meshShader", "maintenance4"];
    support_for(test_name, &extensions, &features)?;
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceDeviceGeneratedCommandsFeaturesNV| {
        f.device_generated_commands(true)
    });
    features.enable(|f: vk::PhysicalDeviceMeshShaderFeaturesEXT| f.mesh_shader(true));
    if nv {
        features.enable(|f: vk::PhysicalDeviceMeshShaderFeaturesNV| f.mesh_shader(true));
    }
    // glslang sizes mesh workgroups with LocalSizeId, which needs it.
    features.enable(|f: vk::PhysicalDeviceVulkan13Features| f.maintenance4(true));
    test_device_with(test_name, &request)
}

fn mesh_pipeline(test: &TestDevice, scene: &TriangleScene, spirv: &[u8]) -> Arc<Pipeline> {
    let mesh = test_module(&test.device, "mesh", spirv);
    let front = [ShaderStage::new(vk::ShaderStageFlags::MESH_EXT, &mesh)];
    scene
        .with_front_desc(test, &front, |_| {}, test_pipelines::graphics)
        .unwrap()
}

fn action_layout(
    test: &TestDevice,
    kind: TokenKind<'_>,
    usage: Usage,
) -> Arc<IndirectCommandsLayout> {
    let tokens = [Token {
        kind,
        stream: 0,
        offset: 0,
    }];
    let desc = IndirectCommandsLayoutDesc {
        name: "generated mesh draw",
        bind_point: vk::PipelineBindPoint::GRAPHICS,
        usage,
        tokens: &tokens,
        strides: &[16],
    };
    IndirectCommandsLayout::new(&test.device, &desc).unwrap()
}

/// Draws the scene with one sequence of `kind`, its input `words`, and
/// the mesh shader `spirv`.
fn assert_draws(test: &TestDevice, kind: TokenKind<'_>, words: &[u32; 4], spirv: &[u8]) {
    let scene = TriangleScene::new(test);
    let pipeline = mesh_pipeline(test, &scene, spirv);
    let layout = action_layout(test, kind, Usage::empty());
    let inputs = stream(test, words);
    let preprocess = preprocess_buffer(test, &layout, Some(&pipeline), 1);
    let streams = [(&inputs, 0)];
    let commands = GeneratedCommands::new(&layout, Some(&pipeline), &streams, 1, &preprocess);
    scene.record_with(test, &pipeline, |recorder| {
        // SAFETY: the stream holds one draw of the bound mesh shader, and
        // the scene set the state it reads.
        unsafe { recorder.execute_generated_commands(&commands, false) }.unwrap();
    });
    let pixels = scene.pixels();
    assert_eq!(pixel(&pixels, SIZE / 2, SIZE / 2), INSIDE);
    assert_eq!(pixel(&pixels, 0, 0), [0; 4]);
}

#[test]
#[ignore = "needs a Vulkan device"]
fn executes_a_mesh_draw_the_gpu_reads() {
    let Some(test) = mesh_device("executes_a_mesh_draw_the_gpu_reads", false) else {
        return;
    };
    assert_draws(&test, TokenKind::DrawMeshTasks, &[1, 1, 1, 0], MESH);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn executes_an_nv_mesh_draw_the_gpu_reads() {
    let Some(test) = mesh_device("executes_an_nv_mesh_draw_the_gpu_reads", true) else {
        return;
    };
    // One task from the first.
    assert_draws(&test, TokenKind::DrawTasks, &[1, 0, 0, 0], NV_MESH);
    test.finish();
}

fn assert_refused(result: Result<(), VulkanError>, reason: &str) {
    assert!(
        matches!(
            result,
            Err(VulkanError::Command(CommandError::Invalid(found))) if found == reason
        ),
        "{result:?}"
    );
}

/// Preprocesses in one recording, then executes in the scene, a layout of
/// `kind` with `pipeline`; both are refused for `reason`.
fn assert_refuses_pipeline(
    test: &TestDevice,
    kind: TokenKind<'_>,
    pipeline: &Arc<Pipeline>,
    reason: &str,
) {
    let scene = TriangleScene::new(test);
    let layout = action_layout(test, kind, Usage::EXPLICIT_PREPROCESS);
    let inputs = stream(test, &[1, 1, 1, 0]);
    let streams = [(&inputs, 0)];
    // Refused before the preprocess memory is looked at.
    let commands = GeneratedCommands::new(&layout, Some(pipeline), &streams, 1, &inputs);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "refused preprocess").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: refused before recording.
    let refused = unsafe { recorder.preprocess_generated_commands(&commands) };
    assert_refused(refused, reason);
    // The scene records on the same queue's timeline.
    drop(recorder);
    drop((pool, timeline));
    scene.record_with(test, pipeline, |recorder: &mut CommandRecorder<'_>| {
        // SAFETY: refused before recording.
        let refused = unsafe { recorder.execute_generated_commands(&commands, false) };
        assert_refused(refused, reason);
    });
}

#[test]
#[ignore = "needs a Vulkan device"]
fn action_tokens_refuse_the_other_kind_of_pipeline() {
    let Some(test) = mesh_device("action_tokens_refuse_the_other_kind_of_pipeline", false) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let vertex = scene.pipeline(&test, |_| {}).unwrap();
    let mesh = mesh_pipeline(&test, &scene, MESH);
    for kind in [TokenKind::DrawMeshTasks, TokenKind::DrawTasks] {
        assert_refuses_pipeline(
            &test,
            kind,
            &vertex,
            "mesh draws need a mesh shader and no vertex shader",
        );
    }
    assert_refuses_pipeline(
        &test,
        TokenKind::Draw,
        &mesh,
        "vertex draws need a pipeline without mesh shaders",
    );
    drop((vertex, mesh, scene));
    test.finish();
}
