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

#[test]
fn a_subpass_uses_an_attachment_in_one_layout() {
    let attachments = [AttachmentDesc::new(COLOR, Layout::GENERAL)];
    let read_and_drawn = |read, drawn| {
        check(
            &attachments,
            &[SubpassDesc {
                inputs: &[input(read, Aspects::COLOR)],
                ..SubpassDesc::colors(&[AttachmentReference::new(0, drawn)])
            }],
        )
    };
    let (general, read_only) = (Layout::GENERAL, Layout::SHADER_READ_ONLY_OPTIMAL);
    assert_eq!(read_and_drawn(general, general), Ok(()));
    let refusal = Err(RenderPassError::Invalid(
        "a subpass uses an attachment in one layout",
    ));
    assert_eq!(read_and_drawn(read_only, general), refusal);

    // Different subpasses may use different layouts.
    let drawn = [AttachmentReference::new(0, general)];
    let read = [input(read_only, Aspects::COLOR)];
    let reads = SubpassDesc {
        inputs: &read,
        ..SubpassDesc::default()
    };
    assert_eq!(
        check(&attachments, &[SubpassDesc::colors(&drawn), reads]),
        Ok(())
    );
}

#[test]
fn an_attachment_is_color_or_depth_in_a_subpass() {
    let attachments = [AttachmentDesc::new(DEPTH_STENCIL, Layout::GENERAL); 2];
    let with_color = |color| {
        let subpass = SubpassDesc {
            depth_stencil: Some(AttachmentReference::new(0, Layout::GENERAL)),
            ..SubpassDesc::default()
        };
        let colors = [color];
        check(
            &attachments,
            &[SubpassDesc {
                colors: &colors,
                ..subpass
            }],
        )
    };
    assert_eq!(with_color(AttachmentReference::UNUSED), Ok(()));
    assert_eq!(
        with_color(AttachmentReference::new(0, Layout::GENERAL)),
        Err(RenderPassError::Invalid(
            "color and resolve attachments have a color format"
        ))
    );
    let neither = SubpassDesc {
        depth_stencil: Some(AttachmentReference::UNUSED),
        ..SubpassDesc::colors(&[AttachmentReference::UNUSED])
    };
    assert_eq!(check(&attachments, &[neither]), Ok(()));
}

#[test]
fn a_subpass_preserves_only_what_it_does_not_use() {
    let attachments = [AttachmentDesc::new(COLOR, Layout::GENERAL); 2];
    let colors = [AttachmentReference::new(0, Layout::GENERAL)];
    let preserving = |preserve| {
        let subpass = SubpassDesc {
            preserve,
            ..SubpassDesc::colors(&colors)
        };
        check(&attachments, &[subpass])
    };
    assert_eq!(preserving(&[1]), Ok(()));
    assert_eq!(
        preserving(&[1, 0]),
        Err(RenderPassError::Invalid(
            "a subpass preserves only attachments it doesn't use"
        ))
    );
}

#[test]
fn attachments_are_cleared_where_they_can_be_written() {
    use ash::vk::AttachmentLoadOp as Load;
    let check = |load_op, stencil_load_op, layout| {
        let attachment = AttachmentDesc {
            load_op,
            stencil_load_op,
            ..AttachmentDesc::new(DEPTH_STENCIL, Layout::GENERAL)
        };
        let subpass = SubpassDesc {
            depth_stencil: Some(AttachmentReference::new(0, layout)),
            ..SubpassDesc::default()
        };
        check(&[attachment], &[subpass])
    };
    let (clear, any) = (Load::CLEAR, Load::DONT_CARE);
    let read_only = Layout::DEPTH_STENCIL_READ_ONLY_OPTIMAL;
    let depth_written = Layout::DEPTH_ATTACHMENT_STENCIL_READ_ONLY_OPTIMAL;
    let stencil_written = Layout::DEPTH_READ_ONLY_STENCIL_ATTACHMENT_OPTIMAL;
    for (load, stencil_load, layout) in [
        (any, any, read_only),
        (clear, any, depth_written),
        (any, clear, stencil_written),
        (clear, clear, Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL),
    ] {
        assert_eq!(check(load, stencil_load, layout), Ok(()), "{layout:?}");
    }
    for (load, stencil_load, layout) in [
        (clear, any, read_only),
        (any, clear, read_only),
        (any, clear, depth_written),
        (clear, any, stencil_written),
    ] {
        assert_eq!(
            check(load, stencil_load, layout),
            Err(RenderPassError::Invalid(
                "an attachment that is cleared isn't in a read-only layout at first"
            )),
            "{layout:?}"
        );
    }
}

#[test]
fn attachments_are_cleared_when_first_drawn_to() {
    let cleared = [AttachmentDesc {
        load_op: vk::AttachmentLoadOp::CLEAR,
        ..AttachmentDesc::new(COLOR, Layout::GENERAL)
    }];
    let used = [input(Layout::GENERAL, Aspects::COLOR)];
    let read_only = [input(Layout::SHADER_READ_ONLY_OPTIMAL, Aspects::COLOR)];
    let reads = SubpassDesc {
        inputs: &used,
        ..SubpassDesc::default()
    };
    let reads_later = SubpassDesc {
        inputs: &read_only,
        ..SubpassDesc::default()
    };
    let draws = SubpassDesc::colors(&used);
    let does_both = SubpassDesc {
        inputs: &used,
        ..draws
    };
    let refusal = Err(RenderPassError::Invalid(
        "an attachment that is cleared isn't just an input at first",
    ));
    assert_eq!(check(&cleared, &[draws, reads_later]), Ok(()));
    assert_eq!(check(&cleared, &[does_both]), Ok(()));
    assert_eq!(check(&cleared, &[reads, draws]), refusal);
    assert_eq!(check(&cleared, &[SubpassDesc::default(), reads]), refusal);
    // Nothing uses this one, so nothing clears it.
    assert_eq!(check(&cleared, &[SubpassDesc::default()]), Ok(()));
}

#[test]
fn attachments_have_formats_for_their_use() {
    let general = [AttachmentReference::new(0, Layout::GENERAL)];
    let as_color = SubpassDesc::colors(&general);
    let as_depth = SubpassDesc {
        depth_stencil: Some(general[0]),
        ..SubpassDesc::default()
    };
    let color_refusal = "color and resolve attachments have a color format";
    let depth_refusal = "a depth/stencil attachment has a depth or stencil format";
    for (format, subpass, refusal) in [
        (COLOR, as_color, None),
        (DEPTH_STENCIL, as_color, Some(color_refusal)),
        (vk::Format::S8_UINT, as_color, Some(color_refusal)),
        (DEPTH_STENCIL, as_depth, None),
        (vk::Format::S8_UINT, as_depth, None),
        (COLOR, as_depth, Some(depth_refusal)),
    ] {
        let attachments = [AttachmentDesc::new(format, Layout::GENERAL)];
        let expected = refusal.map_or(Ok(()), |reason| Err(RenderPassError::Invalid(reason)));
        assert_eq!(check(&attachments, &[subpass]), expected, "{format:?}");
    }
}
