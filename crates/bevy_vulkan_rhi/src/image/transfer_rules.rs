//! What clears, copies, blits, resolves and barriers must agree on with their
//! images' formats, levels and layers. No Vulkan calls.

use ash::vk;

use super::format::{aspects, is_compressed, needs_conversion, plane_count};
use super::format_class::{one_shape, one_size, plane_formats, viewable_as};
use super::host_copy_rules::check_transition;
use super::range_rules::planes;
use super::shape_rules::first_broken;
use super::view_rules::ImageFacts;
use super::{Image, ImageError};
use crate::capabilities::format_info::format_info;

const COLOR: vk::ImageAspectFlags = vk::ImageAspectFlags::COLOR;

impl Image {
    /// Checks a color clear of `ranges` fits the image.
    pub(crate) fn check_color_clear(
        &self,
        ranges: &[vk::ImageSubresourceRange],
    ) -> Result<(), ImageError> {
        check_color_clear(&self.facts(), ranges)
    }

    /// Checks a depth/stencil clear of `ranges` fits the image.
    pub(crate) fn check_depth_clear(
        &self,
        ranges: &[vk::ImageSubresourceRange],
    ) -> Result<(), ImageError> {
        check_depth_clear(&self.facts(), ranges)
    }

    /// Checks a barrier's `range` is in the image.
    pub(crate) fn check_barrier_range(
        &self,
        range: vk::ImageSubresourceRange,
    ) -> Result<(), ImageError> {
        check_transition(&self.facts(), range)
    }
}

/// Checks `ranges` are color ones `image` has, in a format color clears take.
pub(super) fn check_color_clear(
    image: &ImageFacts<'_>,
    ranges: &[vk::ImageSubresourceRange],
) -> Result<(), ImageError> {
    let format = image.format;
    let two_wide_components = 16;
    first_broken(&[
        (
            aspects(format) == COLOR && !is_compressed(format) && !needs_conversion(format),
            "color clears take uncompressed color images",
        ),
        (
            format_info(format).is_some_and(|info| info.block_size <= two_wide_components),
            "color clears take no more than two 64-bit components",
        ),
    ])?;
    check_ranges(image, ranges)
}

/// Checks `ranges` are depth or stencil ones `image` has.
pub(super) fn check_depth_clear(
    image: &ImageFacts<'_>,
    ranges: &[vk::ImageSubresourceRange],
) -> Result<(), ImageError> {
    first_broken(&[(
        aspects(image.format) != COLOR,
        "depth and stencil clears take images with either",
    )])?;
    check_ranges(image, ranges)
}

fn check_ranges(
    image: &ImageFacts<'_>,
    ranges: &[vk::ImageSubresourceRange],
) -> Result<(), ImageError> {
    ranges
        .iter()
        .try_for_each(|&range| check_transition(image, range))
}

