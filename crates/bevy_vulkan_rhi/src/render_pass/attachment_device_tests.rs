//! Device tests for attachments the device doesn't support: formats,
//! sample counts, and layouts whose feature is off.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::ImageLayout as Layout;
use ash::vk::SampleCountFlags as Samples;

use super::{RenderPass, RenderPassDesc, RenderPassError, SubpassDesc};
use crate::device::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::test_support::{test_device, test_device_offering};

const COLOR: vk::Format = vk::Format::R8G8B8A8_UNORM;
const DEPTH: vk::Format = vk::Format::D16_UNORM;

fn attachment(
    format: vk::Format,
    samples: Samples,
    last: Layout,
) -> vk::AttachmentDescription2<'static> {
    vk::AttachmentDescription2::default()
        .format(format)
        .samples(samples)
        .load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .initial_layout(Layout::UNDEFINED)
        .final_layout(last)
}

/// A pass over `attachment`, which its subpass reads in `read`.
fn make(
    device: &Arc<DeviceShared>,
    attachment: vk::AttachmentDescription2<'_>,
    read: Layout,
) -> Result<Arc<RenderPass>, VulkanError> {
    let inputs = [vk::AttachmentReference2::default()
        .attachment(0)
        .layout(read)
        .aspect_mask(crate::image::aspects(attachment.format))];
    let subpass = SubpassDesc {
        inputs: &inputs,
        ..SubpassDesc::default()
    };
    let desc = RenderPassDesc {
        name: "attachment support",
        attachments: &[attachment],
        subpasses: &[subpass],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    RenderPass::new(device, &desc)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_attachments_the_device_does_not_support() {
    let Some(test) = test_device("refuses_attachments_the_device_does_not_support") else {
        return;
    };
    let one = Samples::TYPE_1;
    let general = Layout::GENERAL;
    let samples = RenderPassError::Invalid("an attachment has one sample count its format allows");
    let format = RenderPassError::Invalid(
        "an attachment's format is UNDEFINED without externalFormatResolve",
    );
    let separate = RenderPassError::FeatureNotEnabled("separateDepthStencilLayouts");
    let feedback = RenderPassError::FeatureNotEnabled("attachmentFeedbackLoopLayout");
    let local_read = RenderPassError::FeatureNotEnabled("dynamicRenderingLocalRead");
    let feedback_loop = Layout::ATTACHMENT_FEEDBACK_LOOP_OPTIMAL_EXT;
    let depth_only = Layout::DEPTH_READ_ONLY_OPTIMAL;
    let local = Layout::RENDERING_LOCAL_READ_KHR;
    let cases = [
        (vk::Format::UNDEFINED, one, general, general, format),
        (COLOR, Samples::TYPE_64, general, general, samples),
        (COLOR, one | Samples::TYPE_4, general, general, samples),
        (DEPTH, one, depth_only, general, separate),
        (DEPTH, one, general, depth_only, separate),
        (COLOR, one, feedback_loop, general, feedback),
        (COLOR, one, general, feedback_loop, feedback),
        (COLOR, one, local, general, local_read),
        (COLOR, one, general, local, local_read),
    ];
    for (index, (format, samples, last, read, expected)) in cases.into_iter().enumerate() {
        let made = make(&test.device, attachment(format, samples, last), read);
        assert!(
            matches!(&made, Err(VulkanError::RenderPass(error)) if *error == expected),
            "case {index}: {made:?}"
        );
    }
    make(&test.device, attachment(COLOR, one, general), general).unwrap();
    make(
        &test.device,
        attachment(COLOR, Samples::TYPE_4, general),
        general,
    )
    .unwrap();
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn attachments_use_depth_layouts_the_device_has_on() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.separate_depth_stencil_layouts(true));
    let name = "attachments_use_depth_layouts_the_device_has_on";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let depth_only = Layout::DEPTH_READ_ONLY_OPTIMAL;
    let depth = attachment(DEPTH, Samples::TYPE_1, depth_only);
    make(&test.device, depth, depth_only).unwrap();
    test.finish();
}
