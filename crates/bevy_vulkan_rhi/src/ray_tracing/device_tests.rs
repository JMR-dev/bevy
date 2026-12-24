//! Device tests for ray tracing pipelines: a raygen, miss and closest hit
//! pipeline traced through a shader binding table with record data, and
//! the pipelines, tables and traces the checks refuse.

use ash::vk;

use super::test_pipeline::{
    bindings, desc, modules, ray_tracing_request, stages, table, trace_scene, EXPECTED,
    TABLE_GROUPS,
};
use super::{RayTracingError, SbtGroups, SbtRegionKind, ShaderBindingTable, ShaderGroup};
use crate::accel::test_scene::{Scene, BUILD};
use crate::accel::Level;
use crate::error::VulkanError;
use crate::pipeline::test_pipelines;
use crate::pipeline::{PipelineError, RayTracingPipelineDesc};
use crate::test_fixture::assert_refused;
use crate::test_support::{support_for, test_device_with};

#[test]
#[ignore = "needs a Vulkan device"]
fn traces_rays_through_a_shader_binding_table() {
    let name = "traces_rays_through_a_shader_binding_table";
    let Some(test) = test_device_with(name, &ray_tracing_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let pipeline = test_pipelines::ray_tracing(&desc(&bindings.layout, &stages)).unwrap();
    let table = table(&scene, &pipeline);
    let hits = trace_scene(&scene, &bindings, &pipeline, |recorder| {
        // SAFETY: the structures are built, and `trace_scene` binds the
        // pipeline, its set and its stack size, and orders the rays'
        // writes before the host reads them.
        unsafe { recorder.trace_rays(&table, [4, 1, 1]) }.unwrap();
    });
    assert_eq!(hits, EXPECTED);
    drop((table, pipeline, bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_pipelines_tables_and_traces_that_break_the_rules() {
    let name = "refuses_pipelines_tables_and_traces_that_break_the_rules";
    let Some(test) = test_device_with(name, &ray_tracing_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let desc = desc(&bindings.layout, &stages);
    let refused = |desc: &RayTracingPipelineDesc<'_>| {
        matches!(
            test_pipelines::ray_tracing(desc),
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
        test_pipelines::ray_tracing(&RayTracingPipelineDesc {
            flags: vk::PipelineCreateFlags2KHR::LIBRARY,
            ..desc
        }),
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    let pipeline = test_pipelines::ray_tracing(&desc).unwrap();
    assert_eq!(pipeline.group_count(), 3);
    assert!(matches!(
        pipeline.group_handles(2, 2),
        Err(VulkanError::RayTracing(RayTracingError::Invalid(_)))
    ));
    let past = SbtGroups {
        hit: &[3],
        ..TABLE_GROUPS
    };
    let miss_as_hit = SbtGroups {
        hit: &[1],
        ..TABLE_GROUPS
    };
    for (groups, reason) in [
        (past, "a table names a group past the pipeline's"),
        (miss_as_hit, "a table's hit records name hit groups"),
    ] {
        let table = ShaderBindingTable::new(&scene.allocator, "table", &pipeline, (&groups, 0));
        assert_refused(table, RayTracingError::Invalid(reason));
    }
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

#[test]
#[ignore = "needs a Vulkan device"]
fn hit_groups_need_the_shaders_flags_promise() {
    let name = "hit_groups_need_the_shaders_flags_promise";
    let Some(test) = test_device_with(name, &ray_tracing_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let made = test_pipelines::ray_tracing(&RayTracingPipelineDesc {
        flags: vk::PipelineCreateFlags2KHR::RAY_TRACING_NO_NULL_ANY_HIT_SHADERS,
        ..desc(&bindings.layout, &stages)
    });
    assert!(
        matches!(
            made,
            Err(VulkanError::RayTracing(RayTracingError::Invalid(
                "a flag promises every hit group an any hit shader"
            )))
        ),
        "{made:?}"
    );
    drop((made, bindings, top, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn pipelines_skip_one_kind_of_geometry_at_most() {
    use vk::PipelineCreateFlags2KHR as F;
    let name = "pipelines_skip_one_kind_of_geometry_at_most";
    if support_for(name, &[], &["rayTraversalPrimitiveCulling"]).is_none() {
        return;
    }
    let mut request = ray_tracing_request();
    request
        .features
        .enable::<vk::PhysicalDeviceRayTracingPipelineFeaturesKHR>(|f| {
            f.ray_traversal_primitive_culling(true)
        });
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let scene = Scene::new(&test);
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let make = |flags| {
        test_pipelines::ray_tracing(&RayTracingPipelineDesc {
            flags,
            ..desc(&bindings.layout, &stages)
        })
    };
    drop(make(F::RAY_TRACING_SKIP_AABBS).unwrap());
    let made = make(F::RAY_TRACING_SKIP_AABBS | F::RAY_TRACING_SKIP_TRIANGLES);
    assert!(
        matches!(
            made,
            Err(VulkanError::Pipeline(PipelineError::Invalid(
                "a pipeline can't skip both triangles and AABBs"
            )))
        ),
        "{made:?}"
    );
    drop((made, bindings, top, scene));
    test.finish();
}
