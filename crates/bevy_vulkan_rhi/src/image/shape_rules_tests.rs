//! Tests for the rules an image's description meets by itself.

use ash::vk;

use super::shape_rules::check_shape;
use super::{ImageDesc, ImageError};

const CUBE: vk::ImageCreateFlags = vk::ImageCreateFlags::CUBE_COMPATIBLE;

fn image(width: u32, height: u32) -> ImageDesc<'static> {
    ImageDesc {
        extent: vk::Extent3D {
            width,
            height,
            depth: 1,
        },
        ..ImageDesc::new(
            "image",
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::SAMPLED,
        )
    }
}

#[test]
fn images_that_agree_with_themselves_pass() {
    let volume = ImageDesc {
        image_type: vk::ImageType::TYPE_3D,
        extent: vk::Extent3D {
            width: 4,
            height: 4,
            depth: 16,
        },
        mip_levels: 5,
        ..image(4, 4)
    };
    let cube = ImageDesc {
        array_layers: 6,
        flags: CUBE,
        ..image(4, 4)
    };
    let multisampled = ImageDesc {
        samples: vk::SampleCountFlags::TYPE_4,
        ..image(4, 4)
    };
    let full_chain = |width, height, mip_levels| ImageDesc {
        mip_levels,
        ..image(width, height)
    };
    let passing = [
        volume,
        cube,
        multisampled,
        full_chain(1, 1, 1),
        full_chain(4, 4, 3),
        full_chain(5, 3, 3),
        full_chain(1, 64, 7),
        full_chain(u32::MAX, 1, 32),
    ];
    for desc in passing {
        assert_eq!(check_shape(&desc), Ok(()), "{desc:?}");
    }
}

#[test]
fn images_that_contradict_themselves_are_refused() {
    let empty = "an image is at least one texel each way";
    let none = "an image has at least one mip level and layer";
    let mips = "the image is too small for its mip levels";
    let cube = "a cube image is 2D and square, with at least six layers";
    let samples = "an image has one sample count";
    let (one, four) = (vk::SampleCountFlags::TYPE_1, vk::SampleCountFlags::TYPE_4);
    let base = image(4, 4);
    let flat = vk::Extent3D {
        depth: 0,
        ..base.extent
    };
    #[rustfmt::skip]
    let refusals = [
        (ImageDesc { flags: vk::ImageCreateFlags::DISJOINT, ..base }, "disjoint images aren't supported"),
        (image(0, 4), empty),
        (image(4, 0), empty),
        (ImageDesc { extent: flat, ..base }, empty),
        (ImageDesc { mip_levels: 0, ..base }, none),
        (ImageDesc { array_layers: 0, ..base }, none),
        (ImageDesc { mip_levels: 4, ..base }, mips),
        (ImageDesc { mip_levels: u32::MAX, ..base }, mips),
        (ImageDesc { samples: one | four, ..base }, samples),
        (ImageDesc { samples: vk::SampleCountFlags::empty(), ..base }, samples),
        (ImageDesc { samples: four, mip_levels: 2, ..base }, "a multisampled image has one mip level"),
        (ImageDesc { flags: CUBE, array_layers: 5, ..base }, cube),
        (ImageDesc { flags: CUBE, array_layers: 6, ..image(4, 8) }, cube),
        (ImageDesc { flags: CUBE, array_layers: 6, image_type: vk::ImageType::TYPE_3D, ..base }, cube),
    ];
    for (desc, reason) in refusals {
        assert_eq!(
            check_shape(&desc),
            Err(ImageError::Invalid(reason)),
            "{desc:?}"
        );
    }
}
