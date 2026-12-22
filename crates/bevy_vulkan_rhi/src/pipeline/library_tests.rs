//! Device tests for graphics pipeline libraries: parts made ahead, linked
//! into pipelines that draw, and the refusals.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::DynamicState as S;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as P;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::triangle_scene::{pixel, TriangleScene, INSIDE, SIZE};
use super::{GraphicsPipelineDesc, LinkDesc, Pipeline, PipelineError, PipelineLibrary, ALL_PARTS};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

const ONE_EACH: [P; 4] = [
    P::VERTEX_INPUT_INTERFACE,
    P::PRE_RASTERIZATION_SHADERS,
    P::FRAGMENT_SHADER,
    P::FRAGMENT_OUTPUT_INTERFACE,
];
const TWO_HALVES: [P; 2] = [
    P::from_raw(P::VERTEX_INPUT_INTERFACE.as_raw() | P::FRAGMENT_OUTPUT_INTERFACE.as_raw()),
    P::from_raw(P::PRE_RASTERIZATION_SHADERS.as_raw() | P::FRAGMENT_SHADER.as_raw()),
];

fn library_device(test_name: &'static str) -> Option<TestDevice> {
    let extension = ash::ext::graphics_pipeline_library::NAME;
    support_for(test_name, &[extension], &["graphicsPipelineLibrary"])?;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request
        .features
        .enable(|f: vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT| {
            f.graphics_pipeline_library(true)
        });
    test_device_with(test_name, &request)
}

/// One library per entry of `parts`, from `desc` with `flags` added.
fn libraries(
    desc: &GraphicsPipelineDesc<'_>,
    parts: &[P],
    flags: F,
) -> Result<Vec<Arc<PipelineLibrary>>, VulkanError> {
    let desc = GraphicsPipelineDesc {
        flags: desc.flags | flags,
        ..*desc
    };
    parts
        .iter()
        .map(|&part| PipelineLibrary::new(&desc, part))
        .collect()
}

fn link(
    scene: &TriangleScene,
    libraries: &[Arc<PipelineLibrary>],
    flags: F,
) -> Result<Arc<Pipeline>, VulkanError> {
    let libraries: Vec<&Arc<PipelineLibrary>> = libraries.iter().collect();
    Pipeline::link(&LinkDesc {
        name: "linked",
        layout: &scene.layout,
        libraries: &libraries,
        cache: None,
        flags,
    })
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn links_libraries_into_pipelines_that_draw() {
    let Some(test) = library_device("links_libraries_into_pipelines_that_draw") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let dynamic = |state: &mut super::GraphicsState<'_>| state.dynamic_states = &[S::CULL_MODE];
    let retain = F::RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT;
    let quarters = scene
        .with_desc(&test, dynamic, |desc| libraries(desc, &ONE_EACH, retain))
        .unwrap();
    let output = &quarters[3];
    assert_eq!(output.parts(), P::FRAGMENT_OUTPUT_INTERFACE);
    assert!(
        output.dynamic_states().is_empty(),
        "no output state is dynamic"
    );
    let optimized = link(&scene, &quarters, F::LINK_TIME_OPTIMIZATION_EXT).unwrap();
    assert_eq!(optimized.libraries().len(), 4);
    let mut states = optimized.dynamic_states().to_vec();
    states.sort_by_key(|state| state.as_raw());
    assert_eq!(states, [S::VIEWPORT, S::SCISSOR, S::CULL_MODE]);
    let halves = scene
        .with_desc(&test, dynamic, |desc| {
            libraries(desc, &TWO_HALVES, F::empty())
        })
        .unwrap();
    let fast = link(&scene, &halves, F::empty()).unwrap();
    for pipeline in [&optimized, &fast] {
        let scene = TriangleScene::new(&test);
        scene.draw_with(&test, pipeline, |recorder| {
            recorder.set_cull_mode(vk::CullModeFlags::NONE).unwrap();
        });
        assert_eq!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), INSIDE);
    }
    drop((optimized, fast, quarters, halves, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_links_that_break_the_rules() {
    let Some(test) = library_device("refuses_links_that_break_the_rules") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let quarters = scene
        .with_desc(&test, |_| {}, |desc| libraries(desc, &ONE_EACH, F::empty()))
        .unwrap();
    let invalid = |result: Result<Arc<Pipeline>, VulkanError>| {
        matches!(
            result,
            Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
        )
    };
    assert!(invalid(link(&scene, &quarters[..3], F::empty())));
    let twice = [quarters.clone(), vec![quarters[0].clone()]].concat();
    assert!(invalid(link(&scene, &twice, F::empty())));
    assert!(invalid(link(
        &scene,
        &quarters,
        F::LINK_TIME_OPTIMIZATION_EXT
    )));
    let other = TriangleScene::new(&test);
    assert!(invalid(link(&other, &quarters, F::empty())));
    let nothing = scene.with_desc(&test, |_| {}, |desc| PipelineLibrary::new(desc, P::empty()));
    assert!(matches!(
        nothing,
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    drop((quarters, other, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_libraries_the_device_lacks() {
    let Some(test) = test_device("refuses_libraries_the_device_lacks") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let refused = scene.with_desc(&test, |_| {}, |desc| PipelineLibrary::new(desc, ALL_PARTS));
    assert!(matches!(
        refused,
        Err(VulkanError::Pipeline(PipelineError::NeedsExtension(_)))
    ));
    drop(scene);
    test.finish();
}
