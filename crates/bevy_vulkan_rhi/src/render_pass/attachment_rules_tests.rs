//! Unit tests for the layouts attachments start and end in.

use alloc::vec;

use ash::vk;
use ash::vk::AttachmentLoadOp as Load;
use ash::vk::Format;
use ash::vk::ImageLayout as Layout;

use super::attachment_rules::{
    check_attachment, check_attachment_features, check_depth_layout, check_stencil_layout,
};
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, RenderPassError, SubpassDesc};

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
fn undefined(format: Format, load_op: Load, stencil_load_op: Load) -> AttachmentDesc {
    AttachmentDesc {
        load_op,
        stencil_load_op,
        ..AttachmentDesc::new(format, Layout::GENERAL)
    }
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
        let attachment = AttachmentDesc {
            final_layout: layout,
            ..cleared
        };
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
        let defined = AttachmentDesc {
            initial_layout: Layout::GENERAL,
            ..attachment
        };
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
        let attachment = AttachmentDesc {
            stencil_layouts: Some((initial, last)),
            ..undefined(BOTH, Load::CLEAR, Load::LOAD)
        };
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
            let ends = AttachmentDesc {
                final_layout: layout,
                ..base
            };
            assert_eq!(check_attachment(&ends), expected, "{format:?} {layout:?}");
            let starts = AttachmentDesc {
                initial_layout: layout,
                ..base
            };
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
        let attachment = AttachmentDesc {
            final_layout: depth,
            stencil_layouts: Some((layout, layout)),
            ..undefined(BOTH, Load::CLEAR, Load::CLEAR)
        };
        assert_eq!(check_attachment(&attachment), expected, "{layout:?}");
    }
}

/// Checks `reference` with every feature off.
fn check_unfeatured_reference(reference: AttachmentReference) -> Result<(), RenderPassError> {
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
            check_unfeatured_reference(AttachmentReference::new(attachment, layout)),
            expected,
            "{attachment} in {layout:?}"
        );
    }
}

#[test]
fn stencil_layouts_apart_need_the_feature() {
    let apart = AttachmentDesc {
        stencil_layouts: Some((Layout::UNDEFINED, Layout::STENCIL_READ_ONLY_OPTIMAL)),
        ..undefined(BOTH, Load::CLEAR, Load::CLEAR)
    };
    let desc = RenderPassDesc {
        name: "stencil apart",
        attachments: &[apart],
        subpasses: &[SubpassDesc::default()],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    let expected = RenderPassError::FeatureNotEnabled("separateDepthStencilLayouts");
    assert_eq!(check_attachment_features(&desc, |_| false), Err(expected));
    assert_eq!(check_attachment_features(&desc, |_| true), Ok(()));
}

/// The first attachment in `layout`, its stencil in `stencil`.
fn stencil_apart(layout: Layout, stencil: Layout) -> AttachmentReference {
    AttachmentReference {
        stencil_layout: Some(stencil),
        ..AttachmentReference::new(0, layout)
    }
}

#[test]
fn a_references_stencil_layout_needs_the_feature() {
    let general = Layout::GENERAL;
    let read = stencil_apart(general, Layout::STENCIL_READ_ONLY_OPTIMAL);
    assert_eq!(
        check_unfeatured_reference(read),
        Err(RenderPassError::FeatureNotEnabled(
            "separateDepthStencilLayouts"
        ))
    );
    let shared = stencil_apart(general, general);
    assert_eq!(check_unfeatured_reference(shared), Ok(()));
}

#[test]
fn references_give_stencils_a_layout_of_their_own() {
    let depth = Layout::DEPTH_ATTACHMENT_OPTIMAL;
    let read = Layout::STENCIL_READ_ONLY_OPTIMAL;
    let unsuited = RenderPassError::Invalid("a reference's stencil layout must be one for stencil");
    let twice = RenderPassError::Invalid("a reference gives its stencil layout once");
    let cases = [
        (depth, read, Ok(())),
        (depth, Layout::GENERAL, Ok(())),
        (depth, Layout::UNDEFINED, Err(unsuited)),
        (depth, Layout::PREINITIALIZED, Err(unsuited)),
        (depth, Layout::PRESENT_SRC_KHR, Err(unsuited)),
        (depth, Layout::COLOR_ATTACHMENT_OPTIMAL, Err(unsuited)),
        (depth, Layout::DEPTH_READ_ONLY_OPTIMAL, Err(unsuited)),
        (
            depth,
            Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
            Err(unsuited),
        ),
        (read, read, Err(twice)),
    ];
    for (layout, stencil, expected) in cases {
        let reference = stencil_apart(layout, stencil);
        let checked = check_stencil_layout(&reference);
        assert_eq!(checked, expected, "{layout:?} and {stencil:?}");
    }
}

#[test]
fn depth_stencil_references_suit_the_attachments_format() {
    let both = Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
    let depth = Layout::DEPTH_ATTACHMENT_OPTIMAL;
    let stencil = Layout::STENCIL_ATTACHMENT_OPTIMAL;
    let unsuited = Err(RenderPassError::Invalid(
        "a depth/stencil reference's layouts must suit its format",
    ));
    let plain = |layout| AttachmentReference::new(0, layout);
    let cases = [
        (BOTH, plain(both), Ok(())),
        (BOTH, plain(depth), unsuited),
        (BOTH, plain(stencil), unsuited),
        (BOTH, stencil_apart(depth, stencil), Ok(())),
        (DEPTH, plain(depth), Ok(())),
        (DEPTH, plain(stencil), unsuited),
        (STENCIL, plain(stencil), Ok(())),
        (STENCIL, plain(depth), unsuited),
        (STENCIL, stencil_apart(depth, stencil), unsuited),
    ];
    for (format, reference, expected) in cases {
        let checked = check_depth_layout(&reference, format);
        assert_eq!(checked, expected, "{format:?} through {reference:?}");
    }
}
