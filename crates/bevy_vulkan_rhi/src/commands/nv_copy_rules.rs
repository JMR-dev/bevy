//! Rules for NVIDIA's indirect memory copies (`VK_NV_copy_memory_indirect`):
//! where the copy commands sit, which queues may record them, and where
//! copies to an image land. No Vulkan calls.

use ash::vk;

use super::queue_rules::GRAPHICS;
use super::CommandError;
use crate::sparse::mip_extent;

/// Bytes in a `VkCopyMemoryIndirectCommandNV`.
pub(crate) const COPY_MEMORY: u32 = 24;
/// Bytes in a `VkCopyMemoryToImageIndirectCommandNV`.
pub(crate) const COPY_MEMORY_TO_IMAGE: u32 = 56;

/// Checks commands of `command_size` bytes start on 4 bytes at `address`,
/// `stride` bytes apart.
pub(crate) fn check_copy_commands(
    address: vk::DeviceAddress,
    stride: u32,
    command_size: u32,
) -> Result<(), CommandError> {
    if !address.is_multiple_of(4) {
        return Err(CommandError::Misaligned(
            "indirect copy commands start on 4 bytes",
        ));
    }
    if !stride.is_multiple_of(4) || stride < command_size {
        return Err(CommandError::Misaligned(
            "the stride is a multiple of 4 holding a whole copy command",
        ));
    }
    Ok(())
}

/// Checks a family with `family` flags is among the `supported` queues.
pub(crate) fn check_copy_queue(
    supported: vk::QueueFlags,
    family: vk::QueueFlags,
) -> Result<(), CommandError> {
    if family.intersects(supported) {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "indirect copies record on the queues supportedQueues names",
        ))
    }
}

/// The parts of an image a copy may write.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ImageBounds {
    pub image_type: vk::ImageType,
    pub depth: u32,
    pub mip_levels: u32,
    pub array_layers: u32,
    pub aspects: vk::ImageAspectFlags,
    pub samples: vk::SampleCountFlags,
    pub flags: vk::ImageCreateFlags,
}

/// Checks each copy's target lies inside the image, which is in a layout
/// copies may write.
pub(crate) fn check_image_targets(
    targets: &[vk::ImageSubresourceLayers],
    layout: vk::ImageLayout,
    bounds: &ImageBounds,
) -> Result<(), CommandError> {
    let writable = matches!(
        layout,
        vk::ImageLayout::TRANSFER_DST_OPTIMAL | vk::ImageLayout::GENERAL
    );
    let checks = [
        (
            writable,
            "indirect copies write images in TRANSFER_DST_OPTIMAL or GENERAL",
        ),
        (
            bounds.samples == vk::SampleCountFlags::TYPE_1,
            "indirect copies write single-sampled images",
        ),
        (
            !bounds.flags.contains(vk::ImageCreateFlags::SUBSAMPLED_EXT),
            "indirect copies don't write subsampled images",
        ),
        (
            !targets.is_empty(),
            "an indirect image copy copies something",
        ),
        (
            targets.iter().all(|target| inside(target, bounds)),
            "each copy targets mips, layers and one aspect the image has",
        ),
    ];
    match checks.iter().find(|(ok, _)| !ok) {
        Some((_, reason)) => Err(CommandError::Invalid(reason)),
        None => Ok(()),
    }
}

/// How many layers copies can name in `level`: the slices of a 3D image, or
/// else its layers.
fn layers_in(level: u32, bounds: &ImageBounds) -> u32 {
    if bounds.image_type != vk::ImageType::TYPE_3D {
        return bounds.array_layers;
    }
    let depth = bounds.depth;
    mip_extent(vk::Extent3D::default().depth(depth), level).depth
}

fn inside(target: &vk::ImageSubresourceLayers, bounds: &ImageBounds) -> bool {
    let layers_end = u64::from(target.base_array_layer) + u64::from(target.layer_count);
    target.mip_level < bounds.mip_levels
        && target.layer_count > 0
        && layers_end <= u64::from(layers_in(target.mip_level, bounds))
        && target.aspect_mask.as_raw().is_power_of_two()
        && bounds.aspects.contains(target.aspect_mask)
}

/// Checks a queue family with `family` flags may write the aspects
/// `targets` name: depth and stencil need a graphics queue.
pub(crate) fn check_target_queue(
    targets: &[vk::ImageSubresourceLayers],
    family: vk::QueueFlags,
) -> Result<(), CommandError> {
    let depth_stencil = vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL;
    let needs_graphics = targets
        .iter()
        .any(|target| target.aspect_mask.intersects(depth_stencil));
    if needs_graphics && !family.contains(GRAPHICS) {
        return Err(CommandError::WrongQueue(GRAPHICS));
    }
    Ok(())
}
