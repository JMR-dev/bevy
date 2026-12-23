//! Device tests for tessellation: the triangle drawn as one patch, split
//! by pass-through tessellation shaders, covers the same pixels.

use alloc::sync::Arc;

use ash::vk;

use super::state_rules::any_dynamic_topology;
use super::triangle_scene::{pixel, TriangleScene, INSIDE, SIZE, VERTEX};
use super::{GraphicsState, Pipeline, PipelineError, ShaderStage, Tessellation};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::test_support::{support_for, test_device_with, TestDevice};

const CONTROL: &[u8] = include_bytes!("../test_shaders/passthrough.tesc.spv");
const EVALUATION: &[u8] = include_bytes!("../test_shaders/passthrough.tese.spv");

#[test]
#[ignore = "needs a Vulkan device"]
fn draws_the_triangle_as_a_tessellated_patch() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable_core(|f| f.tessellation_shader(true));
    let Some(test) = test_device_with("draws_the_triangle_as_a_tessellated_patch", &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = tessellated_pipeline(&test, &scene, |state| {
        state.primitive.topology = vk::PrimitiveTopology::PATCH_LIST;
    });
    scene.draw_with(&test, &pipeline.unwrap(), |_| {});
    assert_triangle(&scene.pixels());
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn recording_makes_a_tessellating_pipeline_draw_patches() {
    const TEST: &str = "recording_makes_a_tessellating_pipeline_draw_patches";
    let extension = ash::ext::extended_dynamic_state3::NAME;
    if support_for(TEST, &[extension], &[]).is_none() {
        return;
    }
    let mut request = DeviceRequest {
        extensions: vec![extension],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable_core(|f| f.tessellation_shader(true));
    let Some(test) = test_device_with(TEST, &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = tessellated_pipeline(&test, &scene, |state| {
        state.primitive.topology = vk::PrimitiveTopology::TRIANGLE_LIST;
        state.dynamic_states = &[vk::DynamicState::PRIMITIVE_TOPOLOGY];
    });
    if any_dynamic_topology(&test.device) {
        scene.draw_with(&test, &pipeline.unwrap(), |recorder| {
            let patches = vk::PrimitiveTopology::PATCH_LIST;
            recorder.set_primitive_topology(patches).unwrap();
        });
        assert_triangle(&scene.pixels());
    } else {
        assert!(
            matches!(
                pipeline,
                Err(VulkanError::Pipeline(PipelineError::Invalid(
                    "tessellation draws patch lists"
                )))
            ),
            "{pipeline:?}"
        );
    }
    drop(scene);
    test.finish();
}

/// The triangle's pipeline with pass-through tessellation of three point
/// patches, and `adjust` applied to its state.
fn tessellated_pipeline(
    test: &TestDevice,
    scene: &TriangleScene,
    adjust: impl FnOnce(&mut GraphicsState<'_>),
) -> Result<Arc<Pipeline>, VulkanError> {
    let module = |name, bytes| test_module(&test.device, name, bytes);
    let control = module("passthrough.tesc", CONTROL);
    let evaluation = module("passthrough.tese", EVALUATION);
    let extra = [
        ShaderStage::new(vk::ShaderStageFlags::TESSELLATION_CONTROL, &control),
        ShaderStage::new(vk::ShaderStageFlags::TESSELLATION_EVALUATION, &evaluation),
    ];
    let tessellate = |state: &mut GraphicsState<'_>| {
        state.tessellation = Some(Tessellation::new(3));
        adjust(state);
    };
    scene.with_stages_desc(test, VERTEX, &extra, tessellate, test_pipelines::graphics)
}

/// Asserts `pixels` hold the triangle, in the middle and not in the corner.
fn assert_triangle(pixels: &[u8]) {
    assert_eq!(pixel(pixels, SIZE / 2, SIZE / 2), INSIDE);
    assert_eq!(pixel(pixels, 0, 0), [0; 4]);
}
