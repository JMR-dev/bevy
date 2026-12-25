//! Device tests for ray tracing libraries and capture replay: a library's
//! groups linked into a pipeline that traces, handles replayed into a new
//! pipeline, and the links and replays the checks refuse.

use ash::vk;

use super::test_pipeline::{
    bindings, desc, modules, ray_tracing_request, stages, table, trace_scene, EXPECTED,
    TABLE_GROUPS,
};
use super::{LibraryInterface, RayTracingError, SbtGroups, ShaderBindingTable, ShaderGroup};
use crate::accel::test_scene::Scene;
use crate::commands::{CommandError, CommandPool};
use crate::descriptor::PipelineLayout;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::test_pipelines;
use crate::pipeline::{Pipeline, PipelineError, RayTracingPipelineDesc};
use crate::test_fixture::assert_refused;
use crate::test_support::{support_for, test_device_with};

/// A `uint` payload and a triangle's two barycentrics.
const INTERFACE: LibraryInterface = LibraryInterface {
    max_payload_size: 4,
    max_hit_attribute_size: 8,
};
/// The library's groups: the miss and closest hit stages.
const LIBRARY_GROUPS: [ShaderGroup; 2] = [
    ShaderGroup::General(0),
    ShaderGroup::Triangles {
        closest_hit: Some(1),
        any_hit: None,
    },
];
const CAPTURE: vk::PipelineCreateFlags2KHR =
    vk::PipelineCreateFlags2KHR::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY;

fn library_request() -> DeviceRequest {
    let mut request = ray_tracing_request();
    request.extensions.push(ash::khr::pipeline_library::NAME);
    request
}

fn capture_request() -> DeviceRequest {
    let mut request = ray_tracing_request();
    request
        .features
        .enable::<vk::PhysicalDeviceRayTracingPipelineFeaturesKHR>(|f| {
            f.ray_tracing_pipeline_shader_group_handle_capture_replay(true)
        });
    request
}

