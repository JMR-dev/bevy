//! What a render pass is made from: plain data borrowing Vulkan's own
//! attachment, reference and dependency structs.

use ash::vk;

/// One subpass: the attachments it reads and writes.
#[derive(Clone, Copy, Debug, Default)]
pub struct SubpassDesc<'a> {
    /// Color attachments, by location.
    pub colors: &'a [vk::AttachmentReference2<'a>],
    /// Where each color resolves to; empty for none, else one per color.
    pub resolves: &'a [vk::AttachmentReference2<'a>],
    /// The depth/stencil attachment, if any.
    pub depth_stencil: Option<vk::AttachmentReference2<'a>>,
    /// Input attachments, by input index.
    pub inputs: &'a [vk::AttachmentReference2<'a>],
    /// Attachments the subpass leaves alone but whose contents it keeps.
    pub preserve: &'a [u32],
    /// Views rendered with multiview, as a bit mask; 0 for none. Every
    /// subpass sets one, or none does.
    pub view_mask: u32,
}

impl<'a> SubpassDesc<'a> {
    /// A subpass writing `colors` and nothing else.
    pub fn colors(colors: &'a [vk::AttachmentReference2<'a>]) -> Self {
        Self {
            colors,
            ..Self::default()
        }
    }
}

/// How to create a [`super::RenderPass`].
#[derive(Clone, Copy, Debug)]
pub struct RenderPassDesc<'a> {
    /// Debug name, for tools and validation messages.
    pub name: &'a str,
    /// The attachments, which subpasses name by index.
    pub attachments: &'a [vk::AttachmentDescription2<'a>],
    /// The subpasses, in execution order.
    pub subpasses: &'a [SubpassDesc<'a>],
    /// How subpasses, and work outside the pass, order against each other.
    pub dependencies: &'a [vk::SubpassDependency2<'a>],
    /// Sets of views likely to be rendered alike, for multiview.
    pub correlated_view_masks: &'a [u32],
}
