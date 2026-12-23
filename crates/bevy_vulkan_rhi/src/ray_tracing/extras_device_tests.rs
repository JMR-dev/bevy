//! Device tests for the ray tracing extras: a pipeline compiled on
//! deferred threads, traces whose arguments the GPU reads from memory, and
//! the indirect traces the checks refuse.

use alloc::sync::Arc;

use ash::vk;

use super::test_pipeline::{
    bindings, desc, modules, ray_tracing_request, record_trace, stages, table, trace_scene,
    EXPECTED, RECORD_VALUE,
};
use super::{indirect2_arguments, SbtRegionKind, ShaderBindingTable};
use crate::accel::test_scene::{ray_request, Scene};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::gate::while_pending;
use crate::commands::{CommandError, CommandPool, CommandRecorder};
use crate::deferred::DeferredOperation;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{Lifetime, MemoryError, MemoryUsage};
use crate::pipeline::test_pipelines;
use crate::pipeline::{Deferral, PipelineError, RayTracingPipelineDesc};
use crate::test_fixture::assert_refused;
use crate::test_support::test_device_with;

/// Where the second trace's arguments start in the argument buffer.
const INDIRECT2_OFFSET: u64 = 16;

/// Ray tracing plus deferred operations and the indirect trace with its
/// regions in memory.
fn extras_request() -> DeviceRequest {
    let mut request = ray_tracing_request();
    request.extensions.extend([
        ash::khr::deferred_host_operations::NAME,
        ash::khr::ray_tracing_maintenance1::NAME,
    ]);
    request
        .features
        .enable::<vk::PhysicalDeviceRayTracingMaintenance1FeaturesKHR>(|f| {
            f.ray_tracing_maintenance1(true)
                .ray_tracing_pipeline_trace_rays_indirect2(true)
        });
    request
}

/// A host-written buffer of trace arguments.
fn arguments(scene: &Scene, usage: vk::BufferUsageFlags, bytes: &[u8]) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "arguments",
        size: bytes.len() as u64,
        usage: usage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&scene.allocator, &desc).unwrap();
    buffer.map().unwrap().write(0, bytes).unwrap();
    buffer
}

