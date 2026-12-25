//! Tests of which pipeline stages a list may name.

use alloc::string::{String, ToString};
use alloc::sync::Arc;

use ash::vk;
use ash::vk::PipelineStageFlags2 as Stages;
use ash::vk::QueueFlags as Queues;

use super::stage_rules::{check_ray_queries, check_stages};
use super::{CommandError, CommandPool, CommandRecorder, Event, EventDependency, QueueTransfer};
use crate::barrier::{memory_masks, Access, BarrierMasks, Contents, Shader};
use crate::error::VulkanError;
use crate::memory::MemoryUsage;
use crate::query::{QueryKind, QueryPool};
use crate::test_fixture::Fixture;
use crate::test_support::test_device;

const EVERY_QUEUE: Queues = Queues::from_raw(
    Queues::GRAPHICS.as_raw()
        | Queues::COMPUTE.as_raw()
        | Queues::TRANSFER.as_raw()
        | Queues::VIDEO_DECODE_KHR.as_raw()
        | Queues::VIDEO_ENCODE_KHR.as_raw()
        | Queues::OPTICAL_FLOW_NV.as_raw(),
);

/// The feature a stage is refused for.
fn missing_feature(refused: Result<(), CommandError>) -> Option<&'static str> {
    match refused {
        Ok(()) => None,
        Err(CommandError::FeatureNotEnabled(name)) => Some(name),
        other => panic!("not refused for a feature: {other:?}"),
    }
}

/// The queues a stage is refused for.
fn missing_queue(refused: Result<(), CommandError>) -> Option<Queues> {
    match refused {
        Ok(()) => None,
        Err(CommandError::WrongQueue(needed)) => Some(needed),
        other => panic!("not refused for its queue: {other:?}"),
    }
}

#[test]
fn optional_stages_need_their_features() {
    let cases = [
        (Stages::GEOMETRY_SHADER, "geometryShader"),
        (Stages::TESSELLATION_CONTROL_SHADER, "tessellationShader"),
        (Stages::TESSELLATION_EVALUATION_SHADER, "tessellationShader"),
        (Stages::CONDITIONAL_RENDERING_EXT, "conditionalRendering"),
        (Stages::FRAGMENT_DENSITY_PROCESS_EXT, "fragmentDensityMap"),
        (Stages::TRANSFORM_FEEDBACK_EXT, "transformFeedback"),
        (Stages::TASK_SHADER_EXT, "taskShader"),
        (Stages::MESH_SHADER_EXT, "meshShader"),
        (
            Stages::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
            "attachmentFragmentShadingRate",
        ),
        (Stages::RAY_TRACING_SHADER_KHR, "rayTracingPipeline"),
        (
            Stages::ACCELERATION_STRUCTURE_BUILD_KHR,
            "accelerationStructure",
        ),
        (
            Stages::ACCELERATION_STRUCTURE_COPY_KHR,
            "rayTracingMaintenance1",
        ),
        (Stages::MICROMAP_BUILD_EXT, "micromap"),
        (Stages::SUBPASS_SHADER_HUAWEI, "subpassShading"),
        (Stages::INVOCATION_MASK_HUAWEI, "invocationMask"),
    ];
    for (stage, feature) in cases {
        let with_others = stage | Stages::ALL_COMMANDS | Stages::VERTEX_SHADER;
        let off = check_stages(with_others, EVERY_QUEUE, |_| false);
        assert_eq!(missing_feature(off), Some(feature), "{stage:?}");
        let on = check_stages(with_others, EVERY_QUEUE, |needed| needed.name() == feature);
        assert_eq!(missing_feature(on), None, "{stage:?}");
    }
}

#[test]
fn older_vendor_features_allow_their_stages_too() {
    let cases = [
        (
            Stages::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
            "shadingRateImage",
        ),
        (Stages::RAY_TRACING_SHADER_KHR, "VK_NV_ray_tracing"),
    ];
    for (stage, feature) in cases {
        let on = check_stages(stage, EVERY_QUEUE, |needed| needed.name() == feature);
        assert_eq!(missing_feature(on), None, "{stage:?}");
    }
}

#[test]
fn stages_need_a_queue_that_runs_them() {
    let shaders = Queues::GRAPHICS | Queues::COMPUTE;
    let transfers = shaders | Queues::TRANSFER;
    let cases = [
        (Stages::VERTEX_ATTRIBUTE_INPUT, Queues::GRAPHICS),
        (Stages::ALL_GRAPHICS, Queues::GRAPHICS),
        (Stages::COLOR_ATTACHMENT_OUTPUT, Queues::GRAPHICS),
        (Stages::MESH_SHADER_EXT, Queues::GRAPHICS),
        (Stages::COMPUTE_SHADER, Queues::COMPUTE),
        (Stages::RAY_TRACING_SHADER_KHR, Queues::COMPUTE),
        (Stages::DRAW_INDIRECT, shaders),
        (Stages::COMMAND_PREPROCESS_NV, shaders),
        (Stages::ALL_TRANSFER, transfers),
        (Stages::COPY, transfers),
        (Stages::VIDEO_DECODE_KHR, Queues::VIDEO_DECODE_KHR),
        (Stages::VIDEO_ENCODE_KHR, Queues::VIDEO_ENCODE_KHR),
        (Stages::OPTICAL_FLOW_NV, Queues::OPTICAL_FLOW_NV),
    ];
    for (stage, queues) in cases {
        let refused = check_stages(stage, EVERY_QUEUE & !queues, |_| true);
        assert_eq!(missing_queue(refused), Some(queues), "{stage:?}");
        let allowed = check_stages(stage, queues, |_| true);
        assert_eq!(missing_queue(allowed), None, "{stage:?}");
    }
}

