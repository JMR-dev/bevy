//! Unit tests for the layouts attachments start and end in.

use alloc::vec;

use ash::vk;
use ash::vk::AttachmentLoadOp as Load;
use ash::vk::Format;
use ash::vk::ImageLayout as Layout;

use super::attachment_rules::{check_attachment, check_attachment_features};
use super::{RenderPassDesc, RenderPassError, SubpassDesc};

const COLOR: Format = Format::R8G8B8A8_UNORM;
const DEPTH: Format = Format::D32_SFLOAT;
const STENCIL: Format = Format::S8_UINT;
const BOTH: Format = Format::D32_SFLOAT_S8_UINT;

const FINAL: RenderPassError =
    RenderPassError::Invalid("an attachment can't end UNDEFINED or PREINITIALIZED");
const LOADED: RenderPassError =
    RenderPassError::Invalid("an attachment that loads its contents can't start UNDEFINED");
const UNSUITED: RenderPassError =
    RenderPassError::Invalid("an attachment's layouts must suit its format");

/// An attachment that starts `UNDEFINED`, with these load operations for
/// its color or depth, and for its stencil.
fn undefined(
    format: Format,
    load: Load,
    stencil_load: Load,
) -> vk::AttachmentDescription2<'static> {
    vk::AttachmentDescription2::default()
        .format(format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(load)
        .stencil_load_op(stencil_load)
        .initial_layout(Layout::UNDEFINED)
        .final_layout(Layout::GENERAL)
}

#[test]
fn attachments_end_in_a_defined_layout() {
    let cleared = undefined(COLOR, Load::CLEAR, Load::DONT_CARE);
    for (layout, expected) in [
        (Layout::TRANSFER_SRC_OPTIMAL, Ok(())),
        (Layout::PRESENT_SRC_KHR, Ok(())),
        (Layout::UNDEFINED, Err(FINAL)),
        (Layout::PREINITIALIZED, Err(FINAL)),
    ] {
        let attachment = cleared.final_layout(layout);
        assert_eq!(check_attachment(&attachment), expected, "{layout:?}");
    }
}

#[test]
fn only_aspects_the_format_has_need_contents_to_load() {
    let cases = [
        (COLOR, Load::LOAD, Load::DONT_CARE, Err(LOADED)),
        (COLOR, Load::CLEAR, Load::LOAD, Ok(())),
        (DEPTH, Load::LOAD, Load::DONT_CARE, Err(LOADED)),
        (DEPTH, Load::CLEAR, Load::LOAD, Ok(())),
        (STENCIL, Load::LOAD, Load::CLEAR, Ok(())),
        (STENCIL, Load::DONT_CARE, Load::LOAD, Err(LOADED)),
        (BOTH, Load::LOAD, Load::CLEAR, Err(LOADED)),
        (BOTH, Load::CLEAR, Load::LOAD, Err(LOADED)),
        (BOTH, Load::CLEAR, Load::CLEAR, Ok(())),
    ];
    for (format, load, stencil_load, expected) in cases {
        let attachment = undefined(format, load, stencil_load);
        let what = (format, load, stencil_load);
        assert_eq!(check_attachment(&attachment), expected, "{what:?}");
        let defined = attachment.initial_layout(Layout::GENERAL);
        assert_eq!(check_attachment(&defined), Ok(()), "{what:?}");
    }
}

#[test]
fn stencil_layouts_given_apart_replace_the_attachments() {
    let read = Layout::STENCIL_READ_ONLY_OPTIMAL;
    let cases = [
        (read, read, Ok(())),
        (Layout::UNDEFINED, read, Err(LOADED)),
        (read, Layout::UNDEFINED, Err(FINAL)),
        (read, Layout::PREINITIALIZED, Err(FINAL)),
    ];
    for (initial, last, expected) in cases {
        let mut stencil = vk::AttachmentDescriptionStencilLayout::default()
            .stencil_initial_layout(initial)
            .stencil_final_layout(last);
        let attachment = undefined(BOTH, Load::CLEAR, Load::LOAD).push_next(&mut stencil);
        assert_eq!(
            check_attachment(&attachment),
            expected,
            "{initial:?} to {last:?}"
        );
    }
}

