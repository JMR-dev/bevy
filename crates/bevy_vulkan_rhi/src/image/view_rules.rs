//! What an image view must agree on with its image. No Vulkan calls.

use ash::vk;

use super::drm_rules::features_for_usage;
use super::format::{chroma_divisor, is_compressed, needs_conversion, viewable};
use super::format_class::{plane_formats, viewable_as};
use super::range_rules::{covered, has_aspect, planes};
use super::shape_rules::first_broken;
use super::{ImageError, ImageViewDesc};
use crate::capabilities::format_info::format_info;
use crate::sparse::mip_extent;

/// What views, clears and host copies of an image have to fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// What a view's YCbCr conversion, or lack of one, has to fit.
#[derive(Clone, Copy, Debug)]
pub(super) struct ConvertedView {
    pub format: vk::Format,
    pub usage: vk::ImageUsageFlags,
    pub identity_swizzle: bool,
    /// The format its conversion is for, if it has one.
    pub conversion: Option<vk::Format>,
}

/// Checks `view` has a conversion if it needs one, and one that fits it, on
/// a device that samples RGBA10X6 without one if `plain_rgba10x6`.
pub(super) fn check_conversion(
    view: &ConvertedView,
    plain_rgba10x6: bool,
) -> Result<(), ImageError> {
    let sampled = view.usage.contains(vk::ImageUsageFlags::SAMPLED);
    let converted = view.conversion.is_some();
    // `formatRgba10x6WithoutYCbCrSampler` lets this one be sampled plainly.
    let optional = plain_rgba10x6 && view.format == vk::Format::R10X6G10X6B10X6A10X6_UNORM_4PACK16;
    first_broken(&[
        (
            converted || !sampled || optional || !needs_conversion(view.format),
            "sampled views in a YCbCr format need a conversion",
        ),
        (
            !converted || view.identity_swizzle,
            "a view with a YCbCr conversion can't have a swizzle",
        ),
        (
            view.conversion.is_none_or(|format| format == view.format),
            "a view's YCbCr conversion is for the view's format",
        ),
    ])
}

/// What a device allows of views beyond the least.
#[derive(Clone, Copy, Debug)]
pub(super) struct ViewSupport {
    /// `imageCubeArray`.
    pub cube_arrays: bool,
    /// `blockTexelViewCompatibleMultipleLayers`, of `maintenance6`.
    pub block_layers: bool,
}

/// Checks `desc`'s type, range, format and usage against `image`, on a
/// device with `support`.
pub(super) fn check_view(
    image: &ImageFacts<'_>,
    desc: &ImageViewDesc<'_>,
    support: ViewSupport,
) -> Result<(), ImageError> {
    let blocks = viewed_blocks(image, desc);
    let rules = [
        (
            support.cube_arrays || desc.view_type != vk::ImageViewType::CUBE_ARRAY,
            "cube array views need the imageCubeArray feature",
        ),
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
            blocks.is_none_or(|(levels, _)| levels == 1),
            "a view of compressed blocks as texels has one level",
        ),
        (
            support.block_layers || blocks.is_none_or(|(_, layers)| layers == 1),
            "the device views compressed blocks as texels one layer at a time",
        ),
        (
            usage_fits(image.usage, desc.usage.unwrap_or(image.usage)),
            "the view's usage isn't one the image has and views can use",
        ),
        (
            swizzle_is_defined(desc.components),
            "a view's swizzle isn't one Vulkan defines",
        ),
    ];
    first_broken(&rules)
}

/// Checks a view can be used as `usage` says, in a format that has `features`
/// with the image's tiling.
pub(super) fn check_view_features(
    usage: vk::ImageUsageFlags,
    mut features: vk::FormatFeatureFlags2,
) -> Result<(), ImageError> {
    let copies = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    if features.contains(vk::FormatFeatureFlags2::LINEAR_COLOR_ATTACHMENT_NV) {
        features |= vk::FormatFeatureFlags2::COLOR_ATTACHMENT;
    }
    first_broken(&[(
        features.contains(features_for_usage(usage & !copies)),
        "the device can't use the view's format as the view's usage says",
    )])
}

/// Checks a view of a shading rate image is flat, and covers one layer
/// unless the device has `layered` shading rate attachments. Where they are
/// `nvidia`'s, by the `shadingRateImage` feature, they have one format.
pub(super) fn check_rate_view(
    image: &ImageFacts<'_>,
    desc: &ImageViewDesc<'_>,
    layered: bool,
    nvidia: bool,
) -> Result<(), ImageError> {
    use vk::ImageViewType as V;
    let rates = vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR;
    let flat = matches!(desc.view_type, V::TYPE_2D | V::TYPE_2D_ARRAY);
    let attached = desc.usage.unwrap_or(image.usage).contains(rates);
    let one_layer = covered_range(image, desc).is_some_and(|(_, layers)| layers == 1);
    first_broken(&[
        (
            flat || !image.usage.contains(rates),
            "views of shading rate images are 2D or 2D arrays",
        ),
        (
            layered || one_layer || !attached,
            "the device's shading rate attachments have one layer",
        ),
        (
            !nvidia || !image.usage.contains(rates) || desc.format == vk::Format::R8_UINT,
            "views of NVIDIA's shading rate images are R8_UINT",
        ),
    ])
}