/// Arguments launching four rays through `table`: an indirect trace's,
/// then an indirect trace 2's at [`INDIRECT2_OFFSET`].
fn four_ray_arguments(scene: &Scene, table: &ShaderBindingTable) -> Arc<Buffer> {
    let mut bytes = [4_u32, 1, 1, 0].map(u32::to_le_bytes).concat();
    bytes.extend(indirect2_arguments(&table.regions().unwrap(), [4, 1, 1]));
    arguments(scene, vk::BufferUsageFlags::INDIRECT_BUFFER, &bytes)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn compiles_a_pipeline_on_deferred_threads() {
    let name = "compiles_a_pipeline_on_deferred_threads";
    let Some(test) = test_device_with(name, &extras_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let operation = DeferredOperation::new(&test.device).unwrap();
    let deferring = RayTracingPipelineDesc {
        deferred: Some(Deferral {
            operation: &operation,
            threads: 4,
        }),
        ..desc(&bindings.layout, &stages)
    };
    let claim = operation.claim().unwrap();
    assert!(operation.claim().is_none());
    let refused = test_pipelines::ray_tracing(&deferring);
    assert!(
        matches!(
            refused,
            Err(VulkanError::Pipeline(PipelineError::Invalid(
                "the deferred operation is in use"
            )))
        ),
        "{refused:?}"
    );
    drop(claim);
    let pipeline = test_pipelines::ray_tracing(&deferring).unwrap();
    // A driver may compile before returning, leaving the operation unused,
    // so its concurrency is only defined to be readable.
    operation.max_concurrency().unwrap();
    let table = table(&scene, &pipeline);
    let hits = trace_scene(&scene, &bindings, &pipeline, |recorder| {
        // SAFETY: the structures are built, and `trace_scene` binds and
        // orders what the trace needs.
        unsafe { recorder.trace_rays(&table, [4, 1, 1]) }.unwrap();
    });
    assert_eq!(hits, EXPECTED);
    drop((table, pipeline, operation, bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn traces_rays_with_arguments_in_memory() {
    let name = "traces_rays_with_arguments_in_memory";
    let Some(test) = test_device_with(name, &extras_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let pipeline = test_pipelines::ray_tracing(&desc(&bindings.layout, &stages)).unwrap();
    let table = table(&scene, &pipeline);
    let args = four_ray_arguments(&scene, &table);
    let traces: [&dyn Fn(&mut CommandRecorder<'_>); 2] = [
        &|recorder| {
            // SAFETY: the structures are built, `trace_scene` binds and
            // orders what the trace needs, and the host wrote the
            // arguments before submission.
            unsafe { recorder.trace_rays_indirect(&table, (&args, 0)) }.unwrap();
        },
        &|recorder| {
            // SAFETY: as above, with the regions the table reports.
            unsafe { recorder.trace_rays_indirect2(&table, (&args, INDIRECT2_OFFSET)) }.unwrap();
        },
    ];
    for trace in traces {
        scene.hits.map().unwrap().write(0, &[0xff; 16]).unwrap();
        let hits = trace_scene(&scene, &bindings, &pipeline, trace);
        assert_eq!(hits, EXPECTED);
    }
    drop((args, table, pipeline, bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_table_refuses_writes_while_a_trace_reads_it() {
    let name = "a_table_refuses_writes_while_a_trace_reads_it";
    let Some(test) = test_device_with(name, &extras_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let pipeline = test_pipelines::ray_tracing(&desc(&bindings.layout, &stages)).unwrap();
    let table = table(&scene, &pipeline);
    let args = four_ray_arguments(&scene, &table);
    let traces: [(&str, &dyn Fn(&mut CommandRecorder<'_>)); 3] = [
        ("trace_rays", &|recorder| {
            // SAFETY: the structures are built, and `record_trace` binds
            // and orders what the trace needs.
            unsafe { recorder.trace_rays(&table, [4, 1, 1]) }.unwrap();
        }),
        ("trace_rays_indirect", &|recorder| {
            // SAFETY: as above, and the host wrote the arguments before
            // submission.
            unsafe { recorder.trace_rays_indirect(&table, (&args, 0)) }.unwrap();
        }),
        ("trace_rays_indirect2", &|recorder| {
            // SAFETY: as above, with the regions the table reports.
            unsafe { recorder.trace_rays_indirect2(&table, (&args, INDIRECT2_OFFSET)) }.unwrap();
        }),
    ];
    let write = || table.write_data(SbtRegionKind::Hit, 0, &RECORD_VALUE.to_le_bytes());
    for (command, trace) in traces {
        let mut pool = CommandPool::new(&scene.timeline, "trace").unwrap();
        let mut recorder = pool.begin().unwrap();
        record_trace(&mut recorder, (&scene, &bindings, &pipeline), trace);
        let list = recorder.finish().unwrap();
        let written = while_pending(&test, &scene.timeline, list, write);
        assert!(
            matches!(written, Err(VulkanError::Memory(MemoryError::InUseByGpu))),
            "{command}: {written:?}"
        );
        assert_eq!(scene.hits(), EXPECTED, "{command}");
        write().unwrap();
    }
    drop((args, table, pipeline, bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_indirect_traces_that_break_the_rules() {
    let name = "refuses_indirect_traces_that_break_the_rules";
    let Some(test) = test_device_with(name, &extras_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let pipeline = test_pipelines::ray_tracing(&desc(&bindings.layout, &stages)).unwrap();
    let table = table(&scene, &pipeline);
    let args = arguments(&scene, vk::BufferUsageFlags::INDIRECT_BUFFER, &[0; 128]);
    let storage = arguments(&scene, vk::BufferUsageFlags::STORAGE_BUFFER, &[0; 128]);
    let past = |offset, size| CommandError::OutOfRange {
        offset,
        size,
        buffer_size: 128,
    };
    scene.run(|recorder| {
        // SAFETY: every trace here is refused, so nothing is recorded.
        unsafe {
            assert_refused(
                recorder.trace_rays_indirect(&table, (&args, 2)),
                CommandError::Misaligned("indirect arguments start on a multiple of 4 bytes"),
            );
            assert_refused(
                recorder.trace_rays_indirect(&table, (&args, 120)),
                past(120, 12),
            );
            assert_refused(
                recorder.trace_rays_indirect(&table, (&storage, 0)),
                CommandError::MissingUsage("INDIRECT_BUFFER"),
            );
            assert_refused(
                recorder.trace_rays_indirect2(&table, (&args, 64)),
                past(64, 104),
            );
        }
    });
    drop((storage, args, table, pipeline, bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn indirect_traces_need_their_features() {
    let mut request = ray_request();
    request
        .extensions
        .push(ash::khr::ray_tracing_pipeline::NAME);
    request
        .features
        .enable(|f: vk::PhysicalDeviceRayTracingPipelineFeaturesKHR| f.ray_tracing_pipeline(true));
    let Some(test) = test_device_with("indirect_traces_need_their_features", &request) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let pipeline = test_pipelines::ray_tracing(&desc(&bindings.layout, &stages)).unwrap();
    let table = table(&scene, &pipeline);
    let args = arguments(&scene, vk::BufferUsageFlags::INDIRECT_BUFFER, &[0; 128]);
    scene.run(|recorder| {
        // SAFETY: every trace here is refused, so nothing is recorded.
        unsafe {
            assert_refused(
                recorder.trace_rays_indirect(&table, (&args, 0)),
                CommandError::FeatureNotEnabled("rayTracingPipelineTraceRaysIndirect"),
            );
            assert_refused(
                recorder.trace_rays_indirect2(&table, (&args, 0)),
                CommandError::FeatureNotEnabled("rayTracingPipelineTraceRaysIndirect2"),
            );
        }
    });
    drop((args, table, pipeline, bindings, top, bottom, scene));
    test.finish();
}
