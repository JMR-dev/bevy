//! Unit tests for how subpasses use attachments.

use ash::vk;
use ash::vk::ImageAspectFlags as Aspects;
use ash::vk::ImageLayout as Layout;

use super::rules::{check_render_pass, RenderPassError};
use super::rules_tests::{desc, limits};
use super::{AttachmentDesc, AttachmentReference, SubpassDesc};

const COLOR: vk::Format = vk::Format::R8G8B8A8_UNORM;
const DEPTH_STENCIL: vk::Format = vk::Format::D32_SFLOAT_S8_UINT;

/// Attachment 0 as an input in `layout`, read through `aspects`.
fn input(layout: Layout, aspects: Aspects) -> AttachmentReference {
    AttachmentReference {
        aspects,
        ..AttachmentReference::new(0, layout)
    }
}

/// Checks a pass over `attachments` with these `subpasses`.
fn check(
    attachments: &[AttachmentDesc],
    subpasses: &[SubpassDesc<'_>],
) -> Result<(), RenderPassError> {
    check_render_pass(&desc(attachments, subpasses), &limits())
}

/// Checks that attachments with `format` can be used in each of the layouts in
/// `suited` by the subpass `subpass_in` makes for it, and in no other of `ALL`.
fn assert_suited(
    format: vk::Format,
    suited: &[Layout],
    subpass_in: impl Fn(Layout, &dyn Fn(SubpassDesc<'_>)),
) {
    const ALL: [Layout; 13] = [
        Layout::GENERAL,
        Layout::COLOR_ATTACHMENT_OPTIMAL,
        Layout::ATTACHMENT_OPTIMAL,
        Layout::SHADER_READ_ONLY_OPTIMAL,
        Layout::READ_ONLY_OPTIMAL,
        Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
        Layout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
        Layout::DEPTH_ATTACHMENT_STENCIL_READ_ONLY_OPTIMAL,
        Layout::DEPTH_READ_ONLY_STENCIL_ATTACHMENT_OPTIMAL,
        Layout::DEPTH_ATTACHMENT_OPTIMAL,
        Layout::DEPTH_READ_ONLY_OPTIMAL,
        Layout::STENCIL_ATTACHMENT_OPTIMAL,
        Layout::STENCIL_READ_ONLY_OPTIMAL,
    ];
    let one = AttachmentDesc::new(format, Layout::GENERAL);
    let many = AttachmentDesc {
        samples: vk::SampleCountFlags::TYPE_4,
        ..one
    };
    for layout in ALL {
        subpass_in(layout, &|subpass| {
            let checked = check(&[one, many], &[subpass]);
            assert_eq!(checked.is_ok(), suited.contains(&layout), "{layout:?}");
        });
    }
}

#[test]
fn colors_and_resolves_are_in_layouts_for_writing_color() {
    let suited = [
        Layout::GENERAL,
        Layout::COLOR_ATTACHMENT_OPTIMAL,
        Layout::ATTACHMENT_OPTIMAL,
    ];
    assert_suited(COLOR, &suited, |layout, check| {
        check(SubpassDesc::colors(&[AttachmentReference::new(0, layout)]));
    });
    assert_suited(COLOR, &suited, |layout, check| {
        check(SubpassDesc {
            resolves: &[AttachmentReference::new(0, layout)],
            ..SubpassDesc::colors(&[AttachmentReference::new(1, Layout::GENERAL)])
        });
    });
}

#[test]
fn depth_is_in_layouts_for_depth() {
    let suited = [
        Layout::GENERAL,
        Layout::ATTACHMENT_OPTIMAL,
        Layout::READ_ONLY_OPTIMAL,
        Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
        Layout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
        Layout::DEPTH_ATTACHMENT_STENCIL_READ_ONLY_OPTIMAL,
        Layout::DEPTH_READ_ONLY_STENCIL_ATTACHMENT_OPTIMAL,
    ];
    assert_suited(DEPTH_STENCIL, &suited, |layout, check| {
        check(SubpassDesc {
            depth_stencil: Some(AttachmentReference::new(0, layout)),
            ..SubpassDesc::default()
        });
    });
}

#[test]
fn inputs_are_in_layouts_shaders_can_read() {
    let suited = [
        Layout::GENERAL,
        Layout::SHADER_READ_ONLY_OPTIMAL,
        Layout::READ_ONLY_OPTIMAL,
        Layout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
        Layout::DEPTH_ATTACHMENT_STENCIL_READ_ONLY_OPTIMAL,
        Layout::DEPTH_READ_ONLY_STENCIL_ATTACHMENT_OPTIMAL,
        Layout::DEPTH_READ_ONLY_OPTIMAL,
        Layout::STENCIL_READ_ONLY_OPTIMAL,
    ];
    assert_suited(DEPTH_STENCIL, &suited, |layout, check| {
        check(SubpassDesc {
            inputs: &[input(layout, Aspects::DEPTH)],
            ..SubpassDesc::default()
        });
    });
}

#[test]
fn unused_references_may_name_any_layout() {
    let unused = [AttachmentReference {
        layout: Layout::SHADER_READ_ONLY_OPTIMAL,
        ..AttachmentReference::UNUSED
    }];
    let subpass = SubpassDesc {
        depth_stencil: Some(unused[0]),
        ..SubpassDesc::colors(&unused)
    };
    assert_eq!(check(&[], &[subpass]), Ok(()));
}
