//! Rules for NVIDIA's indirect memory copies (`VK_NV_copy_memory_indirect`):
//! where the copy commands sit, which queues may record them, and where
//! copies to an image land. No Vulkan calls.

use ash::vk;

use super::CommandError;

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
    pub mip_levels: u32,
    pub array_layers: u32,
    pub aspects: vk::ImageAspectFlags,
    pub samples: vk::SampleCountFlags,
}

/// Checks each copy's target lies inside the image, which is in a layout
/// copies may write.
pub(crate) fn check_image_targets(
    targets: &[vk::ImageSubresourceLayers],
    layout: vk::ImageLayout,
    bounds: &ImageBounds,
) -> Result<(), CommandError> {
    if !matches!(
        layout,
        vk::ImageLayout::TRANSFER_DST_OPTIMAL | vk::ImageLayout::GENERAL
    ) {
        return Err(CommandError::Invalid(
            "indirect copies write images in TRANSFER_DST_OPTIMAL or GENERAL",
        ));
    }
    if bounds.samples != vk::SampleCountFlags::TYPE_1 {
        return Err(CommandError::Invalid(
            "indirect copies write single-sampled images",
        ));
    }
    if targets.is_empty() {
        return Err(CommandError::Invalid(
            "an indirect image copy copies something",
        ));
    }
    if targets.iter().all(|target| inside(target, bounds)) {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "each copy targets mips, layers and one aspect the image has",
        ))
    }
}

fn inside(target: &vk::ImageSubresourceLayers, bounds: &ImageBounds) -> bool {
    let layers_end = u64::from(target.base_array_layer) + u64::from(target.layer_count);
    target.mip_level < bounds.mip_levels
        && target.layer_count > 0
        && layers_end <= u64::from(bounds.array_layers)
        && target.aspect_mask.as_raw().is_power_of_two()
        && bounds.aspects.contains(target.aspect_mask)
}
