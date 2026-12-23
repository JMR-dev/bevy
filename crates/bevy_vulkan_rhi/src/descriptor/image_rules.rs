//! Which image views and layouts each type of image descriptor can read. No
//! Vulkan calls.

use ash::vk;

use super::DescriptorError;

/// What a descriptor needs to know of the view written to it.
#[derive(Clone, Copy, Debug)]
pub(super) struct ViewFacts {
    pub aspects: vk::ImageAspectFlags,
    /// Whether each component reads itself.
    pub identity_swizzle: bool,
}

/// Checks a descriptor of `kind` can read `view` in `layout`.
pub(super) fn check_readable(
    kind: vk::DescriptorType,
    view: ViewFacts,
    layout: vk::ImageLayout,
) -> Result<(), DescriptorError> {
    let depth_stencil = vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL;
    let color = view.aspects.contains(vk::ImageAspectFlags::COLOR);
    let sampled = matches!(
        kind,
        vk::DescriptorType::SAMPLED_IMAGE | vk::DescriptorType::COMBINED_IMAGE_SAMPLER
    );
    let rules = [
        (
            !view.aspects.contains(depth_stencil),
            "descriptors read depth or stencil, not both",
        ),
        (
            sampled || view.identity_swizzle,
            "only sampled images can have a swizzle",
        ),
        (
            is_readable_layout(kind, layout),
            "this descriptor type can't read images in this layout",
        ),
        (
            !(color && is_depth_stencil_layout(layout)),
            "color images are never in depth or stencil layouts",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some((_, reason)) => Err(DescriptorError::Invalid(reason)),
        None => Ok(()),
    }
}

/// The layouts Vulkan lists for each image descriptor type.
fn is_readable_layout(kind: vk::DescriptorType, layout: vk::ImageLayout) -> bool {
    use vk::ImageLayout as L;
    let general = matches!(layout, L::GENERAL | L::SHARED_PRESENT_KHR);
    let read_only = matches!(
        layout,
        L::SHADER_READ_ONLY_OPTIMAL
            | L::READ_ONLY_OPTIMAL
            | L::ATTACHMENT_FEEDBACK_LOOP_OPTIMAL_EXT
    );
    match kind {
        vk::DescriptorType::STORAGE_IMAGE => general,
        vk::DescriptorType::INPUT_ATTACHMENT if layout == L::RENDERING_LOCAL_READ_KHR => true,
        _ => general || read_only || is_depth_stencil_layout(layout),
    }
}

/// Whether `layout` keeps depth or stencil readable, and holds nothing else.
fn is_depth_stencil_layout(layout: vk::ImageLayout) -> bool {
    use vk::ImageLayout as L;
    matches!(
        layout,
        L::DEPTH_STENCIL_READ_ONLY_OPTIMAL
            | L::DEPTH_READ_ONLY_STENCIL_ATTACHMENT_OPTIMAL
            | L::DEPTH_ATTACHMENT_STENCIL_READ_ONLY_OPTIMAL
            | L::DEPTH_READ_ONLY_OPTIMAL
            | L::STENCIL_READ_ONLY_OPTIMAL
    )
}
