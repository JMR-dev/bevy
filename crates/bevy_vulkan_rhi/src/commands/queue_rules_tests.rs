//! Tests of which queue families record which commands. Drivers whose one
//! family does everything have nothing to refuse.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::QueryPipelineStatisticFlags as Statistics;
use ash::vk::ShaderStageFlags as Stages;

use super::queue_rules::{
    bind_point_queue, query_queues, stage_queues, COMPUTE, GRAPHICS, QUERIES, SHADERS,
};
use super::{CommandError, CommandPool, CommandRecorder, IndexType, QueueTimeline, SecondaryUsage};
use crate::barrier::{Access, Shader};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::triangle_scene::{viewport, TriangleScene};
use crate::pipeline::Pipeline;
use crate::query::{QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::test_support::{skip, test_device_with, TestDevice};

#[test]
fn stages_need_the_queues_that_run_them() {
    let cases = [
        (Stages::VERTEX, [Some(GRAPHICS), None]),
        (Stages::MESH_EXT, [Some(GRAPHICS), None]),
        (Stages::COMPUTE, [None, Some(COMPUTE)]),
        (Stages::RAYGEN_KHR, [None, Some(COMPUTE)]),
        (
            Stages::FRAGMENT | Stages::COMPUTE,
            [Some(GRAPHICS), Some(COMPUTE)],
        ),
        (Stages::ALL, [Some(GRAPHICS), Some(COMPUTE)]),
        (Stages::empty(), [None, None]),
    ];
    for (stages, queues) in cases {
        assert_eq!(stage_queues(stages), queues, "{stages:?}");
    }
}

#[test]
fn only_graphics_pipelines_need_a_graphics_queue() {
    use vk::PipelineBindPoint as BindPoint;
    assert_eq!(bind_point_queue(BindPoint::GRAPHICS), GRAPHICS);
    assert_eq!(bind_point_queue(BindPoint::COMPUTE), COMPUTE);
    assert_eq!(bind_point_queue(BindPoint::RAY_TRACING_KHR), COMPUTE);
}

#[test]
fn statistics_queries_need_the_queues_they_count() {
    let (vertices, dispatches) = (
        Statistics::INPUT_ASSEMBLY_VERTICES,
        Statistics::COMPUTE_SHADER_INVOCATIONS,
    );
    let cases = [
        (QueryKind::Occlusion, [Some(GRAPHICS), None]),
        (
            QueryKind::PipelineStatistics(vertices),
            [Some(GRAPHICS), None],
        ),
        (
            QueryKind::PipelineStatistics(dispatches),
            [None, Some(COMPUTE)],
        ),
        (
            QueryKind::PipelineStatistics(vertices | dispatches),
            [Some(GRAPHICS), Some(COMPUTE)],
        ),
        (QueryKind::Timestamp, [Some(QUERIES), None]),
    ];
    for (kind, queues) in cases {
        assert_eq!(query_queues(kind), queues, "{kind:?}");
    }
}

/// A device with a queue for `role`, and that queue's timeline, when its
/// family has none of `missing`.
pub(super) fn separate_queue(
    test_name: &'static str,
    role: QueueRole,
    missing: vk::QueueFlags,
) -> Option<(TestDevice, Arc<QueueTimeline>)> {
    let request = DeviceRequest {
        queue_roles: vec![role],
        ..DeviceRequest::default()
    };
    let test = test_device_with(test_name, &request)?;
    let timeline = QueueTimeline::new(&test.device, role).unwrap();
    let family = timeline.queue().slot().family;
    if test.device.queue_family_flags(family).intersects(missing) {
        skip(test_name, &"the role has no family of its own");
        drop(timeline);
        test.finish();
        return None;
    }
    Some((test, timeline))
}

/// The queues a refused command says it needs.
pub(super) fn needed(refused: Result<(), VulkanError>) -> vk::QueueFlags {
    match refused {
        Err(VulkanError::Command(CommandError::WrongQueue(needed))) => needed,
        other => panic!("not refused for its queue: {other:?}"),
    }
}

/// Checks graphics state, binds and queries are refused in `recorder`.
fn refuses_graphics(
    recorder: &mut CommandRecorder<'_>,
    scene: &TriangleScene,
    pipeline: &Arc<Pipeline>,
    queries: &Arc<QueryPool>,
) {
    assert_eq!(needed(recorder.set_viewports(0, &[viewport()])), GRAPHICS);
    assert_eq!(
        needed(recorder.set_cull_mode(vk::CullModeFlags::NONE)),
        GRAPHICS
    );
    assert_eq!(needed(recorder.set_blend_constants([0.0; 4])), GRAPHICS);
    assert_eq!(needed(recorder.bind_pipeline(pipeline)), GRAPHICS);
    assert_eq!(
        needed(recorder.bind_vertex_buffers(0, &[(&scene.vertices, 0)])),
        GRAPHICS
    );
    assert_eq!(
        needed(recorder.bind_index_buffer(&scene.indices, 0, None, IndexType::U16)),
        GRAPHICS
    );
    // SAFETY: the query is refused before it begins.
    let query = unsafe { recorder.begin_query(queries, 0, false) };
    assert_eq!(needed(query), GRAPHICS);
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_transfer_queue_refuses_graphics_and_compute_commands() {
    const TEST: &str = "a_transfer_queue_refuses_graphics_and_compute_commands";
    let Some((test, timeline)) = separate_queue(TEST, QueueRole::Transfer, SHADERS) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let queries = QueryPool::new(&test.device, "occlusion", QueryKind::Occlusion, 1).unwrap();
    let mut pool = CommandPool::new(&timeline, "transfer").unwrap();
    let mut recorder = pool.begin().unwrap();
    refuses_graphics(&mut recorder, &scene, &pipeline, &queries);
    let stages = Stages::VERTEX;
    assert_eq!(
        needed(recorder.push_constants(&scene.layout, stages, 0, &[0; 4])),
        SHADERS
    );
    // SAFETY: the dispatch is refused before it records.
    assert_eq!(needed(unsafe { recorder.dispatch(1, 1, 1) }), COMPUTE);
    // SAFETY: both are refused for the queue before anything else is
    // looked at, as every acceleration structure and micromap command is.
    let sized = unsafe {
        [
            recorder.write_acceleration_structure_properties(&[], &queries, 0),
            recorder.write_micromap_properties(&[], &queries, 0),
        ]
    };
    assert_eq!(sized.map(needed), [COMPUTE; 2]);

    recorder
        .memory_barrier(&[Access::HostWrite], &[Access::TransferRead])
        .unwrap();
    let write = [Access::TransferWrite];
    for (after, queue) in [
        (Access::VertexBuffer, GRAPHICS),
        (Access::ShaderSampledRead(Shader::Compute), COMPUTE),
    ] {
        assert_eq!(needed(recorder.memory_barrier(&write, &[after])), queue);
    }
    recorder.begin_label("copies", [0.0; 4]);
    recorder.end_label().unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, queries, pipeline, scene, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_compute_queue_records_no_lists_for_rendering() {
    const TEST: &str = "a_compute_queue_records_no_lists_for_rendering";
    let Some((test, timeline)) = separate_queue(TEST, QueueRole::AsyncCompute, GRAPHICS) else {
        return;
    };
    let mut pool = CommandPool::new(&timeline, "compute").unwrap();
    let usage = SecondaryUsage::InsideRendering {
        color_formats: &[vk::Format::R8G8B8A8_UNORM],
        depth_format: vk::Format::UNDEFINED,
        stencil_format: vk::Format::UNDEFINED,
        samples: vk::SampleCountFlags::TYPE_1,
    };
    assert_eq!(needed(pool.begin_secondary(&usage).map(drop)), GRAPHICS);
    let standalone = pool.begin_secondary(&SecondaryUsage::Standalone).unwrap();
    drop(standalone.finish().unwrap());
    drop((pool, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_compute_queue_refuses_only_graphics_commands() {
    const TEST: &str = "a_compute_queue_refuses_only_graphics_commands";
    let Some((test, timeline)) = separate_queue(TEST, QueueRole::AsyncCompute, GRAPHICS) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let queries = QueryPool::new(&test.device, "occlusion", QueryKind::Occlusion, 1).unwrap();
    let mut pool = CommandPool::new(&timeline, "compute").unwrap();
    let mut recorder = pool.begin().unwrap();
    refuses_graphics(&mut recorder, &scene, &pipeline, &queries);
    // SAFETY: no list uses the queries.
    unsafe { recorder.reset_queries(&queries, 0, 1) }.unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, queries, pipeline, scene, timeline));
    test.finish();
}
