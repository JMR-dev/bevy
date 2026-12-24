//! Unit tests for render pass descriptions, subpass progress and the
//! targets a subpass's pipelines must match.

use ash::vk;

use super::rules::{
    check_render_pass, check_subpass_target, clears_needed, layers_viewed, RenderPassError,
    RenderPassLimits, SubpassProgress, SubpassTargets,
};
use super::sample_rules::{SampleMixing, SubpassSamples};
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, SubpassDesc};

const COLOR_LAYOUT: vk::ImageLayout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;

fn attachment() -> AttachmentDesc {
    AttachmentDesc {
        load_op: vk::AttachmentLoadOp::CLEAR,
        ..AttachmentDesc::new(
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
        )
    }
}

fn reference(index: u32) -> AttachmentReference {
    AttachmentReference::new(index, COLOR_LAYOUT)
}

pub(super) fn limits() -> RenderPassLimits {
    RenderPassLimits {
        max_color_attachments: 8,
        max_input_attachments: 4,
        multiview: false,
        max_views: 6,
        mixing: SampleMixing::None,
        mixed_colors: false,
    }
}

pub(super) fn desc<'a>(
    attachments: &'a [AttachmentDesc],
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
fn attachments_left_undefined_are_refused() {
    let attachments = [AttachmentDesc::new(
        vk::Format::R8G8B8A8_UNORM,
        vk::ImageLayout::UNDEFINED,
    )];
    let colors = [reference(0)];
    let subpasses = [SubpassDesc::colors(&colors)];
    assert_eq!(
        check_render_pass(&desc(&attachments, &subpasses), &limits()),
        Err(RenderPassError::Invalid(
            "an attachment can't end UNDEFINED or PREINITIALIZED"
        ))
    );
}

