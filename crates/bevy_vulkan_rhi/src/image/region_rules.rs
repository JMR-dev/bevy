//! Whether what a region names lies in its image, on whole blocks of compressed
//! formats. Shared by copies, blits, resolves and host copies. No Vulkan calls.

use ash::vk;

use super::format::chroma_divisor;
use super::range_rules::covered;
use super::shape_rules::first_broken;
use super::view_rules::ImageFacts;
use super::ImageError;
use crate::capabilities::format_info::format_info;
use crate::sparse::mip_extent;

/// Where a region is along one axis of its mip level.
#[derive(Clone, Copy, Debug)]
struct Axis {
    offset: i32,
    count: u32,
    size: u32,
    /// Texels in a block.
    block: u32,
}

impl Axis {
    fn start(self) -> Option<u32> {
        u32::try_from(self.offset).ok()
    }

    fn end(self) -> Option<u32> {
        self.start()?.checked_add(self.count)
    }

    fn is_inside(self) -> bool {
        self.count > 0 && self.end().is_some_and(|end| end <= self.size)
    }

    /// The same axis for a copy from blocks of `taken` texels: as many blocks of
    /// its own, where the last one can stick out of the level.
    fn counting_blocks_of(self, taken: u32) -> Self {
        if taken == self.block {
            return self;
        }
        let whole = |texels: u32, block: u32| texels.div_ceil(block).saturating_mul(self.block);
        Self {
            count: whole(self.count, taken),
            size: whole(self.size, self.block),
            ..self
        }
    }

    fn starts_on_a_block(self) -> bool {
        let start = self.start();
        start.is_some_and(|start| start.is_multiple_of(self.block))
    }

    /// Whether it ends with a block, or with the level.
    fn ends_with_a_block(self) -> bool {
        self.count.is_multiple_of(self.block) || self.end() == Some(self.size)
    }
}

/// The layers of `image` that `place` names, if it has them and the level.
/// `all_left`, for the rest of the layers, needs `maintenance5`.
pub(super) fn named_layers(
    image: &ImageFacts<'_>,
    place: vk::ImageSubresourceLayers,
    all_left: bool,
) -> Result<u32, ImageError> {
    first_broken(&[(
        place.mip_level < image.mip_levels,
        "the image has no such mip level",
    )])?;
    let counted = place.layer_count != vk::REMAINING_ARRAY_LAYERS;
    let may_name = counted || (all_left && image.image_type != vk::ImageType::TYPE_3D);
    covered(
        place.base_array_layer,
        place.layer_count,
        image.array_layers,
    )
    .filter(|_| may_name)
    .ok_or(ImageError::Invalid(
        "the region's layers aren't all in the image",
    ))
}

/// Checks the `extent` at `offset` lies in the level and plane of `image` that
/// `place` names, on whole blocks.
pub(super) fn check_box(
    image: &ImageFacts<'_>,
    place: vk::ImageSubresourceLayers,
    offset: vk::Offset3D,
    extent: vk::Extent3D,
) -> Result<(), ImageError> {
    let axes = axes(
        offset,
        extent,
        level_size(image, place),
        block_extent(image.format),
    );
    first_broken(&[
        (
            axes.iter().all(|axis| axis.is_inside()),
            "the region is empty or runs outside its mip level",
        ),
        (
            axes.iter()
                .all(|axis| axis.starts_on_a_block() && axis.ends_with_a_block()),
            "the region doesn't start and end on whole blocks",
        ),
    ])
}

/// Checks as [`check_box`] does, for writing an `extent` that counts texels of
/// another image, in the format `taken`.
pub(super) fn check_written_box(
    image: &ImageFacts<'_>,
    place: vk::ImageSubresourceLayers,
    offset: vk::Offset3D,
    extent: vk::Extent3D,
    taken: vk::Format,
) -> Result<(), ImageError> {
    let taken = block_extent(taken);
    let [x, y, z] = axes(
        offset,
        extent,
        level_size(image, place),
        block_extent(image.format),
    );
    let axes = [
        x.counting_blocks_of(taken.width),
        y.counting_blocks_of(taken.height),
        z.counting_blocks_of(taken.depth),
    ];
    first_broken(&[
        (
            axes.iter().all(|axis| axis.is_inside()),
            "the region is empty or runs outside its mip level",
        ),
        (
            axes.iter().all(|axis| axis.starts_on_a_block()),
            "the region doesn't start and end on whole blocks",
        ),
    ])
}

fn axes(
    offset: vk::Offset3D,
    extent: vk::Extent3D,
    size: vk::Extent3D,
    block: vk::Extent3D,
) -> [Axis; 3] {
    let axis = |offset, count, size, block| Axis {
        offset,
        count,
        size,
        block,
    };
    [
        axis(offset.x, extent.width, size.width, block.width),
        axis(offset.y, extent.height, size.height, block.height),
        axis(offset.z, extent.depth, size.depth, block.depth),
    ]
}

/// Whether rows of `row_length` texels and images of `image_height` rows, or as
/// large as `extent` if 0, hold `extent` without overlapping.
pub(super) fn rows_hold(row_length: u32, image_height: u32, extent: vk::Extent3D) -> bool {
    let holds = |stride: u32, size: u32| stride == 0 || stride >= size;
    holds(row_length, extent.width) && holds(image_height, extent.height)
}

/// Whether such rows and images are whole blocks of `format`.
pub(super) fn rows_are_blocks(row_length: u32, image_height: u32, format: vk::Format) -> bool {
    let block = block_extent(format);
    row_length.is_multiple_of(block.width) && image_height.is_multiple_of(block.height)
}

/// Texels in a block of `format`: 1 unless it is compressed or packs chroma.
pub(super) fn block_extent(format: vk::Format) -> vk::Extent3D {
    let [width, height, depth] = format_info(format)
        .map_or([1; 3], |info| info.block_extent)
        .map(u32::from);
    vk::Extent3D {
        width,
        height,
        depth,
    }
}

/// The size of the level and plane of `image` that `place` names. The chroma
/// planes of 4:2:0 and 4:2:2 formats are smaller than the image.
pub(super) fn level_size(
    image: &ImageFacts<'_>,
    place: vk::ImageSubresourceLayers,
) -> vk::Extent3D {
    let level = mip_extent(image.extent, place.mip_level);
    let chroma = vk::ImageAspectFlags::PLANE_1 | vk::ImageAspectFlags::PLANE_2;
    if !place.aspect_mask.intersects(chroma) {
        return level;
    }
    let (across, down) = chroma_divisor(image.format);
    vk::Extent3D {
        width: level.width / across,
        height: level.height / down,
        depth: level.depth,
    }
}
