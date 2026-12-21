//! Unit tests for render pass descriptions, subpass progress and the
//! targets a subpass's pipelines must match.

use ash::vk;

use super::rules::{
    check_framebuffer, check_render_pass, check_subpass_target, clears_needed, FramebufferLimits,
    RenderPassError, RenderPassLimits, SubpassProgress,
};
use super::{RenderPassDesc, SubpassDesc};

const COLOR_LAYOUT: vk::ImageLayout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;

fn attachment() -> vk::AttachmentDescription2<'static> {
    vk::AttachmentDescription2::default()
        .format(vk::Format::R8G8B8A8_UNORM)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
}

fn reference(index: u32) -> vk::AttachmentReference2<'static> {
    vk::AttachmentReference2::default()
        .attachment(index)
        .layout(COLOR_LAYOUT)
        .aspect_mask(vk::ImageAspectFlags::COLOR)
}

fn limits() -> RenderPassLimits {
    RenderPassLimits {
        max_color_attachments: 8,
        multiview: false,
    }
}

fn desc<'a>(
    attachments: &'a [vk::AttachmentDescription2<'a>],
    subpasses: &'a [SubpassDesc<'a>],
) -> RenderPassDesc<'a> {
    RenderPassDesc {
        name: "test",
        attachments,
        subpasses,
        dependencies: &[],
        correlated_view_masks: &[],
    }
}

fn invalid(result: Result<(), RenderPassError>) -> bool {
    matches!(result, Err(RenderPassError::Invalid(_)))
}

#[test]
fn a_subpass_drawing_into_one_attachment_passes() {
    let attachments = [attachment()];
    let colors = [reference(0)];
    let subpasses = [SubpassDesc::colors(&colors)];
    assert_eq!(
        check_render_pass(&desc(&attachments, &subpasses), &limits()),
        Ok(())
    );
}

#[test]
fn references_name_attachments_in_usable_layouts() {
    let attachments = [attachment()];
    let past_the_end = [reference(1)];
    let undefined = [reference(0).layout(vk::ImageLayout::UNDEFINED)];
    let unused = [reference(vk::ATTACHMENT_UNUSED)];
    for colors in [&past_the_end[..], &undefined[..]] {
        let subpasses = [SubpassDesc::colors(colors)];
        assert!(invalid(check_render_pass(
            &desc(&attachments, &subpasses),
            &limits()
        )));
    }
    let subpasses = [SubpassDesc::colors(&unused)];
    assert_eq!(
        check_render_pass(&desc(&attachments, &subpasses), &limits()),
        Ok(())
    );
    assert!(invalid(check_render_pass(
        &desc(&attachments, &[]),
        &limits()
    )));
}

#[test]
fn resolves_match_colors_and_preserves_name_attachments() {
    let attachments = [attachment(), attachment()];
    let colors = [reference(0)];
    let two_resolves = [reference(1), reference(1)];
    let subpasses = [SubpassDesc {
        resolves: &two_resolves,
        ..SubpassDesc::colors(&colors)
    }];
    assert!(invalid(check_render_pass(
        &desc(&attachments, &subpasses),
        &limits()
    )));
    let subpasses = [SubpassDesc {
        preserve: &[vk::ATTACHMENT_UNUSED],
        ..SubpassDesc::colors(&colors)
    }];
    assert!(invalid(check_render_pass(
        &desc(&attachments, &subpasses),
        &limits()
    )));
}

#[test]
fn dependencies_name_subpasses_in_order() {
    let attachments = [attachment()];
    let colors = [reference(0)];
    let subpasses = [SubpassDesc::colors(&colors), SubpassDesc::colors(&colors)];
    let dependency = |src, dst| {
        vk::SubpassDependency2::default()
            .src_subpass(src)
            .dst_subpass(dst)
    };
    let fine = [
        dependency(vk::SUBPASS_EXTERNAL, 0),
        dependency(0, 1),
        dependency(1, vk::SUBPASS_EXTERNAL),
    ];
    let mut checked = desc(&attachments, &subpasses);
    checked.dependencies = &fine;
    assert_eq!(check_render_pass(&checked, &limits()), Ok(()));
    let wrongs = [
        [dependency(1, 0)],
        [dependency(0, 2)],
        [dependency(vk::SUBPASS_EXTERNAL, vk::SUBPASS_EXTERNAL)],
    ];
    for wrong in &wrongs {
        let mut checked = desc(&attachments, &subpasses);
        checked.dependencies = wrong;
        assert!(invalid(check_render_pass(&checked, &limits())));
    }
}

