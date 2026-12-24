//! What the regions of copies, blits and resolves must agree on with both their
//! images. The formats fit already. No Vulkan calls.

use ash::vk;

use super::format::aspects;
use super::region_rules::{check_box, check_written_box, level_size, named_layers};
use super::shape_rules::first_broken;
use super::view_rules::ImageFacts;
use super::{Image, ImageError};

const COLOR: vk::ImageAspectFlags = vk::ImageAspectFlags::COLOR;

impl Image {
    /// Checks each of `regions` lies in this image and in `dst`, to copy it
    /// there. `all_left` allows [`vk::REMAINING_ARRAY_LAYERS`].
    pub(crate) fn check_copies_to(
        &self,
        dst: &Self,
        regions: &[vk::ImageCopy2<'_>],
        all_left: bool,
    ) -> Result<(), ImageError> {
        let images = (&self.facts(), &dst.facts());
        regions
            .iter()
            .try_for_each(|region| check_copy_region(images, region, all_left))
    }

    /// Checks as for [`Self::check_copies_to`], for blits.
    pub(crate) fn check_blits_to(
        &self,
        dst: &Self,
        regions: &[vk::ImageBlit2<'_>],
        all_left: bool,
    ) -> Result<(), ImageError> {
        let images = (&self.facts(), &dst.facts());
        regions
            .iter()
            .try_for_each(|region| check_blit_region(images, region, all_left))
    }

    /// Checks as for [`Self::check_copies_to`], for resolves.
    pub(crate) fn check_resolves_to(
        &self,
        dst: &Self,
        regions: &[vk::ImageResolve2<'_>],
        all_left: bool,
    ) -> Result<(), ImageError> {
        let images = (&self.facts(), &dst.facts());
        regions
            .iter()
            .try_for_each(|region| check_resolve_region(images, region, all_left))
    }
}

fn is_deep(image: &ImageFacts<'_>) -> bool {
    image.image_type == vk::ImageType::TYPE_3D
}

pub(super) fn check_copy_region(
    (src, dst): (&ImageFacts<'_>, &ImageFacts<'_>),
    region: &vk::ImageCopy2<'_>,
    all_left: bool,
) -> Result<(), ImageError> {
    let read = named_layers(src, region.src_subresource, all_left)?;
    let written = named_layers(dst, region.dst_subresource, all_left)?;
    let depth = region.extent.depth;
    // Slices of a 3D image go to layers of a 2D one, and back.
    let slices = |image: &ImageFacts<'_>, layers| if is_deep(image) { depth } else { layers };
    let is_line = |image: &ImageFacts<'_>| image.image_type == vk::ImageType::TYPE_1D;
    let may_be_deep = (is_deep(src) || is_deep(dst)) && !is_line(src) && !is_line(dst);
    first_broken(&[
        (
            slices(src, read) == slices(dst, written),
            "a copy reads as many layers or slices as it writes",
        ),
        (
            depth == 1 || may_be_deep,
            "only copies between 3D images, or a 3D and a 2D one, are deeper than a texel",
        ),
    ])?;
    let extent_in = |image: &ImageFacts<'_>| vk::Extent3D {
        depth: if is_deep(image) { depth } else { 1 },
        ..region.extent
    };
    check_box(
        src,
        region.src_subresource,
        region.src_offset,
        extent_in(src),
    )?;
    check_written_box(
        dst,
        region.dst_subresource,
        region.dst_offset,
        extent_in(dst),
        src.format,
    )
}

pub(super) fn check_blit_region(
    (src, dst): (&ImageFacts<'_>, &ImageFacts<'_>),
    region: &vk::ImageBlit2<'_>,
    all_left: bool,
) -> Result<(), ImageError> {
    let (from, to) = (region.src_subresource, region.dst_subresource);
    let read = named_layers(src, from, all_left)?;
    let written = named_layers(dst, to, all_left)?;
    let first_only = read == 1 && from.base_array_layer == 0 && to.base_array_layer == 0;
    let [start, end] = region.dst_offsets;
    first_broken(&[
        (read == written, "a blit reads as many layers as it writes"),
        (
            first_only || !(is_deep(src) || is_deep(dst)),
            "a blit with a 3D image takes the first layer of both",
        ),
        (
            from.aspect_mask == to.aspect_mask
                && !from.aspect_mask.is_empty()
                && aspects(src.format).contains(from.aspect_mask),
            "a blit names the same aspects of both images",
        ),
        (
            corners_fit(src, from, region.src_offsets) && corners_fit(dst, to, region.dst_offsets),
            "a blitted region runs outside its mip level",
        ),
        (
            start.x != end.x && start.y != end.y && start.z != end.z,
            "a blit writes at least a texel",
        ),
    ])
}

/// Whether both corners are in the level that `place` names. They can be in any
/// order, but not along an axis that the image doesn't have.
fn corners_fit(
    image: &ImageFacts<'_>,
    place: vk::ImageSubresourceLayers,
    [start, end]: [vk::Offset3D; 2],
) -> bool {
    let size = level_size(image, place);
    let has_height = image.image_type != vk::ImageType::TYPE_1D;
    let fits = |start: i32, end: i32, size: u32, is_axis: bool| {
        let inside = |at: i32| u32::try_from(at).is_ok_and(|at| at <= size);
        if is_axis {
            inside(start) && inside(end)
        } else {
            (start, end) == (0, 1)
        }
    };
    fits(start.x, end.x, size.width, true)
        && fits(start.y, end.y, size.height, has_height)
        && fits(start.z, end.z, size.depth, is_deep(image))
}

pub(super) fn check_resolve_region(
    (src, dst): (&ImageFacts<'_>, &ImageFacts<'_>),
    region: &vk::ImageResolve2<'_>,
    all_left: bool,
) -> Result<(), ImageError> {
    let (from, to) = (region.src_subresource, region.dst_subresource);
    let read = named_layers(src, from, all_left)?;
    let written = named_layers(dst, to, all_left)?;
    first_broken(&[
        (
            read == written,
            "a resolve reads as many layers as it writes",
        ),
        (
            from.aspect_mask == COLOR && to.aspect_mask == COLOR,
            "a resolve names the color aspect of both images",
        ),
    ])?;
    check_box(src, from, region.src_offset, region.extent)?;
    check_box(dst, to, region.dst_offset, region.extent)
}
