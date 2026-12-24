//! Images for the tests of what regions name.

use ash::vk;

use super::view_rules::ImageFacts;
use super::ImageError;

pub(super) fn refusal(result: Result<(), ImageError>) -> Option<&'static str> {
    match result {
        Ok(()) => None,
        Err(ImageError::Invalid(reason)) => Some(reason),
        Err(other) => panic!("not refused by a rule: {other:?}"),
    }
}

/// An image of 3 levels: 3D if it is deep, or else 2D with 2 layers.
pub(super) fn image(format: vk::Format, [width, height, depth]: [u32; 3]) -> ImageFacts<'static> {
    let (image_type, array_layers) = if depth > 1 {
        (vk::ImageType::TYPE_3D, 1)
    } else {
        (vk::ImageType::TYPE_2D, 2)
    };
    ImageFacts {
        image_type,
        format,
        extent: vk::Extent3D {
            width,
            height,
            depth,
        },
        mip_levels: 3,
        array_layers,
        samples: vk::SampleCountFlags::TYPE_1,
        usage: vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST,
        flags: vk::ImageCreateFlags::empty(),
        view_formats: &[],
    }
}
