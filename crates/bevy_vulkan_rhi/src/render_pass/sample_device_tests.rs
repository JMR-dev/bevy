//! Device tests for the sample counts of subpasses and their pipelines.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::SampleCountFlags as Samples;

use super::{
    AttachmentDesc, AttachmentReference, RenderPass, RenderPassDesc, RenderPassError, SubpassDesc,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::TriangleScene;
use crate::pipeline::{GraphicsPipelineDesc, Pipeline, Subpass};
use crate::test_fixture::assert_refused;
use crate::test_support::{test_device, test_device_offering, TestDevice};

const COLOR: vk::Format = vk::Format::R8G8B8A8_UNORM;
const DEPTH: vk::Format = vk::Format::D32_SFLOAT;
const LAYOUT: vk::ImageLayout = vk::ImageLayout::GENERAL;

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
    assert_refused(
        pipeline(&test, &single, four),
        RenderPassError::Invalid("a subpass pipeline has its attachments' sample count"),
    );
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
