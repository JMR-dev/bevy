//! Unit tests for turning attachments and dependencies into Vulkan's
//! structs.

use ash::vk;
use ash::vk::AccessFlags2 as Access;
use ash::vk::PipelineStageFlags2 as Stages;

use super::{raw_attachment, raw_barrier, raw_dependency};
use crate::render_pass::{AttachmentDesc, SubpassDependency};

#[test]
fn attachments_say_whether_they_may_alias() {
    let color = AttachmentDesc::new(vk::Format::R8G8B8A8_UNORM, vk::ImageLayout::GENERAL);
    let cases = [
        (false, vk::AttachmentDescriptionFlags::empty()),
        (true, vk::AttachmentDescriptionFlags::MAY_ALIAS),
    ];
    for (may_alias, flags) in cases {
        let attachment = AttachmentDesc { may_alias, ..color };
        let mut stencil = Default::default();
        assert_eq!(raw_attachment(&attachment, &mut stencil).flags, flags);
    }
}

#[test]
fn dependencies_keep_their_view_offset() {
    let dependency = SubpassDependency {
        src_subpass: 0,
        dst_subpass: 1,
        src_stages: Stages::COLOR_ATTACHMENT_OUTPUT,
        dst_stages: Stages::FRAGMENT_SHADER,
        src_accesses: Access::COLOR_ATTACHMENT_WRITE,
        dst_accesses: Access::INPUT_ATTACHMENT_READ,
        flags: vk::DependencyFlags::BY_REGION | vk::DependencyFlags::VIEW_LOCAL,
        view_offset: -1,
    };
    let mut barrier = raw_barrier(&dependency);
    let raw = raw_dependency(&dependency, &mut barrier);
    assert_eq!((raw.src_subpass, raw.dst_subpass), (0, 1));
    assert_eq!(raw.dependency_flags, dependency.flags);
    assert_eq!(raw.view_offset, -1);
}