fn swizzle_is_defined(components: vk::ComponentMapping) -> bool {
    let defined = vk::ComponentSwizzle::IDENTITY..=vk::ComponentSwizzle::A;
    let vk::ComponentMapping { r, g, b, a } = components;
    [r, g, b, a].iter().all(|read| defined.contains(read))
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

/// Whether the view's layers are slices of a 3D image.
fn views_slices(image: &ImageFacts<'_>, desc: &ImageViewDesc<'_>) -> bool {
    image.image_type == vk::ImageType::TYPE_3D && desc.view_type != vk::ImageViewType::TYPE_3D
}

/// How many levels and layers the view covers, or `None` if any aren't the
/// image's. The layers of a 2D view of a 3D image are one level's slices.
fn covered_range(image: &ImageFacts<'_>, desc: &ImageViewDesc<'_>) -> Option<(u32, u32)> {
    let range = desc.range;
    let total_layers = if views_slices(image, desc) {
        mip_extent(image.extent, range.base_mip_level).depth
    } else {
        image.array_layers
    };
    let levels = covered(range.base_mip_level, range.level_count, image.mip_levels)?;
    let layers = covered(range.base_array_layer, range.layer_count, total_layers)?;
    Some((levels, layers))
}

/// Whether the view's levels and layers are the image's, and as many as its
/// type takes.
fn range_fits(image: &ImageFacts<'_>, desc: &ImageViewDesc<'_>) -> bool {
    use vk::ImageViewType as V;
    let Some((levels, layers)) = covered_range(image, desc) else {
        return false;
    };
    let layers_fit = match desc.view_type {
        V::TYPE_1D | V::TYPE_2D | V::TYPE_3D => layers == 1,
        V::CUBE => layers == 6,
        V::CUBE_ARRAY => layers.is_multiple_of(6),
        _ => true,
    };
    layers_fit && (!views_slices(image, desc) || levels == 1)
}

/// Whether the view may read the image, or its one plane, as its format.
fn format_fits(image: &ImageFacts<'_>, desc: &ImageViewDesc<'_>) -> bool {
    let has = |flag| image.flags.contains(flag);
    let plane = planes(image.format)
        .iter()
        .position(|&plane| plane == desc.range.aspect_mask);
    let viewed = match plane {
        Some(plane) => plane_formats(image.format)[plane],
        None => image.format,
    };
    let as_texels = has(vk::ImageCreateFlags::BLOCK_TEXEL_VIEW_COMPATIBLE);
    let same = desc.format == image.format && plane.is_none();
    let listed = image.view_formats.is_empty() || image.view_formats.contains(&desc.format);
    let other =
        has(vk::ImageCreateFlags::MUTABLE_FORMAT) && viewable_as(viewed, desc.format, as_texels);
    listed && (same || other)
}

/// The levels and layers in which the view reads a compressed image's blocks as
/// texels, if it does.
fn viewed_blocks(image: &ImageFacts<'_>, desc: &ImageViewDesc<'_>) -> Option<(u32, u32)> {
    let as_texels = is_compressed(image.format) && !is_compressed(desc.format);
    covered_range(image, desc).filter(|_| as_texels)
}

/// The size of the first level in `range`, in the texels a view of `image`
/// as `format` reads: a compressed image's blocks when `format` isn't
/// compressed, and a chroma plane's own texels.
pub(super) fn viewed_extent(
    image: &ImageFacts<'_>,
    format: vk::Format,
    range: &vk::ImageSubresourceRange,
) -> vk::Extent3D {
    let [width, height, depth] = image_texels_per_view_texel(image.format, format, range);
    let level = mip_extent(image.extent, range.base_mip_level);
    vk::Extent3D {
        width: level.width.div_ceil(width),
        height: level.height.div_ceil(height),
        depth: level.depth.div_ceil(depth),
    }
}

/// How many texels of an image of `image` format, across, down and deep,
/// one texel of a view as `view` format covers.
fn image_texels_per_view_texel(
    image: vk::Format,
    view: vk::Format,
    range: &vk::ImageSubresourceRange,
) -> [u32; 3] {
    let chroma = vk::ImageAspectFlags::PLANE_1 | vk::ImageAspectFlags::PLANE_2;
    if range.aspect_mask.intersects(chroma) {
        let (width, height) = chroma_divisor(image);
        return [width, height, 1];
    }
    let as_texels = is_compressed(image) && !is_compressed(view);
    format_info(image)
        .filter(|_| as_texels)
        .map_or([1; 3], |info| info.block_extent.map(u32::from))
}

fn usage_fits(image: vk::ImageUsageFlags, view: vk::ImageUsageFlags) -> bool {
    image.contains(view) && viewable(view)
}
