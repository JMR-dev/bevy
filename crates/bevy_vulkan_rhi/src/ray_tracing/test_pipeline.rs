//! A raygen, miss and closest hit pipeline over the one-triangle scene, for
//! ray tracing device tests: its device request, shaders, bindings, table
//! and a helper that records a trace and reads back what each ray hit.

use alloc::sync::Arc;

use ash::vk;

use super::{SbtGroups, SbtRegionKind, ShaderBindingTable, ShaderGroup};
use crate::accel::test_scene::{ray_request, Scene};
use crate::accel::AccelerationStructure;
use crate::barrier::{Access, Shader};
use crate::commands::CommandRecorder;
use crate::descriptor::{
    BindingDesc, BufferBinding, DescriptorAllocator, DescriptorSet, DescriptorWrite,
    PipelineLayout, SetBacking, SetLayoutCache, SetLayoutDesc,
};
use crate::device_request::DeviceRequest;
use crate::pipeline::{spirv_words, Pipeline, RayTracingPipelineDesc, ShaderModule, ShaderStage};
use crate::test_support::TestDevice;

type S = vk::ShaderStageFlags;

const RAYGEN: &[u8] = include_bytes!("../test_shaders/trace.rgen.spv");
const MISS: &[u8] = include_bytes!("../test_shaders/trace.rmiss.spv");
const CLOSEST_HIT: &[u8] = include_bytes!("../test_shaders/trace.rchit.spv");
/// The value the hit group's record holds, which hits report.
pub(crate) const RECORD_VALUE: u32 = 7;
/// What the four rays report: rays 0 and 2 hit the triangle.
pub(crate) const EXPECTED: [u32; 4] = [RECORD_VALUE, 0, RECORD_VALUE, 0];
pub(crate) const GROUPS: [ShaderGroup; 3] = [
    ShaderGroup::General(0),
    ShaderGroup::General(1),
    ShaderGroup::Triangles {
        closest_hit: Some(2),
        any_hit: None,
    },
];
pub(crate) const TABLE_GROUPS: SbtGroups<'static> = SbtGroups {
    raygen: 0,
    miss: &[1],
    hit: &[2],
    callable: &[],
};

/// The scene's request plus ray tracing pipelines.
pub(crate) fn ray_tracing_request() -> DeviceRequest {
    let mut request = ray_request();
    request
        .extensions
        .push(ash::khr::ray_tracing_pipeline::NAME);
    request
        .features
        .enable::<vk::PhysicalDeviceRayTracingPipelineFeaturesKHR>(|f| {
            f.ray_tracing_pipeline(true)
                .ray_tracing_pipeline_trace_rays_indirect(true)
        });
    request
}

/// The three stages' modules, in group order.
pub(crate) fn modules(test: &TestDevice) -> [Arc<ShaderModule>; 3] {
    [RAYGEN, MISS, CLOSEST_HIT].map(|bytes| {
        ShaderModule::new(&test.device, "trace", &spirv_words(bytes).unwrap()).unwrap()
    })
}

/// The three stages, in group order.
pub(crate) fn stages(modules: &[Arc<ShaderModule>; 3]) -> [ShaderStage<'_>; 3] {
    [
        ShaderStage::new(S::RAYGEN_KHR, &modules[0]),
        ShaderStage::new(S::MISS_KHR, &modules[1]),
        ShaderStage::new(S::CLOSEST_HIT_KHR, &modules[2]),
    ]
}

/// The pipeline over `stages`, with a dynamic stack size.
pub(crate) fn desc<'a>(
    layout: &'a Arc<PipelineLayout>,
    stages: &'a [ShaderStage<'a>],
) -> RayTracingPipelineDesc<'a> {
    RayTracingPipelineDesc {
        name: "trace",
        layout,
        stages,
        groups: &GROUPS,
        max_recursion_depth: 1,
        dynamic_stack_size: true,
        cache: None,
        flags: vk::PipelineCreateFlags2KHR::empty(),
        deferred: None,
        libraries: &[],
        interface: None,
        replay_handles: None,
    }
}

/// The layout of a scene and a hits buffer, and a set of it.
pub(crate) struct Bindings {
    pub layout: Arc<PipelineLayout>,
    pub set: Arc<DescriptorSet>,
    _layouts: SetLayoutCache,
    _descriptors: DescriptorAllocator,
}

