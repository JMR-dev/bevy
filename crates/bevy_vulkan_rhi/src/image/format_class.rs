//! Which formats can stand in for each other in views and copies. No
//! Vulkan calls.

use ash::vk;

use super::format::is_compressed;
use crate::capabilities::format_info::format_info;

/// Whether an image, or one plane, of `format` can be viewed as `view`:
/// they share a compatibility class or, with `as_texels`, `view` holds each
/// of the format's compressed blocks in one texel.
pub(super) fn viewable_as(format: vk::Format, view: vk::Format, as_texels: bool) -> bool {
    let (Some(viewed), Some(viewing)) = (format_info(format), format_info(view)) else {
        return false;
    };
    let block_as_texel = as_texels && !is_compressed(view) && one_size(format, view);
    viewed.class == viewing.class || block_as_texel
}

/// Whether a texel or block of each format takes as many bytes.
pub(super) fn one_size(a: vk::Format, b: vk::Format) -> bool {
    let size = |format| format_info(format).map(|info| info.block_size);
    size(a).is_some() && size(a) == size(b)
}

/// Whether a block of each format holds as many texels each way.
pub(super) fn one_shape(a: vk::Format, b: vk::Format) -> bool {
    let extent = |format| format_info(format).map(|info| info.block_extent);
    extent(a).is_some() && extent(a) == extent(b)
}

/// The formats each plane of `format` is compatible with; none unless it's
/// multi-planar.
pub(super) fn plane_formats(format: vk::Format) -> &'static [vk::Format] {
    format_info(format).map_or(&[], |info| info.planes)
}
