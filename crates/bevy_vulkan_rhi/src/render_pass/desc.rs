//! What a render pass is made from: plain data, with nothing chained.
//! `super::raw` turns it into Vulkan's structs.

use ash::vk;

/// One attachment: its format and samples, what becomes of its contents,
/// and the layouts it starts and ends in.
///
/// Vulkan's own struct chains others through raw pointers, which safe code
/// could leave dangling, so render passes don't take it:
///
/// ```compile_fail,E0308
/// # use {ash::vk, bevy_vulkan_rhi::render_pass::AttachmentDesc};
/// let attachment: AttachmentDesc = vk::AttachmentDescription2::default();
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachmentDesc {
    /// The format of the image view.
    pub format: vk::Format,
    /// Samples per pixel: one count.
    pub samples: vk::SampleCountFlags,
    /// What happens to the color or depth before the first subpass that
    /// uses the attachment.
    pub load_op: vk::AttachmentLoadOp,
    /// What happens to the color or depth after the last such subpass.
    pub store_op: vk::AttachmentStoreOp,
    /// As `load_op`, for the stencil.
    pub stencil_load_op: vk::AttachmentLoadOp,
    /// As `store_op`, for the stencil.
    pub stencil_store_op: vk::AttachmentStoreOp,
    /// The layout the image is in when the pass begins.
    pub initial_layout: vk::ImageLayout,
    /// The layout the pass leaves the image in.
    pub final_layout: vk::ImageLayout,
    /// The first and last layouts of the stencil, when they differ from the
    /// ones above.
    pub stencil_layouts: Option<(vk::ImageLayout, vk::ImageLayout)>,
    /// Whether the attachment shares memory with another of the pass.
    pub may_alias: bool,
}

impl AttachmentDesc {
    /// An attachment of `format`, with one sample, left in `final_layout`.
    /// Its old contents are discarded, and its color or depth is stored.
    pub fn new(format: vk::Format, final_layout: vk::ImageLayout) -> Self {
        Self {
            format,
            samples: vk::SampleCountFlags::TYPE_1,
            load_op: vk::AttachmentLoadOp::DONT_CARE,
            store_op: vk::AttachmentStoreOp::STORE,
            stencil_load_op: vk::AttachmentLoadOp::DONT_CARE,
            stencil_store_op: vk::AttachmentStoreOp::DONT_CARE,
            initial_layout: vk::ImageLayout::UNDEFINED,
            final_layout,
            stencil_layouts: None,
            may_alias: false,
        }
    }
}

/// A subpass's use of one attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachmentReference {
    /// The attachment's index in the pass, or `ATTACHMENT_UNUSED`.
    pub attachment: u32,
    /// The layout the image is in during the subpass.
    pub layout: vk::ImageLayout,
    /// The aspects an input attachment is read through. Other uses ignore
    /// them.
    pub aspects: vk::ImageAspectFlags,
    /// The stencil's layout, when it differs from `layout`.
    pub stencil_layout: Option<vk::ImageLayout>,
}

impl AttachmentReference {
    /// No attachment, leaving a gap in a list of them.
    pub const UNUSED: Self = Self {
        attachment: vk::ATTACHMENT_UNUSED,
        layout: vk::ImageLayout::UNDEFINED,
        aspects: vk::ImageAspectFlags::empty(),
        stencil_layout: None,
    };

    /// `attachment` in `layout`, for any use but as an input.
    pub fn new(attachment: u32, layout: vk::ImageLayout) -> Self {
        Self {
            attachment,
            layout,
            ..Self::UNUSED
        }
    }
}

/// How work in one subpass waits for work in another, or in the same one.
/// `SUBPASS_EXTERNAL` stands for work outside the pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubpassDependency {
    /// The subpass waited for.
    pub src_subpass: u32,
    /// The subpass that waits.
    pub dst_subpass: u32,
    /// The stages waited for.
    pub src_stages: vk::PipelineStageFlags2,
    /// The writes made available.
    pub src_accesses: vk::AccessFlags2,
    /// The stages that wait.
    pub dst_stages: vk::PipelineStageFlags2,
    /// The accesses the writes are made visible to.
    pub dst_accesses: vk::AccessFlags2,
    /// Whether the dependency is by region, by view or by device.
    pub flags: vk::DependencyFlags,
    /// With `VIEW_LOCAL`, which view each view waits for, relative to it.
    pub view_offset: i32,
}

/// One subpass: the attachments it reads and writes.
#[derive(Clone, Copy, Debug, Default)]
pub struct SubpassDesc<'a> {
    /// Color attachments, by location.
    pub colors: &'a [AttachmentReference],
    /// Where each color resolves to; empty for none, else one per color.
    pub resolves: &'a [AttachmentReference],
    /// The depth/stencil attachment, if any.
    pub depth_stencil: Option<AttachmentReference>,
    /// Input attachments, by input index.
    pub inputs: &'a [AttachmentReference],
    /// Attachments the subpass leaves alone but whose contents it keeps.
    /// Each needs a dependency from an earlier subpass that uses or
    /// preserves it.
    pub preserve: &'a [u32],
    /// Views rendered with multiview, as a bit mask; 0 for none. Every
    /// subpass sets one, or none does.
    pub view_mask: u32,
}

impl<'a> SubpassDesc<'a> {
    /// A subpass writing `colors` and nothing else.
    pub fn colors(colors: &'a [AttachmentReference]) -> Self {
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
    pub attachments: &'a [AttachmentDesc],
    /// The subpasses, in execution order.
    pub subpasses: &'a [SubpassDesc<'a>],
    /// How subpasses, and work outside the pass, order against each other.
    pub dependencies: &'a [SubpassDependency],
    /// Sets of views likely to be rendered alike, for multiview.
    pub correlated_view_masks: &'a [u32],
}