#[test]
fn some_stages_go_on_any_queue() {
    for stage in [
        Stages::NONE,
        Stages::TOP_OF_PIPE,
        Stages::BOTTOM_OF_PIPE,
        Stages::HOST,
        Stages::ALL_COMMANDS,
    ] {
        check_stages(stage, Queues::TRANSFER, |_| false).unwrap();
    }
}

/// The masks of a barrier from `before` to `after`.
fn masks(before: Access, after: Access) -> BarrierMasks {
    memory_masks(&[before], &[after]).unwrap().unwrap()
}

#[test]
fn shaders_trace_rays_only_with_ray_queries_or_ray_tracing() {
    let built = Access::AccelerationStructureWrite;
    for shader in [Shader::Compute, Shader::Fragment, Shader::Mesh] {
        let traced = masks(built, Access::AccelerationStructureTrace(shader));
        let off = check_ray_queries(&traced, false);
        assert_eq!(missing_feature(off), Some("rayQuery"), "{shader:?}");
        check_ray_queries(&traced, true).unwrap();
    }
    for after in [
        Access::AccelerationStructureTrace(Shader::RayTracing),
        Access::AccelerationStructureRead,
        Access::General,
    ] {
        check_ray_queries(&masks(built, after), false).unwrap();
    }
}

/// What a command was refused for.
fn refusal(result: Result<(), VulkanError>) -> String {
    match result {
        Err(VulkanError::Command(CommandError::FeatureNotEnabled(name))) => name.to_string(),
        other => panic!("not refused for a feature: {other:?}"),
    }
}

/// Asserts every barrier and event set that lets a compute shader trace rays
/// is refused for the ray queries that would need.
fn assert_ray_queries_refused(
    fixture: &Fixture,
    recorder: &mut CommandRecorder<'_>,
    event: &Arc<Event>,
) {
    let write = [Access::TransferWrite];
    let trace = [Access::AccelerationStructureTrace(Shader::Compute)];
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
    let buffer = fixture.buffer(&[0; 64], usage, MemoryUsage::Upload);
    let dependency = EventDependency::memory(&write, &trace).unwrap();
    let family = recorder.family();
    let coming = QueueTransfer {
        src_family: family + 1,
        dst_family: family,
        before: &write,
        after: &trace,
        contents: Contents::Keep,
    };
    // SAFETY: refused before they record anything.
    let (set, acquire) = unsafe {
        (
            recorder.set_event(event, &dependency),
            recorder.acquire_buffer(&buffer, &coming),
        )
    };
    for refused in [
        recorder.memory_barrier(&write, &trace),
        recorder.buffer_barrier(&buffer, &write, &trace),
        set,
        acquire,
    ] {
        assert_eq!(refusal(refused), "rayQuery");
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn lists_refuse_stages_of_features_left_off() {
    let Some(test) = test_device("lists_refuse_stages_of_features_left_off") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let mesh = [Access::ShaderStorageWrite(Shader::Mesh)];
    let read = [Access::TransferRead];
    let event = Event::new(&test.device, "mesh", true).unwrap();
    let dependency = EventDependency::memory(&mesh, &read).unwrap();
    let mut pool = CommandPool::new(&fixture.timeline, "stages").unwrap();
    let mut recorder = pool.begin().unwrap();
    assert_eq!(refusal(recorder.memory_barrier(&mesh, &read)), "meshShader");
    assert_eq!(refusal(recorder.memory_barrier(&read, &mesh)), "meshShader");
    // SAFETY: refused before it records anything.
    let set = unsafe { recorder.set_event(&event, &dependency) };
    assert_eq!(refusal(set), "meshShader");
    assert_ray_queries_refused(&fixture, &mut recorder, &event);
    if recorder.pool_timestamps().is_some() {
        let times = QueryPool::new(&test.device, "times", QueryKind::Timestamp, 1).unwrap();
        // SAFETY: as above.
        let write = unsafe { recorder.write_timestamp(&times, 0, Stages::MESH_SHADER_EXT) };
        assert_eq!(refusal(write), "meshShader");
    }
    drop(recorder.finish().unwrap());
    drop((pool, event, fixture));
    test.finish();
}
