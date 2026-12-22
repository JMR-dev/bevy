//! Device tests for the ray tracing extras: a pipeline compiled on
//! deferred threads, traces whose arguments the GPU reads from memory, and
//! the indirect traces the checks refuse.

use alloc::sync::Arc;

use ash::vk;

use super::indirect2_arguments;
use super::test_pipeline::{
    bindings, desc, modules, ray_tracing_request, stages, table, trace_scene, EXPECTED,
};
use crate::accel::test_scene::Scene;
use crate::buffer::{Buffer, BufferDesc};
use crate::deferred::DeferredOperation;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{Lifetime, MemoryUsage};
use crate::pipeline::{Deferral, Pipeline, PipelineError, RayTracingPipelineDesc};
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
    let refused = Pipeline::ray_tracing(&deferring);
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
    let pipeline = Pipeline::ray_tracing(&deferring).unwrap();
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
    let pipeline = Pipeline::ray_tracing(&desc(&bindings.layout, &stages)).unwrap();
    let table = table(&scene, &pipeline);
    let mut bytes = [4_u32, 1, 1, 0].map(u32::to_le_bytes).concat();
    bytes.extend(indirect2_arguments(&table.regions().unwrap(), [4, 1, 1]));
    let args = arguments(&scene, vk::BufferUsageFlags::INDIRECT_BUFFER, &bytes);
    let traces: [&dyn Fn(&mut crate::commands::CommandRecorder<'_>); 2] = [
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
    let pipeline = Pipeline::ray_tracing(&desc(&bindings.layout, &stages)).unwrap();
    let table = table(&scene, &pipeline);
    let args = arguments(&scene, vk::BufferUsageFlags::INDIRECT_BUFFER, &[0; 128]);
    let storage = arguments(&scene, vk::BufferUsageFlags::STORAGE_BUFFER, &[0; 128]);
    let refused = |result: Result<(), VulkanError>| result.is_err();
    scene.run(|recorder| {
        // SAFETY: every trace here is refused, so nothing is recorded.
        unsafe {
            assert!(refused(recorder.trace_rays_indirect(&table, (&args, 2))));
            assert!(refused(recorder.trace_rays_indirect(&table, (&args, 120))));
            assert!(refused(recorder.trace_rays_indirect(&table, (&storage, 0))));
            assert!(refused(recorder.trace_rays_indirect2(&table, (&args, 64))));
        }
    });
    drop((storage, args, table, pipeline, bindings, top, bottom, scene));
    test.finish();
}
