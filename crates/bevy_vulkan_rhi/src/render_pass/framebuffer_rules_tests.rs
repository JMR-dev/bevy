//! Unit tests for the size of framebuffers and the views they take.

use alloc::vec;

use ash::vk;
use ash::vk::{Handle, ImageUsageFlags as Usage};

use super::framebuffer_rules::{
    check_framebuffer, AttachmentTarget, FramebufferLimits, PassTargets, TargetSize, ViewFacts,
    ViewPlace,
};
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, RenderPassError, SubpassDesc};

const LIMITS: FramebufferLimits = FramebufferLimits {
    max_width: 4096,
    max_height: 4096,
    max_layers: 256,
};

const COLOR: vk::Format = vk::Format::R8G8B8A8_UNORM;
const DEPTH: vk::Format = vk::Format::D32_SFLOAT;

fn size(width: u32, height: u32, layers: u32) -> TargetSize {
    let extent = vk::Extent2D { width, height };
    TargetSize { extent, layers }
}

/// A view a color attachment can use.
fn view(size: TargetSize) -> ViewFacts {
    ViewFacts {
        place: ViewPlace {
            image: vk::Image::from_raw(1),
            planes: vk::ImageAspectFlags::empty(),
            mip_level: 0,
            first_layer: 0,
        },
        size,
        format: COLOR,
        samples: vk::SampleCountFlags::TYPE_1,
        usage: Usage::COLOR_ATTACHMENT | Usage::SAMPLED,
        mip_levels: 1,
        identity_swizzle: true,
        view_type: vk::ImageViewType::TYPE_2D,
        image_type: vk::ImageType::TYPE_2D,
    }
}

/// What a subpass drawing into one color attachment needs of its view.
fn color_target(may_alias: bool) -> AttachmentTarget {
    AttachmentTarget {
        format: COLOR,
        samples: vk::SampleCountFlags::TYPE_1,
        usage: Usage::COLOR_ATTACHMENT,
        kept: true,
        may_alias,
    }
}

/// Checks a framebuffer of one color attachment whose views reach
/// `layers_viewed`.
fn check_one(
    views: &[ViewFacts],
    framebuffer: TargetSize,
    layers_viewed: u32,
) -> Result<(), RenderPassError> {
    let pass = PassTargets {
        attachments: vec![color_target(false)],
        layers_viewed,
    };
    check_framebuffer(&pass, views, framebuffer, &LIMITS)
}

#[test]
fn framebuffers_give_one_view_per_attachment_within_the_limits() {
    let view = view(size(8192, 8192, 512));
    let invalid = |result| matches!(result, Err(RenderPassError::Invalid(_)));
    assert_eq!(check_one(&[view], size(64, 64, 1), 0), Ok(()));
    assert!(invalid(check_one(&[view, view], size(64, 64, 1), 0)));
    assert!(invalid(check_one(&[view], size(0, 64, 1), 0)));
    assert!(invalid(check_one(&[view], size(64, 64, 0), 0)));
    assert_eq!(
        check_one(&[view], size(4097, 64, 1), 0),
        Err(RenderPassError::Limit {
            what: "maxFramebufferWidth",
            value: 4097,
            max: 4096,
        })
    );
    assert_eq!(
        check_one(&[view], size(64, 64, 257), 0),
        Err(RenderPassError::Limit {
            what: "maxFramebufferLayers",
            value: 257,
            max: 256,
        })
    );
}

#[test]
fn framebuffers_fit_inside_their_views() {
    let view = view(size(64, 32, 2));
    let too_small = RenderPassError::Invalid("an image view is smaller than the framebuffer");
    let too_few = RenderPassError::Invalid("an image view has too few layers");
    assert_eq!(check_one(&[view], view.size, 0), Ok(()));
    assert_eq!(check_one(&[view], size(65, 32, 1), 0), Err(too_small));
    assert_eq!(check_one(&[view], size(64, 33, 1), 0), Err(too_small));
    assert_eq!(check_one(&[view], size(64, 32, 3), 0), Err(too_few));
    assert_eq!(check_one(&[view], size(64, 32, 1), 2), Ok(()));
    assert_eq!(check_one(&[view], size(64, 32, 1), 3), Err(too_few));
}

#[test]
fn multiview_framebuffers_have_one_layer() {
    let view = view(size(64, 64, 2));
    let one = RenderPassError::Invalid("a multiview framebuffer has one layer");
    assert_eq!(check_one(&[view], size(64, 64, 2), 0), Ok(()));
    assert_eq!(check_one(&[view], size(64, 64, 1), 2), Ok(()));
    assert_eq!(check_one(&[view], size(64, 64, 2), 2), Err(one));
}

