//! Device tests for mesh shading: task and mesh shaders draw the triangle
//! scene's triangle from host counts and from buffers, queries count what
//! they did, and draws refuse the wrong kind of pipeline.

use alloc::sync::Arc;

use ash::vk;

use super::triangle_scene::{
    area, pixel, submit_and_wait, viewport, TriangleScene, BINDINGS, INSIDE, SIZE,
};
use super::{Pipeline, PipelineError, ShaderStage};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandError, CommandPool, IndirectDraws, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::test_modules::{empty_stage, test_module};
use crate::pipeline::test_pipelines;
use crate::query::{QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

const MESH: &[u8] = include_bytes!("../test_shaders/triangle.mesh.spv");
const TASK: &[u8] = include_bytes!("../test_shaders/triangle.task.spv");
const ONE_GROUP: [u32; 3] = [1, 1, 1];

/// A device with task and mesh shaders, their queries, and the indirect
/// draw features, or `None` when the GPU lacks one.
fn mesh_device(test_name: &'static str) -> Option<TestDevice> {
    let features = [
        "meshShader",
        "taskShader",
        "meshShaderQueries",
        "pipelineStatisticsQuery",
        "drawIndirectCount",
        "maintenance4",
    ];
    support_for(test_name, &[ash::ext::mesh_shader::NAME], &features)?;
    let mut request = DeviceRequest::default();
    request.extensions.push(ash::ext::mesh_shader::NAME);
    request
        .features
        .enable(|f: vk::PhysicalDeviceMeshShaderFeaturesEXT| {
            f.mesh_shader(true)
                .task_shader(true)
                .mesh_shader_queries(true)
        });
    request
        .features
        .enable_core(|f| f.pipeline_statistics_query(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.draw_indirect_count(true));
    // glslang sizes task and mesh workgroups with LocalSizeId, which
    // needs maintenance4.
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan13Features| f.maintenance4(true));
    test_device_with(test_name, &request)
}

/// The triangle scene's pipeline with the mesh shader, after the task
/// shader when `task` is set.
fn mesh_pipeline(
    test: &TestDevice,
    scene: &TriangleScene,
    task: bool,
) -> Result<Arc<Pipeline>, VulkanError> {
    let module = |name, bytes| test_module(&test.device, name, bytes);
    let mesh = module("triangle.mesh", MESH);
    let task_module = module("triangle.task", TASK);
    let mut front = Vec::new();
    if task {
        front.push(ShaderStage::new(
            vk::ShaderStageFlags::TASK_EXT,
            &task_module,
        ));
    }
    front.push(ShaderStage::new(vk::ShaderStageFlags::MESH_EXT, &mesh));
    scene.with_front_desc(test, &front, |_| {}, test_pipelines::graphics)
}

/// A mesh stage with no code, for pipelines refused before any is read.
fn inline_mesh() -> ShaderStage<'static> {
    empty_stage(vk::ShaderStageFlags::MESH_EXT)
}

fn assert_drew_the_triangle(scene: &TriangleScene) {
    let pixels = scene.pixels();
    assert_eq!(pixel(&pixels, SIZE / 2, SIZE / 2), INSIDE);
    assert_eq!(pixel(&pixels, 0, 0), [0; 4]);
}

#[test]
#[ignore = "needs a Vulkan device"]
fn mesh_and_task_shaders_draw_the_triangle() {
    let Some(test) = mesh_device("mesh_and_task_shaders_draw_the_triangle") else {
        return;
    };
    for task in [false, true] {
        let scene = TriangleScene::new(&test);
        let pipeline = mesh_pipeline(&test, &scene, task).unwrap();
        scene.record_with(&test, &pipeline, |recorder| {
            // SAFETY: the scene set the viewport and scissor it reads.
            unsafe { recorder.draw_mesh_tasks(ONE_GROUP) }.unwrap();
        });
        assert_drew_the_triangle(&scene);
    }
    test.finish();
}

/// A host-written buffer of one mesh draw command, then a draw count of 1
/// at byte 16.
fn indirect_commands(test: &TestDevice) -> Arc<Buffer> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = BufferDesc {
        name: "mesh draws",
        size: 20,
        usage: vk::BufferUsageFlags::INDIRECT_BUFFER,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&allocator, &desc).unwrap();
    let words: [u32; 5] = [1, 1, 1, 0, 1];
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    buffer.map().unwrap().write(0, &bytes).unwrap();
    buffer
}