pub(crate) fn bindings(
    test: &TestDevice,
    scene: &Scene,
    top: &Arc<AccelerationStructure>,
) -> Bindings {
    let layouts = SetLayoutCache::new(&test.device);
    let structures = vk::DescriptorType::ACCELERATION_STRUCTURE_KHR;
    let set_layout = layouts
        .get(&SetLayoutDesc {
            bindings: vec![
                BindingDesc::new(0, structures, 1, S::RAYGEN_KHR),
                BindingDesc::new(1, vk::DescriptorType::STORAGE_BUFFER, 1, S::RAYGEN_KHR),
            ],
            backing: SetBacking::Pool,
        })
        .unwrap();
    let layout = PipelineLayout::new(&test.device, "trace", &[set_layout], &[]).unwrap();
    let descriptors = DescriptorAllocator::new(&test.device);
    let set = descriptors
        .allocate(&layout.set_layouts()[0], "trace")
        .unwrap();
    let hits = [BufferBinding::whole(&scene.hits)];
    // SAFETY: the set is new, so no submission uses it.
    unsafe {
        set.write(&[
            DescriptorWrite::AccelerationStructures {
                binding: 0,
                first_element: 0,
                structures: &[top],
            },
            DescriptorWrite::Buffers {
                binding: 1,
                first_element: 0,
                buffers: &hits,
            },
        ])
    }
    .unwrap();
    Bindings {
        layout,
        set,
        _layouts: layouts,
        _descriptors: descriptors,
    }
}

/// `pipeline`'s table, with the hit record holding [`RECORD_VALUE`].
pub(crate) fn table(scene: &Scene, pipeline: &Arc<Pipeline>) -> Arc<ShaderBindingTable> {
    let table =
        ShaderBindingTable::new(&scene.allocator, "table", pipeline, (&TABLE_GROUPS, 4)).unwrap();
    table
        .write_data(SbtRegionKind::Hit, 0, &RECORD_VALUE.to_le_bytes())
        .unwrap();
    table
}

/// The pipeline's stack bytes, for rays that recurse no deeper than one.
pub(crate) fn stack_size(pipeline: &Pipeline) -> u32 {
    let raygen = pipeline
        .group_stack_size(0, vk::ShaderGroupShaderKHR::GENERAL)
        .unwrap();
    let miss = pipeline
        .group_stack_size(1, vk::ShaderGroupShaderKHR::GENERAL)
        .unwrap();
    let hit = pipeline
        .group_stack_size(2, vk::ShaderGroupShaderKHR::CLOSEST_HIT)
        .unwrap();
    u32::try_from(raygen + miss.max(hit)).unwrap()
}

/// Binds `pipeline` and `bindings`, sets its stack size, records the trace
/// with `trace`, and orders the hits for the host; `trace` should launch
/// four rays through `pipeline`'s table.
pub(crate) fn record_trace(
    recorder: &mut CommandRecorder<'_>,
    (scene, bindings, pipeline): (&Scene, &Bindings, &Arc<Pipeline>),
    trace: impl FnOnce(&mut CommandRecorder<'_>),
) {
    recorder.bind_pipeline(pipeline).unwrap();
    recorder
        .bind_descriptor_sets(
            vk::PipelineBindPoint::RAY_TRACING_KHR,
            &bindings.layout,
            0,
            &[&bindings.set],
            &[],
        )
        .unwrap();
    // SAFETY: the stack covers the groups at a recursion depth of one.
    unsafe { recorder.set_ray_tracing_stack_size(stack_size(pipeline)) }.unwrap();
    trace(recorder);
    recorder
        .buffer_barrier(
            &scene.hits,
            &[Access::ShaderStorageWrite(Shader::RayTracing)],
            &[Access::HostRead],
        )
        .unwrap();
}

/// Runs [`record_trace`] and returns what each of the four rays reported.
pub(crate) fn trace_scene(
    scene: &Scene,
    bindings: &Bindings,
    pipeline: &Arc<Pipeline>,
    trace: impl FnOnce(&mut CommandRecorder<'_>),
) -> [u32; 4] {
    scene.run(|recorder| record_trace(recorder, (scene, bindings, pipeline), trace));
    scene.hits()
}
