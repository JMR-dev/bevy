//! Device tests for what a subpass allows of its pipelines.

use alloc::sync::Arc;

use ash::vk;

use super::{AttachmentDesc, AttachmentReference, RenderPass, RenderPassDesc, SubpassDesc};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::{TriangleScene, VERTEX};
use crate::pipeline::{
    Blend, BlendComponent, ColorTarget, GraphicsPipelineDesc, GraphicsState, Pipeline,
    PipelineError, ShaderStage, Subpass, Tessellation,
};
use crate::test_fixture::assert_refused;
use crate::test_support::{test_device, test_device_offering, TestDevice};

const CONTROL: &[u8] = include_bytes!("../test_shaders/passthrough.tesc.spv");
const EVALUATION: &[u8] = include_bytes!("../test_shaders/passthrough.tese.spv");

const COLOR: vk::Format = vk::Format::R8G8B8A8_UNORM;

const ADD: BlendComponent = BlendComponent {
    src: vk::BlendFactor::ONE,
    dst: vk::BlendFactor::ONE,
    op: vk::BlendOp::ADD,
};
/// One color added to what the attachment holds. A subpass pipeline takes
/// the format from the subpass, not from here.
const ADDED: &[ColorTarget] = &[ColorTarget {
    format: COLOR,
    blend: Some(Blend {
        color: ADD,
        alpha: ADD,
    }),
    write_mask: vk::ColorComponentFlags::RGBA,
}];

/// A pass with one subpass, which draws the views of `view_mask` into one
/// color attachment of `format`.
fn one_subpass(test: &TestDevice, format: vk::Format, view_mask: u32) -> Arc<RenderPass> {
    let general = vk::ImageLayout::GENERAL;
    let colors = [AttachmentReference::new(0, general)];
    let subpass = SubpassDesc {
        view_mask,
        ..SubpassDesc::colors(&colors)
    };
    let desc = RenderPassDesc {
        name: "one subpass",
        attachments: &[AttachmentDesc::new(format, general)],
        subpasses: &[subpass],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    RenderPass::new(&test.device, &desc).unwrap()
}

/// Asks for multiview and tessellation, but not both in one pipeline.
fn tessellating() -> DeviceRequest {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    request
        .features
        .enable_core(|f| f.tessellation_shader(true));
    request
}

/// The triangle as a tessellated patch, drawn in `render_pass`.
fn tessellated(
    test: &TestDevice,
    render_pass: &Arc<RenderPass>,
) -> Result<Arc<Pipeline>, VulkanError> {
    let control = test_module(&test.device, "control", CONTROL);
    let evaluation = test_module(&test.device, "evaluation", EVALUATION);
    let extra = [
        ShaderStage::new(vk::ShaderStageFlags::TESSELLATION_CONTROL, &control),
        ShaderStage::new(vk::ShaderStageFlags::TESSELLATION_EVALUATION, &evaluation),
    ];
    let tessellate = |state: &mut GraphicsState<'_>| {
        state.tessellation = Some(Tessellation::new(3));
        state.primitive.topology = vk::PrimitiveTopology::PATCH_LIST;
    };
    let subpass = Some(Subpass {
        render_pass,
        index: 0,
    });
    TriangleScene::new(test).with_stages_desc(test, VERTEX, &extra, tessellate, |desc| {
        test_pipelines::graphics(&GraphicsPipelineDesc { subpass, ..*desc })
    })
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn multiview_subpasses_need_the_features_of_their_stages() {
    let name = "multiview_subpasses_need_the_features_of_their_stages";
    let Some(test) = test_device_offering(name, &tessellating()) else {
        return;
    };
    let (viewed, flat) = (
        one_subpass(&test, COLOR, 0b11),
        one_subpass(&test, COLOR, 0),
    );
    assert_refused(
        tessellated(&test, &viewed),
        PipelineError::FeatureNotEnabled("multiviewTessellationShader"),
    );
    drop(tessellated(&test, &flat).unwrap());
    drop((viewed, flat));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn multiview_subpasses_tessellate_with_the_feature_on() {
    let mut request = tessellating();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview_tessellation_shader(true));
    let name = "multiview_subpasses_tessellate_with_the_feature_on";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let viewed = one_subpass(&test, COLOR, 0b11);
    drop(tessellated(&test, &viewed).unwrap());
    drop(viewed);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn subpass_pipelines_blend_into_formats_that_can() {
    let Some(test) = test_device("subpass_pipelines_blend_into_formats_that_can") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let blended = |format| {
        let render_pass = one_subpass(&test, format, 0);
        let subpass = Some(Subpass {
            render_pass: &render_pass,
            index: 0,
        });
        scene.with_desc(
            &test,
            |state| state.targets.colors = ADDED,
            |desc| test_pipelines::graphics(&GraphicsPipelineDesc { subpass, ..*desc }),
        )
    };
    drop(blended(COLOR).unwrap());
    assert_refused(
        blended(vk::Format::R32G32B32A32_UINT),
        PipelineError::Invalid("a color target's format can't be blended"),
    );
    drop(scene);
    test.finish();
}
