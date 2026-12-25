//! Device tests for attachments the device doesn't support: formats,
//! sample counts, and layouts whose feature is off.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::ImageLayout as Layout;
use ash::vk::SampleCountFlags as Samples;

use super::{
    AttachmentDesc, AttachmentReference, RenderPass, RenderPassDesc, RenderPassError, SubpassDesc,
};
use crate::device::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::test_support::{test_device, test_device_offering};

const COLOR: vk::Format = vk::Format::R8G8B8A8_UNORM;
const DEPTH: vk::Format = vk::Format::D16_UNORM;

fn attachment(format: vk::Format, samples: Samples, last: Layout) -> AttachmentDesc {
    AttachmentDesc {
        samples,
        ..AttachmentDesc::new(format, last)
    }
}

/// A pass over `attachment`, which its subpass reads in `read`.
fn make(
    device: &Arc<DeviceShared>,
    attachment: AttachmentDesc,
    read: Layout,
) -> Result<Arc<RenderPass>, VulkanError> {
    let inputs = [AttachmentReference {
        aspects: crate::image::aspects(attachment.format),
        ..AttachmentReference::new(0, read)
    }];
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
    let format = RenderPassError::Invalid("an attachment has a format");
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

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn stencils_take_layouts_of_their_own() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.separate_depth_stencil_layouts(true));
    let Some(test) = test_device_offering("stencils_take_layouts_of_their_own", &request) else {
        return;
    };
    let read = Layout::STENCIL_READ_ONLY_OPTIMAL;
    let depth = Layout::DEPTH_ATTACHMENT_OPTIMAL;
    let apart = AttachmentDesc {
        // With `UNDEFINED`, validation layer 1.4.363 overlooks the stencil's own
        // initial layout and reports it as missing.
        initial_layout: depth,
        stencil_load_op: vk::AttachmentLoadOp::LOAD,
        stencil_layouts: Some((read, read)),
        ..AttachmentDesc::new(vk::Format::D32_SFLOAT_S8_UINT, depth)
    };
    let used = AttachmentReference {
        stencil_layout: Some(read),
        ..AttachmentReference::new(0, depth)
    };
    let together = AttachmentReference::new(0, Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL);
    let subpasses = [used, together, used].map(|reference| SubpassDesc {
        depth_stencil: Some(reference),
        ..SubpassDesc::default()
    });
    let desc = RenderPassDesc {
        name: "stencil apart",
        attachments: &[apart],
        subpasses: &subpasses,
        dependencies: &[],
        correlated_view_masks: &[],
    };
    RenderPass::new(&test.device, &desc).unwrap();
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_subpass_reads_as_many_inputs_as_a_shader_can() {
    let Some(test) = test_device("a_subpass_reads_as_many_inputs_as_a_shader_can") else {
        return;
    };
    let max = test
        .device
        .limits()
        .max_per_stage_descriptor_input_attachments;
    let inputs = vec![AttachmentReference::UNUSED; max as usize + 1];
    let desc = RenderPassDesc {
        name: "too many inputs",
        attachments: &[],
        subpasses: &[SubpassDesc {
            inputs: &inputs,
            ..SubpassDesc::default()
        }],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    let expected = RenderPassError::Limit {
        what: "maxPerStageDescriptorInputAttachments",
        value: max + 1,
        max,
    };
    let made = RenderPass::new(&test.device, &desc);
    assert!(
        matches!(&made, Err(VulkanError::RenderPass(error)) if *error == expected),
        "{made:?}"
    );
    test.finish();
}
