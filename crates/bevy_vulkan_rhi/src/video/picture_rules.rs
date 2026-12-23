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

/// Where a picture lies: its image subresource, counting layers from the
/// image's first, and its place there. Two pictures with equal places are
/// the same picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PicturePlace {
    pub image: vk::Image,
    pub mip: u32,
    pub layer: u32,
    pub offset: vk::Offset2D,
    pub extent: vk::Extent2D,
}

/// Checks a scope names each picture once.
pub(crate) fn check_distinct(places: &[PicturePlace]) -> Result<(), CommandError> {
    let repeated = |(index, place)| places[..index].contains(place);
    if places.iter().enumerate().any(repeated) {
        return Err(CommandError::Invalid("a scope names each picture once"));
    }
    Ok(())
}

/// A picture with what its view holds: the view's layer count, the size
/// of its mip level, its format and its usage.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ViewedPicture {
    pub layer: u32,
    pub offset: vk::Offset2D,
    pub extent: vk::Extent2D,
    pub view_layers: u32,
    pub view_extent: vk::Extent3D,
    pub format: vk::Format,
    pub usage: vk::ImageUsageFlags,
}

/// What a session needs of a picture for one role: its format, the usage
/// with its name for errors, and the granularity of its offset, 0 where
/// only an offset of 0 will do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PictureNeeds {
    pub format: vk::Format,
    pub usage: (vk::ImageUsageFlags, &'static str),
    pub offset_granularity: vk::Offset2D,
}

/// Checks a picture lies in its view, at an offset the profile allows,
/// and that the view has the format and usage its role needs.
pub(crate) fn check_picture(
    picture: &ViewedPicture,
    needs: &PictureNeeds,
) -> Result<(), CommandError> {
    let (offset, extent) = (picture.offset, picture.extent);
    let granularity = needs.offset_granularity;
    let aligned = aligned(offset.x, granularity.x) && aligned(offset.y, granularity.y);
    let inside = fits(offset.x, extent.width, picture.view_extent.width)
        && fits(offset.y, extent.height, picture.view_extent.height);
    let rules = [
        (
            picture.layer < picture.view_layers,
            "a picture's layer is one its view covers",
        ),
        (
            aligned,
            "picture offsets are 0, or multiples of the profile's granularity",
        ),
        (inside, "pictures lie inside their image"),
        (
            picture.format == needs.format,
            "pictures have the session's format for their use",
        ),
    ];
    if let Some((_, broken)) = rules.into_iter().find(|(kept, _)| !kept) {
        return Err(CommandError::Invalid(broken));
    }
    let (usage, name) = needs.usage;
    if !picture.usage.contains(usage) {
        return Err(CommandError::MissingUsage(name));
    }
    Ok(())
}

/// Whether `offset` is 0 or a positive multiple of `granularity`.
fn aligned(offset: i32, granularity: i32) -> bool {
    offset == 0 || (offset > 0 && granularity > 0 && offset % granularity == 0)
}

/// Whether `size` texels from `offset` end by `available`.
fn fits(offset: i32, size: u32, available: u32) -> bool {
    i64::from(offset) + i64::from(size) <= i64::from(available)
}
