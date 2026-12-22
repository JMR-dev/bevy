//! What an image view must agree on with its image. No Vulkan calls.

use ash::vk;

use super::format::{aspects, plane_count};
use super::range_rules::{covered, has_aspect, planes};
use super::{ImageError, ImageViewDesc};
use crate::sparse::mip_extent;

/// Usages that only copy an image: one with no others can't be viewed.
const VIEWLESS: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::TRANSFER_SRC.as_raw()
        | vk::ImageUsageFlags::TRANSFER_DST.as_raw()
        | vk::ImageUsageFlags::HOST_TRANSFER_EXT.as_raw(),
);

/// What views and host copies of an image have to fit.
#[derive(Clone, Copy, Debug)]
pub(super) struct ImageFacts<'a> {
    pub image_type: vk::ImageType,
    pub format: vk::Format,
    pub extent: vk::Extent3D,
    pub mip_levels: u32,
    pub array_layers: u32,
    pub samples: vk::SampleCountFlags,
    pub usage: vk::ImageUsageFlags,
    pub flags: vk::ImageCreateFlags,
    pub view_formats: &'a [vk::Format],
}

/// Checks `desc`'s type, range, format and usage against `image`.
pub(super) fn check_view(
    image: &ImageFacts<'_>,
    desc: &ImageViewDesc<'_>,
) -> Result<(), ImageError> {
    let rules = [
        (
            type_fits(image, desc.view_type),
            "the view's type doesn't fit the image's type, flags and samples",
        ),
        (
            has_aspect(image.format, desc.range.aspect_mask),
            "the image's format lacks the view's aspects",
        ),
        (
            range_fits(image, desc),
            "the view's levels and layers don't fit the image or the view's type",
        ),
        (
            format_fits(image, desc),
            "the image can't be viewed in this format",
        ),
        (
            usage_fits(image.usage, desc.usage.unwrap_or(image.usage)),
            "the view's usage isn't one the image has and views can use",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some((_, reason)) => Err(ImageError::Invalid(reason)),
        None => Ok(()),
    }
}

fn type_fits(image: &ImageFacts<'_>, view_type: vk::ImageViewType) -> bool {
    use vk::{ImageCreateFlags as F, ImageType as I, ImageViewType as V};
    let slices = F::TYPE_2D_ARRAY_COMPATIBLE;
    let one_slice = slices | F::TYPE_2D_VIEW_COMPATIBLE_EXT;
    let fits = match (view_type, image.image_type) {
        (V::TYPE_1D | V::TYPE_1D_ARRAY, I::TYPE_1D)
        | (V::TYPE_2D | V::TYPE_2D_ARRAY, I::TYPE_2D)
        | (V::TYPE_3D, I::TYPE_3D) => true,
        (V::TYPE_2D, I::TYPE_3D) => image.flags.intersects(one_slice),
        (V::TYPE_2D_ARRAY, I::TYPE_3D) => image.flags.contains(slices),
        (V::CUBE | V::CUBE_ARRAY, I::TYPE_2D) => image.flags.contains(F::CUBE_COMPATIBLE),
        _ => false,
    };
    let flat = matches!(view_type, V::TYPE_2D | V::TYPE_2D_ARRAY);
    fits && (flat || image.samples == vk::SampleCountFlags::TYPE_1)
}

/// Whether the view's levels and layers are the image's, and as many as its
/// type takes. The layers of a 2D view of a 3D image are one level's slices.
fn range_fits(image: &ImageFacts<'_>, desc: &ImageViewDesc<'_>) -> bool {
    use vk::ImageViewType as V;
    let range = desc.range;
    let slices = image.image_type == vk::ImageType::TYPE_3D && desc.view_type != V::TYPE_3D;
    let total_layers = if slices {
        mip_extent(image.extent, range.base_mip_level).depth
    } else {
        image.array_layers
    };
    let levels = covered(range.base_mip_level, range.level_count, image.mip_levels);
    let layers = covered(range.base_array_layer, range.layer_count, total_layers);
    let (Some(levels), Some(layers)) = (levels, layers) else {
        return false;
    };
    let layers_fit = match desc.view_type {
        V::TYPE_1D | V::TYPE_2D | V::TYPE_3D => layers == 1,
        V::CUBE => layers == 6,
        V::CUBE_ARRAY => layers.is_multiple_of(6),
        _ => true,
    };
    layers_fit && (!slices || levels == 1)
}

/// Whether the view may read the image as its format. That the two formats
/// of a mutable image are compatible isn't checked, past telling color from
/// depth and stencil.
fn format_fits(image: &ImageFacts<'_>, desc: &ImageViewDesc<'_>) -> bool {
    let color = vk::ImageAspectFlags::COLOR;
    let mutable = image.flags.contains(vk::ImageCreateFlags::MUTABLE_FORMAT);
    let one_plane = planes(image.format).contains(&desc.range.aspect_mask);
    let reinterpretable = if one_plane {
        plane_count(desc.format) == 1
    } else {
        plane_count(image.format) == 1 && aspects(image.format) == color
    };
    let same = desc.format == image.format && !one_plane;
    let listed = image.view_formats.is_empty() || image.view_formats.contains(&desc.format);
    let other = mutable && reinterpretable && aspects(desc.format) == color;
    listed && (same || other)
}

fn usage_fits(image: vk::ImageUsageFlags, view: vk::ImageUsageFlags) -> bool {
    image.contains(view) && !VIEWLESS.contains(view)
}
