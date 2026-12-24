//! Unit tests for which render passes are compatible.

use ash::vk;
use ash::vk::ImageLayout as Layout;

use super::rules_tests::desc;
use super::shape::PassShape;
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, SubpassDependency, SubpassDesc};

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;

fn attachment(format: vk::Format, samples: vk::SampleCountFlags) -> AttachmentDesc {
    AttachmentDesc {
        samples,
        ..AttachmentDesc::new(format, Layout::GENERAL)
    }
}

#[test]
fn layouts_and_operations_do_not_matter() {
    let one = vk::SampleCountFlags::TYPE_1;
    let plain = [attachment(RGBA8, one)];
    let other = [AttachmentDesc {
        load_op: vk::AttachmentLoadOp::CLEAR,
        store_op: vk::AttachmentStoreOp::DONT_CARE,
        final_layout: Layout::PRESENT_SRC_KHR,
        ..plain[0]
    }];
    let general = [AttachmentReference::new(0, Layout::GENERAL)];
    let optimal = [
        AttachmentReference::new(0, Layout::COLOR_ATTACHMENT_OPTIMAL),
        AttachmentReference::UNUSED,
    ];
    let shape = |attachments: &[_], colors: &[_]| {
        PassShape::of(&desc(attachments, &[SubpassDesc::colors(colors)]))
    };
    assert_eq!(shape(&plain, &general), shape(&other, &optimal));
}

#[test]
fn formats_samples_views_and_dependencies_matter() {
    let (one, four) = (vk::SampleCountFlags::TYPE_1, vk::SampleCountFlags::TYPE_4);
    let attachments = [
        attachment(RGBA8, one),
        attachment(RGBA8, four),
        attachment(vk::Format::R8G8B8A8_SRGB, one),
        AttachmentDesc {
            may_alias: true,
            ..attachment(RGBA8, one)
        },
    ];
    let drawing = |index| {
        PassShape::of(&desc(
            &attachments,
            &[SubpassDesc::colors(&[AttachmentReference::new(
                index,
                Layout::GENERAL,
            )])],
        ))
    };
    for other in 1..4 {
        assert_ne!(drawing(0), drawing(other), "{other}");
    }
    let empty = SubpassDesc::default();
    let viewed = SubpassDesc {
        view_mask: 0b11,
        ..empty
    };
    let plain = desc(&attachments, core::slice::from_ref(&empty));
    let dependency = [SubpassDependency {
        src_subpass: vk::SUBPASS_EXTERNAL,
        ..SubpassDependency::default()
    }];
    for different in [
        desc(&attachments, &[viewed]),
        desc(&attachments, &[empty, empty]),
        RenderPassDesc {
            dependencies: &dependency,
            ..plain
        },
    ] {
        assert_ne!(PassShape::of(&plain), PassShape::of(&different));
    }
}

#[test]
fn resolves_matter_only_between_subpasses() {
    let (one, four) = (vk::SampleCountFlags::TYPE_1, vk::SampleCountFlags::TYPE_4);
    let attachments = [attachment(RGBA8, four), attachment(RGBA8, one)];
    let colors = [AttachmentReference::new(0, Layout::GENERAL)];
    let resolves = [AttachmentReference::new(1, Layout::GENERAL)];
    let drawing = SubpassDesc::colors(&colors);
    let resolving = SubpassDesc {
        resolves: &resolves,
        ..drawing
    };
    let shape = |subpasses: &[_]| PassShape::of(&desc(&attachments, subpasses));
    assert_eq!(shape(&[drawing]), shape(&[resolving]));
    assert_ne!(shape(&[drawing, drawing]), shape(&[drawing, resolving]));
}

#[test]
fn unused_inputs_do_not_matter() {
    let attachments = [attachment(RGBA8, vk::SampleCountFlags::TYPE_1)];
    let input = AttachmentReference::new(0, Layout::GENERAL);
    let depth_input = AttachmentReference {
        aspects: vk::ImageAspectFlags::DEPTH,
        ..input
    };
    let unused = AttachmentReference::UNUSED;
    let unused_depth = AttachmentReference {
        aspects: vk::ImageAspectFlags::DEPTH,
        ..unused
    };
    let shape = |inputs: &[_]| {
        let subpass = SubpassDesc {
            inputs,
            ..SubpassDesc::default()
        };
        PassShape::of(&desc(&attachments, &[subpass]))
    };
    assert_eq!(shape(&[input]), shape(&[input, unused]));
    assert_eq!(shape(&[]), shape(&[unused, unused_depth]));
    assert_eq!(shape(&[unused, input]), shape(&[unused_depth, input]));
    // The place of an input does, and what is read of it.
    assert_ne!(shape(&[input]), shape(&[unused, input]));
    assert_ne!(shape(&[input]), shape(&[depth_input]));
}
