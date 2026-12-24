//! When filters can be cubic. No Vulkan calls.

use ash::vk;

use super::desc::SamplerError;

/// Which of the extensions with cubic filtering are on.
#[derive(Clone, Copy, Debug)]
pub(super) struct CubicFiltering {
    /// `VK_EXT_filter_cubic`.
    pub ext: bool,
    /// `VK_IMG_filter_cubic`, which only averages texels.
    pub img: bool,
}

/// Checks the extensions on allow `filters`, which take the least or
/// greatest texel if `min_or_max`.
pub(super) fn check_cubic(
    filters: &[vk::Filter],
    min_or_max: bool,
    enabled: CubicFiltering,
) -> Result<(), SamplerError> {
    if enabled.ext || !filters.contains(&vk::Filter::CUBIC_EXT) {
        return Ok(());
    }
    if !enabled.img {
        return Err(SamplerError::Invalid(
            "cubic filters need VK_EXT_filter_cubic or VK_IMG_filter_cubic",
        ));
    }
    if min_or_max {
        return Err(SamplerError::Invalid(
            "cubic min or max filtering needs VK_EXT_filter_cubic",
        ));
    }
    Ok(())
}