#[test]
fn view_masks_are_all_set_or_all_clear_and_need_multiview() {
    let attachments = [attachment()];
    let colors = [reference(0)];
    let viewed = SubpassDesc {
        view_mask: 0b11,
        ..SubpassDesc::colors(&colors)
    };
    let subpasses = [viewed];
    assert_eq!(
        check_render_pass(&desc(&attachments, &subpasses), &limits()),
        Err(RenderPassError::FeatureNotEnabled("multiview"))
    );
    let multiview = RenderPassLimits {
        multiview: true,
        ..limits()
    };
    assert_eq!(
        check_render_pass(&desc(&attachments, &subpasses), &multiview),
        Ok(())
    );
    let mixed = [viewed, SubpassDesc::colors(&colors)];
    assert!(invalid(check_render_pass(
        &desc(&attachments, &mixed),
        &multiview
    )));
    let unviewed = [SubpassDesc::colors(&colors)];
    let mut correlated = desc(&attachments, &unviewed);
    correlated.correlated_view_masks = &[0b11];
    assert!(invalid(check_render_pass(&correlated, &multiview)));
}

#[test]
fn color_attachments_stay_within_the_limit() {
    let attachments = [attachment()];
    let colors = [reference(0); 9];
    let subpasses = [SubpassDesc::colors(&colors)];
    assert_eq!(
        check_render_pass(&desc(&attachments, &subpasses), &limits()),
        Err(RenderPassError::Limit {
            what: "maxColorAttachments",
            value: 9,
            max: 8,
        })
    );
}

#[test]
fn subpasses_advance_one_at_a_time_and_end_on_the_last() {
    let mut progress = SubpassProgress::new(2);
    assert!(invalid(progress.check_last()));
    assert_eq!(progress.advance(), Ok(()));
    assert_eq!(progress.check_last(), Ok(()));
    assert!(invalid(progress.advance()));
}

#[test]
fn a_subpass_pipeline_blends_each_of_its_colors() {
    assert_eq!(check_subpass_target(&[1, 2], 1, 2, 0), Ok(()));
    assert!(invalid(check_subpass_target(&[1, 2], 2, 1, 0)));
    assert!(invalid(check_subpass_target(&[1, 2], 0, 2, 0)));
    assert!(invalid(check_subpass_target(&[1], 0, 1, 0b1)));
}

#[test]
fn framebuffers_give_one_view_per_attachment_within_the_limits() {
    let limits = FramebufferLimits {
        max_width: 4096,
        max_height: 4096,
        max_layers: 256,
    };
    let extent = |width, height| vk::Extent2D { width, height };
    assert_eq!(check_framebuffer(1, 1, extent(64, 64), 1, &limits), Ok(()));
    assert!(invalid(check_framebuffer(1, 2, extent(64, 64), 1, &limits)));
    assert!(invalid(check_framebuffer(1, 1, extent(0, 64), 1, &limits)));
    assert!(invalid(check_framebuffer(1, 1, extent(64, 64), 0, &limits)));
    assert_eq!(
        check_framebuffer(1, 1, extent(4097, 64), 1, &limits),
        Err(RenderPassError::Limit {
            what: "maxFramebufferWidth",
            value: 4097,
            max: 4096,
        })
    );
    assert_eq!(
        check_framebuffer(1, 1, extent(64, 64), 257, &limits),
        Err(RenderPassError::Limit {
            what: "maxFramebufferLayers",
            value: 257,
            max: 256,
        })
    );
}

#[test]
fn clear_values_reach_the_last_cleared_attachment() {
    let loaded = attachment().load_op(vk::AttachmentLoadOp::LOAD);
    let ignored = attachment().load_op(vk::AttachmentLoadOp::DONT_CARE);
    let stencil_cleared = ignored.stencil_load_op(vk::AttachmentLoadOp::CLEAR);
    assert_eq!(clears_needed(&[loaded, attachment(), ignored]), 2);
    assert_eq!(clears_needed(&[stencil_cleared, loaded]), 1);
    assert_eq!(clears_needed(&[loaded, ignored]), 0);
}