#[test]
fn slices_of_a_3d_image_hold_color_only() {
    let target = |format, usage| PassTargets {
        attachments: vec![AttachmentTarget {
            format,
            usage,
            ..color_target(false)
        }],
        layers_viewed: 0,
    };
    let slice = ViewFacts {
        image_type: vk::ImageType::TYPE_3D,
        ..view(size(64, 64, 1))
    };
    let depth = ViewFacts {
        format: DEPTH,
        usage: Usage::DEPTH_STENCIL_ATTACHMENT,
        ..slice
    };
    let check = |view: ViewFacts, usage| {
        check_framebuffer(&target(view.format, usage), &[view], view.size, &LIMITS)
    };
    assert_eq!(check(slice, Usage::COLOR_ATTACHMENT), Ok(()));
    assert_eq!(
        check(depth, Usage::DEPTH_STENCIL_ATTACHMENT),
        Err(RenderPassError::Invalid(
            "a framebuffer's depth or stencil isn't a slice of a 3D image"
        ))
    );
}

#[test]
fn views_that_share_texels_are_of_attachments_that_may_alias() {
    use vk::ImageAspectFlags as Aspects;
    let base = view(size(64, 64, 2));
    let at = |change: fn(&mut ViewPlace)| {
        let mut moved = base;
        change(&mut moved.place);
        moved
    };
    let check = |views: [ViewFacts; 2], marks: [bool; 2], kept| {
        let attachments = marks.map(|may_alias| AttachmentTarget {
            kept,
            ..color_target(may_alias)
        });
        let pass = PassTargets {
            attachments: attachments.to_vec(),
            layers_viewed: 0,
        };
        check_framebuffer(&pass, &views, size(64, 64, 1), &LIMITS)
    };
    let refused = Err(RenderPassError::Invalid(
        "attachments whose views share texels are all marked may_alias",
    ));
    let last_layer = at(|place| place.first_layer = 1);
    for other in [base, last_layer] {
        for marks in [[false, false], [true, false], [false, true]] {
            assert_eq!(check([base, other], marks, true), refused);
            assert_eq!(check([other, base], marks, true), refused);
        }
        assert_eq!(check([base, other], [true, true], true), Ok(()));
        assert_eq!(check([base, other], [false, false], false), Ok(()));
    }
    let apart = [
        at(|place| place.image = vk::Image::from_raw(2)),
        at(|place| place.mip_level = 1),
        at(|place| place.first_layer = 2),
    ];
    for other in apart {
        assert_eq!(check([base, other], [false, false], true), Ok(()));
    }
    let planes = [
        at(|place| place.planes = Aspects::PLANE_0),
        at(|place| place.planes = Aspects::PLANE_1),
    ];
    assert_eq!(check(planes, [false, false], true), Ok(()));
}

#[test]
fn attachments_need_the_usage_of_every_subpass() {
    let general = vk::ImageLayout::GENERAL;
    let [color, resolve, depth] = [0, 1, 2].map(|index| AttachmentReference::new(index, general));
    let (colors, resolves) = ([color], [resolve]);
    let first = SubpassDesc {
        resolves: &resolves,
        depth_stencil: Some(depth),
        ..SubpassDesc::colors(&colors)
    };
    let inputs = [resolve, AttachmentReference::UNUSED, depth];
    let second = SubpassDesc {
        inputs: &inputs,
        preserve: &[3],
        ..SubpassDesc::default()
    };
    let formats = [COLOR, COLOR, DEPTH, COLOR, COLOR];
    let desc = RenderPassDesc {
        name: "uses",
        attachments: &formats.map(|format| AttachmentDesc::new(format, general)),
        subpasses: &[first, second],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    let targets = PassTargets::of(&desc);
    let usages: Vec<Usage> = targets.attachments.iter().map(|a| a.usage).collect();
    let expected = [
        Usage::COLOR_ATTACHMENT,
        Usage::COLOR_ATTACHMENT | Usage::INPUT_ATTACHMENT,
        Usage::DEPTH_STENCIL_ATTACHMENT | Usage::INPUT_ATTACHMENT,
        Usage::empty(),
        Usage::empty(),
    ];
    assert_eq!(usages, expected);
    let kept: Vec<bool> = targets.attachments.iter().map(|a| a.kept).collect();
    assert_eq!(kept, [true, true, true, true, false]);
}
