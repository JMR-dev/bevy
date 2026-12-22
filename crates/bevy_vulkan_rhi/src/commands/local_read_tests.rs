//! Device tests for local reads: commands only dynamic rendering takes, and
//! only from the list that began it.

use ash::vk;

use super::{CommandError, CommandPool, CommandRecorder, InputAttachmentIndices, SecondaryUsage};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::triangle_scene::{area, TriangleScene, SIZE};
use crate::render_pass::{Framebuffer, RenderPass, RenderPassDesc, SubpassDesc};
use crate::test_fixture::Fixture;
use crate::test_support::{test_device_offering, TestDevice};

/// A device with `dynamicRenderingLocalRead` on.
fn local_read_device(name: &'static str) -> Option<TestDevice> {
    let mut request = DeviceRequest {
        extensions: vec![ash::khr::dynamic_rendering_local_read::NAME],
        ..DeviceRequest::default()
    };
    request.features.enable(
        |f: vk::PhysicalDeviceDynamicRenderingLocalReadFeaturesKHR| {
            f.dynamic_rendering_local_read(true)
        },
    );
    test_device_offering(name, &request)
}

/// Asserts both mappings of `colors` color attachments are refused, for
/// `reason`.
fn assert_mappings_refused(recorder: &mut CommandRecorder<'_>, colors: &[u32], reason: &str) {
    let indices = InputAttachmentIndices {
        colors,
        ..InputAttachmentIndices::default()
    };
    for refused in [
        recorder.set_rendering_attachment_locations(colors),
        recorder.set_rendering_input_attachment_indices(&indices),
    ] {
        assert!(
            matches!(
                refused,
                Err(VulkanError::Command(CommandError::Invalid(why))) if why == reason
            ),
            "{refused:?}"
        );
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn local_read_mappings_name_each_color_attachment() {
    let Some(test) = local_read_device("local_read_mappings_name_each_color_attachment") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let scene = TriangleScene::new(&test);
    let mut pool = CommandPool::new(&fixture.timeline, "mappings").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh.
    unsafe { scene.begin(&mut recorder) };
    for colors in [&[][..], &[0, 1]] {
        assert_mappings_refused(
            &mut recorder,
            colors,
            "local read mappings have one entry per color attachment",
        );
    }
    recorder.set_rendering_attachment_locations(&[0]).unwrap();
    // SAFETY: rendering began above.
    unsafe { recorder.end_rendering() };
    drop(recorder.finish().unwrap());
    drop((pool, scene, fixture));
    test.finish();
}

const OTHER_RENDERING: &str =
    "local read mappings are set in dynamic rendering that this list began";

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_render_pass_takes_no_local_read_mappings() {
    let Some(test) = local_read_device("a_render_pass_takes_no_local_read_mappings") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let desc = RenderPassDesc {
        name: "empty",
        attachments: &[],
        subpasses: &[SubpassDesc::default()],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    let render_pass = RenderPass::new(&test.device, &desc).unwrap();
    let extent = vk::Extent2D {
        width: SIZE,
        height: SIZE,
    };
    let framebuffer = Framebuffer::new(&render_pass, "empty", &[], extent, 1).unwrap();
    let mut pool = CommandPool::new(&fixture.timeline, "mappings").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: there are no attachments to order.
    unsafe { recorder.begin_render_pass(&framebuffer, area(), &[]) }.unwrap();
    assert_mappings_refused(&mut recorder, &[], OTHER_RENDERING);
    // SAFETY: nothing begun inside the pass is active.
    unsafe { recorder.end_render_pass() }.unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, framebuffer, render_pass, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_list_that_inherits_rendering_takes_no_local_read_mappings() {
    let name = "a_list_that_inherits_rendering_takes_no_local_read_mappings";
    let Some(test) = local_read_device(name) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let mut pool = CommandPool::new(&fixture.timeline, "mappings").unwrap();
    let usage = SecondaryUsage::InsideRendering {
        color_formats: &[vk::Format::R8G8B8A8_UNORM],
        depth_format: vk::Format::UNDEFINED,
        stencil_format: vk::Format::UNDEFINED,
        samples: vk::SampleCountFlags::TYPE_1,
    };
    let mut recorder = pool.begin_secondary(&usage).unwrap();
    assert_mappings_refused(&mut recorder, &[0], OTHER_RENDERING);
    drop(recorder.finish().unwrap());
    drop((pool, fixture));
    test.finish();
}
