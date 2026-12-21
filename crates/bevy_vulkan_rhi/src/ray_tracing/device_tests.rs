//! Device tests for ray tracing pipelines: a raygen, miss and closest hit
//! pipeline traced through a shader binding table with record data, and
//! the pipelines, tables and traces the checks refuse.

use alloc::sync::Arc;

use ash::vk;

use super::{RayTracingError, SbtGroups, SbtRegionKind, ShaderBindingTable, ShaderGroup};
use crate::accel::test_scene::{ray_request, Scene, BUILD};
use crate::accel::AccelerationStructure;
use crate::barrier::{Access, Shader};
use crate::descriptor::{
    BindingDesc, BufferBinding, DescriptorAllocator, DescriptorSet, DescriptorWrite,
    PipelineLayout, SetBacking, SetLayoutCache, SetLayoutDesc,
};
use crate::error::VulkanError;
use crate::pipeline::{
    spirv_words, Pipeline, PipelineError, RayTracingPipelineDesc, ShaderModule, ShaderStage,
};
use crate::test_support::{test_device_with, TestDevice};

type S = vk::ShaderStageFlags;

const RAYGEN: &[u8] = include_bytes!("../test_shaders/trace.rgen.spv");
const MISS: &[u8] = include_bytes!("../test_shaders/trace.rmiss.spv");
const CLOSEST_HIT: &[u8] = include_bytes!("../test_shaders/trace.rchit.spv");
/// The value the hit group's record holds, which hits report.
const RECORD_VALUE: u32 = 7;
const GROUPS: [ShaderGroup; 3] = [
    ShaderGroup::General(0),
    ShaderGroup::General(1),
    ShaderGroup::Triangles {
        closest_hit: Some(2),
        any_hit: None,
    },
];
const TABLE_GROUPS: SbtGroups<'static> = SbtGroups {
    raygen: 0,
    miss: &[1],
    hit: &[2],
    callable: &[],
};

fn ray_tracing_device(name: &'static str) -> Option<TestDevice> {
    let mut request = ray_request();
    request
        .extensions
        .push(ash::khr::ray_tracing_pipeline::NAME);
    request
        .features
        .enable::<vk::PhysicalDeviceRayTracingPipelineFeaturesKHR>(|f| {
            f.ray_tracing_pipeline(true)
        });
    test_device_with(name, &request)
}

/// The three stages' modules, in group order.
fn modules(test: &TestDevice) -> [Arc<ShaderModule>; 3] {
    [RAYGEN, MISS, CLOSEST_HIT].map(|bytes| {
        ShaderModule::new(&test.device, "trace", &spirv_words(bytes).unwrap()).unwrap()
    })
}

/// The layout of a scene and a hits buffer, and a set of it.
struct Bindings {
    layout: Arc<PipelineLayout>,
    set: Arc<DescriptorSet>,
    _layouts: SetLayoutCache,
    _descriptors: DescriptorAllocator,
}