#[test]
fn layouts_suit_the_formats_aspects() {
    let color = Layout::COLOR_ATTACHMENT_OPTIMAL;
    let both = Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
    let depth = Layout::DEPTH_ATTACHMENT_OPTIMAL;
    let stencil = Layout::STENCIL_READ_ONLY_OPTIMAL;
    let cases = [
        (COLOR, vec![color]),
        (DEPTH, vec![both, depth]),
        (STENCIL, vec![both, stencil]),
        (BOTH, vec![both]),
    ];
    for (format, suitable) in cases {
        for layout in [color, both, depth, stencil] {
            let expected = suitable.contains(&layout).then_some(()).ok_or(UNSUITED);
            let base = undefined(format, Load::CLEAR, Load::CLEAR);
            let ends = base.final_layout(layout);
            assert_eq!(check_attachment(&ends), expected, "{format:?} {layout:?}");
            let starts = base.initial_layout(layout);
            assert_eq!(check_attachment(&starts), expected, "{format:?} {layout:?}");
        }
    }
}

#[test]
fn depth_layouts_go_with_stencil_layouts_given_apart() {
    let depth = Layout::DEPTH_ATTACHMENT_OPTIMAL;
    let cases = [
        (Layout::STENCIL_ATTACHMENT_OPTIMAL, Ok(())),
        (Layout::GENERAL, Ok(())),
        (depth, Err(UNSUITED)),
        (Layout::DEPTH_STENCIL_READ_ONLY_OPTIMAL, Err(UNSUITED)),
        (Layout::COLOR_ATTACHMENT_OPTIMAL, Err(UNSUITED)),
    ];
    for (layout, expected) in cases {
        let mut stencil = vk::AttachmentDescriptionStencilLayout::default()
            .stencil_initial_layout(layout)
            .stencil_final_layout(layout);
        let attachment = undefined(BOTH, Load::CLEAR, Load::CLEAR)
            .final_layout(depth)
            .push_next(&mut stencil);
        assert_eq!(check_attachment(&attachment), expected, "{layout:?}");
    }
}

/// Checks a reference to `attachment` in `layout` with every feature off.
fn check_unfeatured_reference(attachment: u32, layout: Layout) -> Result<(), RenderPassError> {
    let reference = vk::AttachmentReference2::default()
        .attachment(attachment)
        .layout(layout);
    let subpass = SubpassDesc {
        depth_stencil: Some(reference),
        ..SubpassDesc::default()
    };
    let desc = RenderPassDesc {
        name: "references",
        attachments: &[undefined(BOTH, Load::CLEAR, Load::CLEAR)],
        subpasses: &[subpass],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    check_attachment_features(&desc, |_| false)
}

#[test]
fn unused_references_may_name_depth_layouts_without_the_feature() {
    let unused = vk::ATTACHMENT_UNUSED;
    let separate = Err(RenderPassError::FeatureNotEnabled(
        "separateDepthStencilLayouts",
    ));
    let local_read = Err(RenderPassError::FeatureNotEnabled(
        "dynamicRenderingLocalRead",
    ));
    let cases = [
        (0, Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL, Ok(())),
        (0, Layout::DEPTH_ATTACHMENT_OPTIMAL, separate),
        (unused, Layout::DEPTH_ATTACHMENT_OPTIMAL, Ok(())),
        (0, Layout::RENDERING_LOCAL_READ_KHR, local_read),
        (unused, Layout::RENDERING_LOCAL_READ_KHR, local_read),
    ];
    for (attachment, layout, expected) in cases {
        assert_eq!(
            check_unfeatured_reference(attachment, layout),
            expected,
            "{attachment} in {layout:?}"
        );
    }
}