#[test]
#[ignore = "needs a Vulkan device"]
fn mesh_draws_read_their_groups_from_buffers() {
    let Some(test) = mesh_device("mesh_draws_read_their_groups_from_buffers") else {
        return;
    };
    let commands = indirect_commands(&test);
    for counted in [false, true] {
        let scene = TriangleScene::new(&test);
        let pipeline = mesh_pipeline(&test, &scene, true).unwrap();
        scene.record_with(&test, &pipeline, |recorder| {
            let draws = IndirectDraws {
                stride: 12,
                ..IndirectDraws::one(0)
            };
            // SAFETY: the host wrote the commands before the submission,
            // and the scene set the state the pipeline reads.
            let drawn = unsafe {
                if counted {
                    recorder.draw_mesh_tasks_indirect_count(&commands, draws, (&commands, 16))
                } else {
                    recorder.draw_mesh_tasks_indirect(&commands, draws)
                }
            };
            drawn.unwrap();
        });
        assert_drew_the_triangle(&scene);
    }
    drop(commands);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn mesh_queries_count_primitives_and_invocations() {
    let Some(test) = mesh_device("mesh_queries_count_primitives_and_invocations") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = mesh_pipeline(&test, &scene, true).unwrap();
    let counters = vk::QueryPipelineStatisticFlags::TASK_SHADER_INVOCATIONS_EXT
        | vk::QueryPipelineStatisticFlags::MESH_SHADER_INVOCATIONS_EXT;
    let pool = |name, kind| QueryPool::new(&test.device, name, kind, 1).unwrap();
    let generated = pool("generated", QueryKind::MeshPrimitivesGenerated);
    let statistics = pool("statistics", QueryKind::PipelineStatistics(counters));
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut commands = CommandPool::new(&timeline, "mesh queries").unwrap();
    let mut recorder = commands.begin().unwrap();
    let for_secondary_lists = vk::RenderingInfo::default()
        .flags(vk::RenderingFlags::CONTENTS_SECONDARY_COMMAND_BUFFERS)
        .render_area(area())
        .layer_count(1);
    // SAFETY: only this list uses the queries and the fresh target; the
    // draws refused outside rendering and in rendering for secondary lists
    // record nothing.
    unsafe {
        recorder.bind_pipeline(&pipeline).unwrap();
        assert!(matches!(
            recorder.draw_mesh_tasks(ONE_GROUP),
            Err(VulkanError::Command(CommandError::OutsideRendering(_)))
        ));
        recorder.begin_rendering(&for_secondary_lists).unwrap();
        assert!(matches!(
            recorder.draw_mesh_tasks(ONE_GROUP),
            Err(VulkanError::Command(CommandError::SecondaryContext(_)))
        ));
        recorder.end_rendering();
        recorder.reset_queries(&generated, 0, 1).unwrap();
        recorder.reset_queries(&statistics, 0, 1).unwrap();
        scene.begin(&mut recorder);
        recorder.bind_pipeline(&pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder.begin_query(&generated, 0, false).unwrap();
        recorder.begin_query(&statistics, 0, false).unwrap();
        recorder.draw_mesh_tasks([2, 1, 1]).unwrap();
        recorder.end_query(&statistics, 0).unwrap();
        recorder.end_query(&generated, 0).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    // SAFETY: the finished submission reset both pools' queries first.
    let [primitives, invocations] =
        [&generated, &statistics].map(|pool| unsafe { pool.results(0, 1) }.unwrap());
    assert_eq!(primitives, vec![Some(vec![2])]);
    assert_eq!(invocations, vec![Some(vec![2, 2])]);
    assert_drew_the_triangle(&scene);
    drop((generated, statistics, pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn mesh_draws_refuse_the_wrong_pipelines_and_counts() {
    let Some(test) = mesh_device("mesh_draws_refuse_the_wrong_pipelines_and_counts") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let mesh = mesh_pipeline(&test, &scene, false).unwrap();
    let vertices = scene.pipeline(&test, |_| {}).unwrap();
    let with_vertex_input = scene.with_front_desc(
        &test,
        &[inline_mesh()],
        |state| state.vertex_input.bindings = &BINDINGS,
        test_pipelines::graphics,
    );
    assert!(matches!(
        with_vertex_input,
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    scene.record_with(&test, &mesh, |recorder| {
        let refused = |result| {
            matches!(
                result,
                Err(VulkanError::Command(
                    CommandError::Invalid(_) | CommandError::OverLimit { .. }
                ))
            )
        };
        // SAFETY: every call here is refused before recording, except the
        // binds and the last draw, whose state the scene set.
        unsafe {
            assert!(refused(recorder.draw(3, 1, 0, 0)));
            assert!(refused(recorder.draw_mesh_tasks([u32::MAX, 1, 1])));
            recorder.bind_pipeline(&vertices).unwrap();
            assert!(refused(recorder.draw_mesh_tasks(ONE_GROUP)));
            recorder.bind_pipeline(&mesh).unwrap();
            recorder.draw_mesh_tasks(ONE_GROUP).unwrap();
        }
    });
    assert_drew_the_triangle(&scene);
    drop((mesh, vertices, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn mesh_shading_needs_the_extension() {
    let Some(test) = test_device("mesh_shading_needs_the_extension") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let mesh = scene.with_front_desc(&test, &[inline_mesh()], |_| {}, test_pipelines::graphics);
    assert!(matches!(
        mesh,
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
            "meshShader"
        )))
    ));
    let vertices = scene.pipeline(&test, |_| {}).unwrap();
    scene.draw_with(&test, &vertices, |recorder| {
        // SAFETY: refused before recording.
        let refused = unsafe { recorder.draw_mesh_tasks(ONE_GROUP) };
        assert!(matches!(
            refused,
            Err(VulkanError::Command(CommandError::NeedsExtension(_)))
        ));
    });
    assert_drew_the_triangle(&scene);
    drop((vertices, scene));
    test.finish();
}
