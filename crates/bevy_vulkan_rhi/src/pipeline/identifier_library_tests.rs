//! Device test for linking a library whose stage was named by identifier.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as P;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::triangle_scene::TriangleScene;
use super::{
    GraphicsPipelineDesc, GraphicsState, LinkDesc, PipelineCache, PipelineError, PipelineLibrary,
    ShaderCode, ShaderStage,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::test_pipelines;
use crate::test_fixture::assert_refused;
use crate::test_support::{skip, support_for, test_device_with};

const OTHER_PARTS: P = P::from_raw(
    P::VERTEX_INPUT_INTERFACE.as_raw()
        | P::PRE_RASTERIZATION_SHADERS.as_raw()
        | P::FRAGMENT_OUTPUT_INTERFACE.as_raw(),
);

fn request() -> DeviceRequest {
    let mut request = DeviceRequest {
        extensions: vec![
            ash::ext::graphics_pipeline_library::NAME,
            ash::ext::shader_module_identifier::NAME,
        ],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT| {
            f.graphics_pipeline_library(true)
        });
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

/// The triangle's fragment shader as a library made from its identifier,
/// after one made from its module has warmed `cache`.
fn fragment_by_identifier(
    desc: &GraphicsPipelineDesc<'_>,
    cache: &PipelineCache,
) -> Result<Arc<PipelineLibrary>, VulkanError> {
    let fragment = desc.state.stages[1];
    let ShaderCode::Module(module) = fragment.code else {
        panic!("the scene makes its stages from modules");
    };
    let warm = GraphicsPipelineDesc {
        cache: Some(cache),
        ..*desc
    };
    test_pipelines::library(&warm, P::FRAGMENT_SHADER)?;
    let identifier = module.identifier()?;
    let stages = [ShaderStage {
        code: ShaderCode::Identifier(&identifier),
        ..fragment
    }];
    let named = GraphicsPipelineDesc {
        state: GraphicsState {
            stages: &stages,
            ..desc.state
        },
        flags: F::FAIL_ON_PIPELINE_COMPILE_REQUIRED,
        ..warm
    };
    test_pipelines::library(&named, P::FRAGMENT_SHADER)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn linking_stages_named_by_identifier_fails_rather_than_compiles() {
    let name = "linking_stages_named_by_identifier_fails_rather_than_compiles";
    let features = [
        "graphicsPipelineLibrary",
        "shaderModuleIdentifier",
        "pipelineCreationCacheControl",
    ];
    let request = request();
    if support_for(name, &request.extensions, &features).is_none() {
        return;
    }
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let cache = PipelineCache::new(&test.device, "warm").unwrap();
    let named = scene.with_desc(&test, |_| {}, |desc| fragment_by_identifier(desc, &cache));
    match named {
        Ok(named) => {
            let others = scene
                .with_desc(
                    &test,
                    |_| {},
                    |desc| test_pipelines::library(desc, OTHER_PARTS),
                )
                .unwrap();
            let link = |flags| {
                test_pipelines::link(&LinkDesc {
                    name: "linked",
                    layout: &scene.layout,
                    libraries: &[&named, &others],
                    cache: Some(&cache),
                    flags,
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
    drop((cache, scene));
    test.finish();
}