/// Checks `pipeline`, whose groups are its own ray generation group and then
/// [`LIBRARY_GROUPS`], reports stack sizes only for shaders its groups have.
fn check_stack_sizes(pipeline: &Pipeline) {
    use vk::ShaderGroupShaderKHR as Shader;
    for (group, shader) in [
        (0, Shader::GENERAL),
        (1, Shader::GENERAL),
        (2, Shader::CLOSEST_HIT),
    ] {
        pipeline.group_stack_size(group, shader).unwrap();
    }
    for (group, shader) in [
        (0, Shader::CLOSEST_HIT),
        (1, Shader::INTERSECTION),
        (2, Shader::GENERAL),
        (2, Shader::ANY_HIT),
    ] {
        let size = pipeline.group_stack_size(group, shader);
        assert!(
            matches!(
                size,
                Err(VulkanError::RayTracing(RayTracingError::Invalid(
                    "the group has no such shader"
                )))
            ),
            "{shader:?} of group {group}: {size:?}"
        );
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn links_a_library_into_a_pipeline_that_traces() {
    let name = "links_a_library_into_a_pipeline_that_traces";
    let Some(test) = test_device_with(name, &library_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let base = desc(&bindings.layout, &stages);
    let library_desc = RayTracingPipelineDesc {
        stages: &stages[1..],
        groups: &LIBRARY_GROUPS,
        dynamic_stack_size: false,
        ..base
    };
    let library = test_pipelines::ray_tracing_library(&library_desc, INTERFACE).unwrap();
    let library_pipeline = library.pipeline();
    assert_eq!(library_pipeline.group_count(), 2);
    for handles in [
        library_pipeline.group_handles(0, 2),
        library_pipeline.capture_replay_handles(0, 2),
    ] {
        assert!(
            matches!(
                handles,
                Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
                    "pipelineLibraryGroupHandles"
                )))
            ),
            "{handles:?}"
        );
    }
    assert!(!library.has_raygen());
    let libraries = [library];
    let pipeline = test_pipelines::ray_tracing(&RayTracingPipelineDesc {
        stages: &stages[..1],
        groups: &[ShaderGroup::General(0)],
        libraries: &libraries,
        interface: Some(INTERFACE),
        ..base
    })
    .unwrap();
    assert_eq!(pipeline.group_count(), 3);
    check_stack_sizes(&pipeline);
    // The library's miss group names its stage 0, as the pipeline's own ray
    // generation group does.
    let miss_as_raygen = SbtGroups {
        raygen: 1,
        ..TABLE_GROUPS
    };
    let refused =
        ShaderBindingTable::new(&scene.allocator, "table", &pipeline, (&miss_as_raygen, 0));
    let reason = "a table's ray generation record names a ray generation group";
    assert_refused(refused, RayTracingError::Invalid(reason));
    // The pipeline keeps what it linked alive.
    drop(libraries);
    let table = table(&scene, &pipeline);
    let hits = trace_scene(&scene, &bindings, &pipeline, |recorder| {
        // SAFETY: the structures are built, and `trace_scene` binds and
        // orders what the trace needs.
        unsafe { recorder.trace_rays(&table, [4, 1, 1]) }.unwrap();
    });
    assert_eq!(hits, EXPECTED);
    drop((table, pipeline, bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn links_ray_generation_from_a_library_in_a_library() {
    let name = "links_ray_generation_from_a_library_in_a_library";
    let Some(test) = test_device_with(name, &library_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let base = desc(&bindings.layout, &stages);
    let inner = test_pipelines::ray_tracing_library(
        &RayTracingPipelineDesc {
            stages: &stages[..1],
            groups: &[ShaderGroup::General(0)],
            ..base
        },
        INTERFACE,
    )
    .unwrap();
    assert!(inner.has_raygen());
    // Its groups come before those of the library it links, so ray
    // generation is group 2.
    let outer = test_pipelines::ray_tracing_library(
        &RayTracingPipelineDesc {
            stages: &stages[1..],
            groups: &LIBRARY_GROUPS,
            libraries: &[inner],
            ..base
        },
        INTERFACE,
    )
    .unwrap();
    assert!(outer.has_raygen());
    let pipeline = test_pipelines::ray_tracing(&RayTracingPipelineDesc {
        stages: &[],
        groups: &[],
        libraries: &[outer],
        interface: Some(INTERFACE),
        ..base
    })
    .unwrap();
    let groups = SbtGroups {
        raygen: 2,
        miss: &[0],
        hit: &[1],
        callable: &[],
    };
    ShaderBindingTable::new(&scene.allocator, "nested", &pipeline, (&groups, 0)).unwrap();
    drop((pipeline, bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_links_that_break_the_rules() {
    let name = "refuses_links_that_break_the_rules";
    let Some(test) = test_device_with(name, &library_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let other = bindings(&test, &scene, &top);
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let base = desc(&bindings.layout, &stages);
    let library_desc = RayTracingPipelineDesc {
        stages: &stages[1..],
        groups: &LIBRARY_GROUPS,
        dynamic_stack_size: false,
        ..base
    };
    let libraries = [test_pipelines::ray_tracing_library(&library_desc, INTERFACE).unwrap()];
    let linked = RayTracingPipelineDesc {
        stages: &stages[..1],
        groups: &[ShaderGroup::General(0)],
        libraries: &libraries,
        interface: Some(INTERFACE),
        ..base
    };
    let refused = |desc: &RayTracingPipelineDesc<'_>| {
        matches!(
            test_pipelines::ray_tracing(desc),
            Err(VulkanError::RayTracing(RayTracingError::Invalid(_))
                | VulkanError::Pipeline(PipelineError::Invalid(_)))
        )
    };
    assert!(refused(&RayTracingPipelineDesc {
        interface: None,
        ..linked
    }));
    assert!(refused(&RayTracingPipelineDesc {
        max_recursion_depth: 2,
        ..linked
    }));
    assert!(refused(&RayTracingPipelineDesc {
        layout: &other.layout,
        ..linked
    }));
    assert!(refused(&RayTracingPipelineDesc {
        replay_handles: Some(&[0; 96]),
        ..linked
    }));
    let flagged = test_pipelines::ray_tracing(&RayTracingPipelineDesc {
        flags: vk::PipelineCreateFlags2KHR::RAY_TRACING_NO_NULL_MISS_SHADERS,
        ..linked
    });
    assert!(
        matches!(
            flagged,
            Err(VulkanError::RayTracing(RayTracingError::Invalid(
                "libraries have the ray tracing flags of the pipeline linking them"
            )))
        ),
        "{flagged:?}"
    );
    let stageless = test_pipelines::ray_tracing_library(
        &RayTracingPipelineDesc {
            stages: &[],
            groups: &[ShaderGroup::Triangles {
                closest_hit: None,
                any_hit: None,
            }],
            ..library_desc
        },
        INTERFACE,
    );
    let reason = "a ray tracing pipeline has stages or links libraries";
    assert_refused(stageless, RayTracingError::Invalid(reason));
    let mut pool = CommandPool::new(&scene.timeline, "libraries").unwrap();
    let mut recorder = pool.begin().unwrap();
    assert!(matches!(
        recorder.bind_pipeline(libraries[0].pipeline()),
        Err(VulkanError::Command(CommandError::Invalid(
            "a library's pipeline is linked into others, not bound"
        )))
    ));
    drop(recorder.finish().unwrap());
    drop(pool);
    drop((libraries, other, bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn libraries_share_the_pipelines_descriptor_buffer_flag() {
    type F = vk::PipelineCreateFlags2KHR;
    let name = "libraries_share_the_pipelines_descriptor_buffer_flag";
    let extension = ash::ext::descriptor_buffer::NAME;
    if support_for(name, &[extension], &["descriptorBuffer"]).is_none() {
        return;
    }
    let mut request = library_request();
    request.extensions.push(extension);
    request
        .features
        .enable::<vk::PhysicalDeviceDescriptorBufferFeaturesEXT>(|f| f.descriptor_buffer(true));
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    // Without sets, only the flags given here say anything of descriptor
    // buffers. The library's shaders use none, and the links are refused.
    let layout = PipelineLayout::new(&test.device, "no sets", &[], &[]).unwrap();
    let modules = modules(&test);
    let stages = stages(&modules);
    let base = desc(&layout, &stages);
    for (library_flags, flags) in [
        (F::empty(), F::DESCRIPTOR_BUFFER_EXT),
        (F::DESCRIPTOR_BUFFER_EXT, F::empty()),
    ] {
        let library_desc = RayTracingPipelineDesc {
            stages: &stages[1..],
            groups: &LIBRARY_GROUPS,
            dynamic_stack_size: false,
            flags: library_flags,
            ..base
        };
        let libraries = [test_pipelines::ray_tracing_library(&library_desc, INTERFACE).unwrap()];
        let linked = test_pipelines::ray_tracing(&RayTracingPipelineDesc {
            stages: &stages[..1],
            groups: &[ShaderGroup::General(0)],
            libraries: &libraries,
            interface: Some(INTERFACE),
            flags,
            ..base
        });
        assert!(
            matches!(
                linked,
                Err(VulkanError::RayTracing(RayTracingError::Invalid(
                    "a pipeline and its libraries all use descriptor buffers or none do"
                )))
            ),
            "{linked:?}"
        );
    }
    drop((modules, layout));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn libraries_need_the_pipeline_library_extension() {
    let name = "libraries_need_the_pipeline_library_extension";
    let Some(test) = test_device_with(name, &ray_tracing_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let desc = desc(&bindings.layout, &stages);
    let missing = PipelineError::NeedsExtension("VK_KHR_pipeline_library");
    let library = test_pipelines::ray_tracing_library(&desc, INTERFACE);
    assert_refused(library, missing);
    let with_interface = test_pipelines::ray_tracing(&RayTracingPipelineDesc {
        interface: Some(INTERFACE),
        ..desc
    });
    assert_refused(with_interface, missing);
    drop((bindings, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn replays_captured_group_handles() {
    let name = "replays_captured_group_handles";
    let feature = "rayTracingPipelineShaderGroupHandleCaptureReplay";
    if support_for(name, &[], &[feature]).is_none() {
        return;
    }
    // Each run has a device of its own, as only some let pipelines that
    // replay handles follow ones that don't.
    let run = |replay_handles: Option<&[u8]>| {
        let test = test_device_with(name, &capture_request())?;
        let scene = Scene::new(&test);
        let (bottom, top) = scene.build();
        let bindings = bindings(&test, &scene, &top);
        let modules = modules(&test);
        let stages = stages(&modules);
        let plain_desc = desc(&bindings.layout, &stages);
        let pipeline = test_pipelines::ray_tracing(&RayTracingPipelineDesc {
            flags: CAPTURE,
            replay_handles,
            ..plain_desc
        })
        .unwrap();
        let replay = pipeline.capture_replay_handles(0, 3).unwrap();
        let handles = pipeline.group_handles(0, 3).unwrap();
        let plain = test_pipelines::ray_tracing(&plain_desc).unwrap();
        assert!(matches!(
            plain.capture_replay_handles(0, 3),
            Err(VulkanError::RayTracing(RayTracingError::Invalid(_)))
        ));
        drop((plain, pipeline, bindings, top, bottom, scene));
        test.finish();
        Some((replay, handles))
    };
    let Some((replay, handles)) = run(None) else {
        return;
    };
    let (_, replayed) = run(Some(&replay)).unwrap();
    assert_eq!(replayed, handles);
}
