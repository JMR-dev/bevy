//! Device tests for the sample counts of subpasses and their pipelines.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as Parts;
use ash::vk::SampleCountFlags as Samples;

use super::{
    AttachmentDesc, AttachmentReference, RenderPass, RenderPassDesc, RenderPassError, SubpassDesc,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::TriangleScene;
use crate::pipeline::{GraphicsPipelineDesc, GraphicsState, Pipeline, Subpass};
use crate::test_fixture::assert_refused;
use crate::test_support::{test_device, test_device_offering, TestDevice};

const COLOR: vk::Format = vk::Format::R8G8B8A8_UNORM;
const DEPTH: vk::Format = vk::Format::D32_SFLOAT;
const LAYOUT: vk::ImageLayout = vk::ImageLayout::GENERAL;

const MISMATCHED: RenderPassError =
    RenderPassError::Invalid("a subpass pipeline has its attachments' sample count");

/// A pass with one subpass, drawing into a color and a depth attachment
/// with these sample counts.
fn color_and_depth(
    test: &TestDevice,
    color: Samples,
    depth: Samples,
) -> Result<Arc<RenderPass>, VulkanError> {
    let attachments = [(COLOR, color), (DEPTH, depth)].map(|(format, samples)| AttachmentDesc {
        samples,
        ..AttachmentDesc::new(format, LAYOUT)
    });
    let colors = [AttachmentReference::new(0, LAYOUT)];
    let subpass = SubpassDesc {
        depth_stencil: Some(AttachmentReference::new(1, LAYOUT)),
        ..SubpassDesc::colors(&colors)
    };
    let desc = RenderPassDesc {
        name: "color and depth",
        attachments: &attachments,
        subpasses: &[subpass],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    RenderPass::new(&test.device, &desc)
}

/// The triangle's pipeline for `render_pass`, rasterizing `samples`.
fn pipeline(
    test: &TestDevice,
    render_pass: &Arc<RenderPass>,
    samples: Samples,
) -> Result<Arc<Pipeline>, VulkanError> {
    let subpass = Some(Subpass {
        render_pass,
        index: 0,
    });
    TriangleScene::new(test).with_desc(
        test,
        |state| {
            state.multisample.samples = samples;
            state.depth_stencil.depth_compare = Some(vk::CompareOp::ALWAYS);
        },
        |desc| test_pipelines::graphics(&GraphicsPipelineDesc { subpass, ..*desc }),
    )
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn subpasses_and_their_pipelines_have_one_sample_count() {
    let Some(test) = test_device("subpasses_and_their_pipelines_have_one_sample_count") else {
        return;
    };
    let (one, four) = (Samples::TYPE_1, Samples::TYPE_4);
    assert_refused(
        color_and_depth(&test, one, four),
        RenderPassError::Invalid("a subpass's color and depth attachments have one sample count"),
    );
    let single = color_and_depth(&test, one, one).unwrap();
    assert_refused(pipeline(&test, &single, four), MISMATCHED);
    drop(pipeline(&test, &single, one).unwrap());
    let multiple = color_and_depth(&test, four, four).unwrap();
    drop(pipeline(&test, &multiple, four).unwrap());
    drop((single, multiple));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn mixed_samples_need_no_more_colors_than_depths() {
    let request = DeviceRequest {
        extensions: vec![ash::nv::framebuffer_mixed_samples::NAME],
        ..DeviceRequest::default()
    };
    let name = "mixed_samples_need_no_more_colors_than_depths";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let (one, four) = (Samples::TYPE_1, Samples::TYPE_4);
    assert_refused(
        color_and_depth(&test, four, one),
        RenderPassError::Invalid("mixed samples need as many depth samples as color, or more"),
    );
    let mixed = color_and_depth(&test, one, four).unwrap();
    drop(pipeline(&test, &mixed, four).unwrap());
    assert_refused(
        pipeline(&test, &mixed, one),
        RenderPassError::Invalid("a pipeline that tests depth or stencil has their sample count"),
    );
    drop(mixed);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_mix_only_sample_counts_the_device_lists() {
    let name = "pipelines_mix_only_sample_counts_the_device_lists";
    let mut request = DeviceRequest {
        extensions: vec![
            ash::nv::framebuffer_mixed_samples::NAME,
            ash::nv::coverage_reduction_mode::NAME,
        ],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceCoverageReductionModeFeaturesNV| {
            f.coverage_reduction_mode(true)
        });
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let (one, four) = (Samples::TYPE_1, Samples::TYPE_4);
    let mixed = color_and_depth(&test, one, four).unwrap();
    drop(pipeline(&test, &mixed, four).unwrap());
    let draw_once = |state: &mut GraphicsState<'_>| state.multisample.samples = one;
    let subpass = Some(Subpass {
        render_pass: &mixed,
        index: 0,
    });
    let fewer = TriangleScene::new(&test).with_desc(&test, draw_once, |desc| {
        test_pipelines::graphics(&GraphicsPipelineDesc { subpass, ..*desc })
    });
    assert_refused(
        fewer,
        RenderPassError::Invalid("the device doesn't list this mix of sample counts"),
    );
    drop(mixed);
    test.finish();
}

/// What `build` makes from the triangle's description for `render_pass`,
/// rasterizing four samples, with `dynamic_states` left to recording.
fn four_samples<T>(
    test: &TestDevice,
    render_pass: &Arc<RenderPass>,
    dynamic_states: &'static [vk::DynamicState],
    build: impl FnOnce(&GraphicsPipelineDesc<'_>) -> Result<T, VulkanError>,
) -> Result<T, VulkanError> {
    let subpass = Some(Subpass {
        render_pass,
        index: 0,
    });
    TriangleScene::new(test).with_desc(
        test,
        |state| {
            state.multisample.samples = Samples::TYPE_4;
            state.dynamic_states = dynamic_states;
        },
        |desc| build(&GraphicsPipelineDesc { subpass, ..*desc }),
    )
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn dynamic_sample_counts_are_left_to_recording() {
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::extended_dynamic_state3::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT| {
            f.extended_dynamic_state3_rasterization_samples(true)
        });
    let name = "dynamic_sample_counts_are_left_to_recording";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let single = color_and_depth(&test, Samples::TYPE_1, Samples::TYPE_1).unwrap();
    assert_refused(
        four_samples(&test, &single, &[], test_pipelines::graphics),
        MISMATCHED,
    );
    let dynamic = &[vk::DynamicState::RASTERIZATION_SAMPLES_EXT];
    drop(four_samples(&test, &single, dynamic, test_pipelines::graphics).unwrap());
    drop(single);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn libraries_without_fragment_output_have_no_sample_count() {
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::graphics_pipeline_library::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT| {
            f.graphics_pipeline_library(true)
        });
    let name = "libraries_without_fragment_output_have_no_sample_count";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let single = color_and_depth(&test, Samples::TYPE_1, Samples::TYPE_1).unwrap();
    let library = |parts| {
        four_samples(&test, &single, &[], |desc| {
            test_pipelines::library(desc, parts)
        })
    };
    assert_refused(library(Parts::FRAGMENT_OUTPUT_INTERFACE), MISMATCHED);
    drop(library(Parts::PRE_RASTERIZATION_SHADERS).unwrap());
    drop(single);
    test.finish();
}
