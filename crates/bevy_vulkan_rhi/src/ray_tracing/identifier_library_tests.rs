//! Device test for linking a ray tracing library whose stages were named by
//! identifier.

use ash::vk;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::test_pipeline::{bindings, desc, modules, ray_tracing_request, stages};
use super::{LibraryInterface, ShaderGroup};
use crate::accel::test_scene::Scene;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::test_pipelines;
use crate::pipeline::{
    PipelineCache, PipelineError, RayTracingPipelineDesc, ShaderCode, ShaderStage,
};
use crate::test_fixture::assert_refused;
use crate::test_support::{skip, support_for, test_device_with};

const INTERFACE: LibraryInterface = LibraryInterface {
    max_payload_size: 4,
    max_hit_attribute_size: 8,
};

fn request() -> DeviceRequest {
    let mut request = ray_tracing_request();
    request.extensions.extend([
        ash::khr::pipeline_library::NAME,
        ash::ext::shader_module_identifier::NAME,
    ]);
    request
        .features
        .enable(|f: vk::PhysicalDeviceShaderModuleIdentifierFeaturesEXT| {
            f.shader_module_identifier(true)
        });
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan13Features| f.pipeline_creation_cache_control(true));
    request
}

#[test]
#[ignore = "needs a Vulkan device"]
fn linking_traced_stages_named_by_identifier_fails_rather_than_compiles() {
    let name = "linking_traced_stages_named_by_identifier_fails_rather_than_compiles";
    let request = request();
    let features = ["shaderModuleIdentifier", "pipelineCreationCacheControl"];
    if support_for(name, &request.extensions, &features).is_none() {
        return;
    }
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build();
    let bindings = bindings(&test, &scene, &top);
    let cache = PipelineCache::new(&test.device, "warm").unwrap();
    let modules = modules(&test);
    let stages = stages(&modules);
    let warm = RayTracingPipelineDesc {
        stages: &stages[1..2],
        groups: &[ShaderGroup::General(0)],
        dynamic_stack_size: false,
        cache: Some(&cache),
        ..desc(&bindings.layout, &stages)
    };
    test_pipelines::ray_tracing_library(&warm, INTERFACE).unwrap();
    let identifier = modules[1].identifier().unwrap();
    let named_stages = [ShaderStage {
        code: ShaderCode::Identifier(&identifier),
        ..stages[1]
    }];
    let named = test_pipelines::ray_tracing_library(
        &RayTracingPipelineDesc {
            stages: &named_stages,
            flags: F::FAIL_ON_PIPELINE_COMPILE_REQUIRED,
            ..warm
        },
        INTERFACE,
    );
    match named {
        Ok(named) => {
            let libraries = [named];
            let link = |flags| {
                test_pipelines::ray_tracing(&RayTracingPipelineDesc {
                    stages: &stages[..1],
                    libraries: &libraries,
                    interface: Some(INTERFACE),
                    flags,
                    ..warm
                })
            };
            let reason =
                "libraries of stages named by identifier need FAIL_ON_PIPELINE_COMPILE_REQUIRED";
            assert_refused(link(F::empty()), PipelineError::Invalid(reason));
            let failing = link(F::FAIL_ON_PIPELINE_COMPILE_REQUIRED);
            assert!(
                matches!(
                    failing,
                    Ok(_) | Err(VulkanError::Pipeline(PipelineError::CompileRequired))
                ),
                "{failing:?}"
            );
        }
        // A cache hit is allowed but not promised.
        Err(VulkanError::Pipeline(PipelineError::CompileRequired)) => {
            skip(name, &"the driver didn't find the cached library");
        }
        Err(error) => panic!("{error}"),
    }
    drop((cache, bindings, top, bottom, scene));
    test.finish();
}
