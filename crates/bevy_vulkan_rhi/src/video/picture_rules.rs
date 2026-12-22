//! Rules for the pictures video coding reads and writes. No Vulkan calls.

use ash::vk;

use crate::commands::CommandError;

/// Checks the images a scope's reference pictures lie in are one image,
/// unless the profile's `flags` allow separate ones.
pub(crate) fn check_reference_images(
    flags: vk::VideoCapabilityFlagsKHR,
    images: &[vk::Image],
) -> Result<(), CommandError> {
    let separate = flags.contains(vk::VideoCapabilityFlagsKHR::SEPARATE_REFERENCE_IMAGES);
    if separate || images.windows(2).all(|pair| pair[0] == pair[1]) {
        return Ok(());
    }
    Err(CommandError::Invalid(
        "reference pictures share one image unless the profile allows separate ones",
    ))
}