/// Checks an image of `src` can copy `regions` to one of `dst`.
pub(crate) fn check_copy(
    src: vk::Format,
    dst: vk::Format,
    regions: &[vk::ImageCopy2<'_>],
) -> Result<(), ImageError> {
    regions.iter().try_for_each(|region| {
        let from = (src, region.src_subresource.aspect_mask);
        let to = (dst, region.dst_subresource.aspect_mask);
        check_copied_aspects(from, to)?;
        check_copied_formats(from, to)
    })
}

/// Checks a copy between two formats' aspects names ones that go together.
fn check_copied_aspects(
    (src, src_aspect): (vk::Format, vk::ImageAspectFlags),
    (dst, dst_aspect): (vk::Format, vk::ImageAspectFlags),
) -> Result<(), ImageError> {
    let planar = |format| plane_count(format) > 1;
    let aspects_fit = if planar(src) || planar(dst) {
        (planar(src) || src_aspect == COLOR) && (planar(dst) || dst_aspect == COLOR)
    } else {
        src_aspect == dst_aspect
    };
    first_broken(&[
        (
            copied_aspect(src, src_aspect) && copied_aspect(dst, dst_aspect),
            "a copied region names aspects of its images, one plane at a time",
        ),
        (
            aspects_fit,
            "a copy's aspects match, or are color opposite a plane",
        ),
    ])
}

/// Whether a copy can name `aspect` of `format`.
fn copied_aspect(format: vk::Format, aspect: vk::ImageAspectFlags) -> bool {
    if plane_count(format) > 1 {
        planes(format).contains(&aspect)
    } else {
        !aspect.is_empty() && aspects(format).contains(aspect)
    }
}

/// Checks the texels or blocks of two formats' aspects can be copied from
/// one to the other. The aspects are ones the formats have.
fn check_copied_formats(
    (src, src_aspect): (vk::Format, vk::ImageAspectFlags),
    (dst, dst_aspect): (vk::Format, vk::ImageAspectFlags),
) -> Result<(), ImageError> {
    let src_plane = plane_format(src, src_aspect);
    let dst_plane = plane_format(dst, dst_aspect);
    let color = aspects(src) == COLOR && aspects(dst) == COLOR;
    let fits = if src_plane.is_some() || dst_plane.is_some() {
        viewable_as(src_plane.unwrap_or(src), dst_plane.unwrap_or(dst), false)
    } else {
        one_size(src, dst)
    };
    first_broken(&[
        (
            color || src == dst,
            "depth and stencil copy between images of one format",
        ),
        (fits, "copies need texels or blocks of one size"),
        (
            !is_compressed(src) || !is_compressed(dst) || one_shape(src, dst),
            "copies between compressed formats need blocks of one shape",
        ),
    ])
}

/// The format of the plane of `format` that `aspect` names, if it's one.
pub(super) fn plane_format(format: vk::Format, aspect: vk::ImageAspectFlags) -> Option<vk::Format> {
    let plane = planes(format).iter().position(|&plane| plane == aspect)?;
    plane_formats(format).get(plane).copied()
}

/// Checks an image of `src` can be blitted to one of `dst` with `filter`.
pub(crate) fn check_blit(
    src: vk::Format,
    dst: vk::Format,
    filter: vk::Filter,
) -> Result<(), ImageError> {
    let integers = |format| format_info(format).map(|info| info.integers);
    let color = aspects(src) == COLOR && aspects(dst) == COLOR;
    first_broken(&[
        (
            !needs_conversion(src) && !needs_conversion(dst),
            "blits don't take formats that need a YCbCr conversion",
        ),
        (
            color || src == dst,
            "depth and stencil blit between images of one format",
        ),
        (
            color || filter == vk::Filter::NEAREST,
            "depth and stencil blit with the nearest filter",
        ),
        (
            integers(src) == integers(dst),
            "blits don't convert to or from integers",
        ),
    ])
}

/// The feature the source's format needs to be blitted with `filter`, and its
/// name, if it needs one.
pub(crate) fn filter_feature(
    filter: vk::Filter,
    source: vk::ImageType,
) -> Result<Option<(vk::FormatFeatureFlags2, &'static str)>, ImageError> {
    use vk::FormatFeatureFlags2 as Features;
    match filter {
        vk::Filter::NEAREST => Ok(None),
        vk::Filter::LINEAR => Ok(Some((
            Features::SAMPLED_IMAGE_FILTER_LINEAR,
            "SAMPLED_IMAGE_FILTER_LINEAR",
        ))),
        vk::Filter::CUBIC_EXT if source == vk::ImageType::TYPE_2D => Ok(Some((
            Features::SAMPLED_IMAGE_FILTER_CUBIC,
            "SAMPLED_IMAGE_FILTER_CUBIC",
        ))),
        vk::Filter::CUBIC_EXT => Err(ImageError::Invalid("cubic blits read 2D images")),
        _ => Err(ImageError::Invalid("blits filter nearest, linear or cubic")),
    }
}

/// Checks an image of `src` can be resolved into one of `dst`. Resolves of
/// depth and stencil need `maintenance10`, which isn't wrapped.
pub(crate) fn check_resolve(src: vk::Format, dst: vk::Format) -> Result<(), ImageError> {
    first_broken(&[
        (src == dst, "resolves need images of one format"),
        (
            aspects(src) == COLOR,
            "resolves outside a render pass take color images",
        ),
    ])
}