fn bindings(test: &TestDevice, scene: &Scene, top: &Arc<AccelerationStructure>) -> Bindings {
    let layouts = SetLayoutCache::new(&test.device);
    let set_layout = layouts
        .get(&SetLayoutDesc {
            bindings: vec![
                BindingDesc::new(
                    0,
                    vk::DescriptorType::ACCELERATION_STRUCTURE_KHR,
                    1,
                    S::RAYGEN_KHR,
                ),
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

/// The pipeline's stack bytes, for rays that recurse no deeper than one.
fn stack_size(pipeline: &Pipeline) -> u32 {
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

#[test]
#[ignore = "needs a Vulkan device"]
fn traces_rays_through_a_shader_binding_table() {
    let Some(test) = ray_tracing_device("traces_rays_through_a_shader_binding_table") else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let kinds = [S::RAYGEN_KHR, S::MISS_KHR, S::CLOSEST_HIT_KHR];
    let stages: Vec<_> = kinds
        .iter()
        .zip(&modules)
        .map(|(kind, module)| ShaderStage::new(*kind, module))
        .collect();
    let pipeline = Pipeline::ray_tracing(&RayTracingPipelineDesc {
        name: "trace",
        layout: &bindings.layout,
        stages: &stages,
        groups: &GROUPS,
        max_recursion_depth: 1,
        dynamic_stack_size: true,
        cache: None,
        flags: vk::PipelineCreateFlags2KHR::empty(),
    })
    .unwrap();
    let table =
        ShaderBindingTable::new(&scene.allocator, "table", &pipeline, (&TABLE_GROUPS, 4)).unwrap();
    table
        .write_data(SbtRegionKind::Hit, 0, &RECORD_VALUE.to_le_bytes())
        .unwrap();
    let stack = stack_size(&pipeline);
    scene.run(|recorder| {
        // SAFETY: the structures were built by the last submission, which
        // the host waited for; the table was written before this one, and
        // the barrier orders the rays' writes before the host reads them.
        unsafe {
            recorder.bind_pipeline(&pipeline);
            recorder
                .bind_descriptor_sets(
                    vk::PipelineBindPoint::RAY_TRACING_KHR,
                    &bindings.layout,
                    0,
                    &[&bindings.set],
                    &[],
                )
                .unwrap();
            recorder.set_ray_tracing_stack_size(stack).unwrap();
            recorder.trace_rays(&table, [4, 1, 1]).unwrap();
            recorder
                .buffer_barrier(
                    &scene.hits,
                    &[Access::ShaderStorageWrite(Shader::RayTracing)],
                    &[Access::HostRead],
                )
                .unwrap();
        }
    });
    assert_eq!(scene.hits(), [RECORD_VALUE, 0, RECORD_VALUE, 0]);
    drop((table, pipeline, bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_pipelines_tables_and_traces_that_break_the_rules() {
    let Some(test) = ray_tracing_device("refuses_pipelines_tables_and_traces_that_break_the_rules")
    else {
        return;
    };
    let scene = Scene::new(&test);
    let top = scene.structure(crate::accel::Level::Top, BUILD, scene.instance_geometry());
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = [
        ShaderStage::new(S::RAYGEN_KHR, &modules[0]),
        ShaderStage::new(S::MISS_KHR, &modules[1]),
        ShaderStage::new(S::CLOSEST_HIT_KHR, &modules[2]),
    ];
    let desc = RayTracingPipelineDesc {
        name: "trace",
        layout: &bindings.layout,
        stages: &stages,
        groups: &GROUPS,
        max_recursion_depth: 1,
        dynamic_stack_size: false,
        cache: None,
        flags: vk::PipelineCreateFlags2KHR::empty(),
    };
    let refused = |desc: &RayTracingPipelineDesc<'_>| {
        matches!(
            Pipeline::ray_tracing(desc),
            Err(VulkanError::RayTracing(_) | VulkanError::Pipeline(_))
        )
    };
    let swapped = [ShaderGroup::General(2), ShaderGroup::General(1)];
    assert!(refused(&RayTracingPipelineDesc {
        groups: &swapped,
        ..desc
    }));
    assert!(refused(&RayTracingPipelineDesc {
        max_recursion_depth: 1_000,
        ..desc
    }));
    assert!(matches!(
        Pipeline::ray_tracing(&RayTracingPipelineDesc {
            flags: vk::PipelineCreateFlags2KHR::LIBRARY,
            ..desc
        }),
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    let pipeline = Pipeline::ray_tracing(&desc).unwrap();
    assert_eq!(pipeline.group_count(), 3);
    assert!(matches!(
        pipeline.group_handles(2, 2),
        Err(VulkanError::RayTracing(RayTracingError::Invalid(_)))
    ));
    let past = SbtGroups {
        hit: &[3],
        ..TABLE_GROUPS
    };
    assert!(ShaderBindingTable::new(&scene.allocator, "table", &pipeline, (&past, 0)).is_err());
    let table =
        ShaderBindingTable::new(&scene.allocator, "table", &pipeline, (&TABLE_GROUPS, 0)).unwrap();
    assert!(table.write_data(SbtRegionKind::Hit, 0, &[0; 4]).is_err());
    scene.run(|recorder| {
        // SAFETY: the refused trace records nothing.
        unsafe {
            assert!(matches!(
                recorder.trace_rays(&table, [u32::MAX, 1, 1]),
                Err(VulkanError::RayTracing(RayTracingError::Limit { .. }))
            ));
        }
    });
    drop((table, pipeline, bindings, top, scene));
    test.finish();
}