#[test]
fn references_name_attachments_in_usable_layouts() {
    let attachments = [attachment()];
    let past_the_end = [reference(1)];
    let undefined = [AttachmentReference::new(0, vk::ImageLayout::UNDEFINED)];
    let unused = [AttachmentReference::UNUSED];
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
fn input_attachments_are_read_through_aspects_they_have() {
    use ash::vk::ImageAspectFlags as Aspects;
    let general = vk::ImageLayout::GENERAL;
    let formats = [
        vk::Format::R8G8B8A8_UNORM,
        vk::Format::D32_SFLOAT_S8_UINT,
        vk::Format::G8_B8R8_2PLANE_420_UNORM,
    ];
    let attachments = formats.map(|format| AttachmentDesc::new(format, general));
    let check = |attachment, aspects| {
        let inputs = [AttachmentReference {
            aspects,
            ..AttachmentReference::new(attachment, general)
        }];
        let subpasses = [SubpassDesc {
            inputs: &inputs,
            ..SubpassDesc::default()
        }];
        check_render_pass(&desc(&attachments, &subpasses), &limits())
    };
    let (color, depth, stencil) = (Aspects::COLOR, Aspects::DEPTH, Aspects::STENCIL);
    let read = [
        (0, color),
        (1, depth),
        (1, stencil),
        (1, depth | stencil),
        (2, Aspects::PLANE_1),
        (vk::ATTACHMENT_UNUSED, Aspects::empty()),
    ];
    for (attachment, aspects) in read {
        assert_eq!(
            check(attachment, aspects),
            Ok(()),
            "{attachment} {aspects:?}"
        );
    }
    let unread = [
        (0, Aspects::empty()),
        (0, depth),
        (0, color | depth),
        (0, Aspects::METADATA),
        (1, color),
        (2, Aspects::PLANE_2),
    ];
    for (attachment, aspects) in unread {
        assert_eq!(
            check(attachment, aspects),
            Err(RenderPassError::Invalid(
                "an input attachment is read through aspects its format has"
            )),
            "{attachment} {aspects:?}"
        );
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
fn correlated_views_are_in_one_mask() {
    let multiview = RenderPassLimits {
        multiview: true,
        ..limits()
    };
    let check = |correlated_view_masks| {
        let subpasses = [SubpassDesc {
            view_mask: 0b1111,
            ..SubpassDesc::default()
        }];
        let desc = RenderPassDesc {
            correlated_view_masks,
            ..desc(&[], &subpasses)
        };
        check_render_pass(&desc, &multiview)
    };
    assert_eq!(check(&[0b0011, 0b1100]), Ok(()));
    let refusal = Err(RenderPassError::Invalid(
        "correlated view masks don't share views",
    ));
    assert_eq!(check(&[0b0011, 0b0110]), refusal);
    assert_eq!(check(&[0b0001, 0b0010, 0b0001]), refusal);
}

#[test]
fn view_masks_stay_within_the_view_count() {
    let multiview = RenderPassLimits {
        multiview: true,
        ..limits()
    };
    let check = |masks: [u32; 2]| {
        let subpasses = masks.map(|view_mask| SubpassDesc {
            view_mask,
            ..SubpassDesc::default()
        });
        check_render_pass(&desc(&[], &subpasses), &multiview)
    };
    assert_eq!(check([1, 1 << 5]), Ok(()));
    let over = |value| {
        Err(RenderPassError::Limit {
            what: "maxMultiviewViewCount",
            value,
            max: 6,
        })
    };
    assert_eq!(check([1, 1 << 6]), over(7));
    assert_eq!(check([1 << 31, 1]), over(32));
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
fn input_attachments_stay_within_the_limit() {
    let check = |inputs: &[AttachmentReference]| {
        let subpass = SubpassDesc {
            inputs,
            ..SubpassDesc::default()
        };
        check_render_pass(&desc(&[], &[subpass]), &limits())
    };
    // Unused ones count, too.
    assert_eq!(check(&[AttachmentReference::UNUSED; 4]), Ok(()));
    assert_eq!(
        check(&[AttachmentReference::UNUSED; 5]),
        Err(RenderPassError::Limit {
            what: "maxPerStageDescriptorInputAttachments",
            value: 5,
            max: 4,
        })
    );
}

#[test]
fn subpasses_advance_one_at_a_time_and_end_on_the_last() {
    let mut progress = SubpassProgress::new(vec![2, 1]);
    assert_eq!(progress.views(), 2);
    assert!(invalid(progress.check_last()));
    assert_eq!(progress.advance(), Ok(()));
    assert_eq!(progress.views(), 1);
    assert_eq!(progress.check_last(), Ok(()));
    assert!(invalid(progress.advance()));
}

#[test]
fn a_subpass_pipeline_blends_each_of_its_colors() {
    let targets = [1, 2].map(|colors| SubpassTargets {
        color_formats: vec![vk::Format::R8G8B8A8_UNORM; colors],
        samples: SubpassSamples {
            color: Some(vk::SampleCountFlags::TYPE_1),
            depth_stencil: None,
        },
        view_mask: 0,
    });
    let check =
        |subpass, blended, view_mask| check_subpass_target(&targets, subpass, blended, view_mask);
    assert_eq!(check(1, 2, 0), Ok(&targets[1]));
    assert!(invalid(check(2, 1, 0).map(drop)));
    assert!(invalid(check(0, 2, 0).map(drop)));
    assert!(invalid(check(0, 1, 0b1).map(drop)));
}

#[test]
fn view_masks_reach_their_highest_view() {
    let subpass = |view_mask| SubpassDesc {
        view_mask,
        ..SubpassDesc::colors(&[])
    };
    assert_eq!(layers_viewed(&[subpass(0)]), 0);
    assert_eq!(layers_viewed(&[subpass(0b1), subpass(0b100)]), 3);
}

#[test]
fn clear_values_reach_the_last_cleared_attachment() {
    let with_load = |load_op| AttachmentDesc {
        load_op,
        ..attachment()
    };
    let loaded = with_load(vk::AttachmentLoadOp::LOAD);
    let ignored = with_load(vk::AttachmentLoadOp::DONT_CARE);
    let stencil_cleared = AttachmentDesc {
        stencil_load_op: vk::AttachmentLoadOp::CLEAR,
        ..ignored
    };
    assert_eq!(clears_needed(&[loaded, attachment(), ignored]), 2);
    assert_eq!(clears_needed(&[stencil_cleared, loaded]), 1);
    assert_eq!(clears_needed(&[loaded, ignored]), 0);
}

#[test]
fn passes_check_the_layouts_of_their_depth_and_stencil() {
    use ash::vk::ImageLayout as Layout;
    let attachments = [AttachmentDesc::new(
        vk::Format::D32_SFLOAT_S8_UINT,
        Layout::GENERAL,
    )];
    let check = |layout, stencil_layout| {
        let depth_stencil = AttachmentReference {
            stencil_layout,
            ..AttachmentReference::new(0, layout)
        };
        let subpasses = [SubpassDesc {
            depth_stencil: Some(depth_stencil),
            ..SubpassDesc::default()
        }];
        check_render_pass(&desc(&attachments, &subpasses), &limits())
    };
    let depth = Layout::DEPTH_ATTACHMENT_OPTIMAL;
    assert_eq!(
        check(Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL, None),
        Ok(())
    );
    assert_eq!(
        check(depth, None),
        Err(RenderPassError::Invalid(
            "a depth/stencil reference's layouts must suit its format"
        ))
    );
    assert_eq!(
        check(depth, Some(COLOR_LAYOUT)),
        Err(RenderPassError::Invalid(
            "a reference's stencil layout must be one for stencil"
        ))
    );
}
