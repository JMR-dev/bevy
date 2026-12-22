//! Unit tests for the video picture rules.

use ash::vk;
use ash::vk::Handle;

use super::picture_rules::{
    check_distinct, check_picture, check_reference_images, PictureNeeds, PicturePlace,
    ViewedPicture,
};
use crate::commands::CommandError;

const LAYER: &str = "a picture's layer is one its view covers";
const OFFSET: &str = "picture offsets are 0, or multiples of the profile's granularity";
const INSIDE: &str = "pictures lie inside their image";
const FORMAT: &str = "pictures have the session's format for their use";
const NV12: vk::Format = vk::Format::G8_B8R8_2PLANE_420_UNORM;

const GOOD: ViewedPicture = ViewedPicture {
    layer: 1,
    offset: vk::Offset2D { x: 0, y: 0 },
    extent: vk::Extent2D {
        width: 64,
        height: 32,
    },
    view_layers: 2,
    view_extent: vk::Extent3D {
        width: 64,
        height: 64,
        depth: 1,
    },
    format: NV12,
    usage: vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR,
};
const NEEDS: PictureNeeds = PictureNeeds {
    format: NV12,
    usage: (
        vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR,
        "VIDEO_ENCODE_SRC_KHR",
    ),
    offset_granularity: vk::Offset2D { x: 0, y: 0 },
};

fn refusal(result: Result<(), CommandError>) -> Option<&'static str> {
    match result {
        Ok(()) => None,
        Err(CommandError::Invalid(why) | CommandError::MissingUsage(why)) => Some(why),
        Err(other) => panic!("another refusal: {other:?}"),
    }
}

fn at(x: i32, y: i32) -> ViewedPicture {
    ViewedPicture {
        offset: vk::Offset2D { x, y },
        ..GOOD
    }
}

#[test]
fn pictures_lie_in_views_made_for_their_role() {
    let layer = ViewedPicture { layer: 2, ..GOOD };
    let mut wide = GOOD;
    wide.extent.width = 65;
    let mut tall = GOOD;
    tall.extent.height = 65;
    let format = ViewedPicture {
        format: vk::Format::R8G8B8A8_UNORM,
        ..GOOD
    };
    let usage = ViewedPicture {
        usage: vk::ImageUsageFlags::SAMPLED,
        ..GOOD
    };
    for (picture, expected) in [
        (GOOD, None),
        (layer, Some(LAYER)),
        (wide, Some(INSIDE)),
        (tall, Some(INSIDE)),
        (format, Some(FORMAT)),
        (usage, Some("VIDEO_ENCODE_SRC_KHR")),
    ] {
        let found = refusal(check_picture(&picture, &NEEDS));
        assert_eq!(found, expected, "{picture:?}");
    }
}

#[test]
fn picture_offsets_follow_the_profiles_granularity() {
    let fields = PictureNeeds {
        offset_granularity: vk::Offset2D { x: 0, y: 32 },
        ..NEEDS
    };
    for (needs, picture, expected) in [
        (NEEDS, at(0, 16), Some(OFFSET)),
        (NEEDS, at(3, 0), Some(OFFSET)),
        (fields, at(0, 32), None),
        (fields, at(0, 16), Some(OFFSET)),
        (fields, at(1, 32), Some(OFFSET)),
        (fields, at(0, -32), Some(OFFSET)),
        (fields, at(0, 64), Some(INSIDE)),
        (fields, at(0, i32::MAX - 31), Some(INSIDE)),
    ] {
        let found = refusal(check_picture(&picture, &needs));
        assert_eq!(found, expected, "{:?}", picture.offset);
    }
}

#[test]
fn a_scope_names_each_picture_once() {
    let first = PicturePlace {
        image: vk::Image::from_raw(1),
        mip: 0,
        layer: 0,
        offset: GOOD.offset,
        extent: GOOD.extent,
    };
    let layer = PicturePlace { layer: 1, ..first };
    let image = PicturePlace {
        image: vk::Image::from_raw(2),
        ..first
    };
    assert_eq!(refusal(check_distinct(&[first, layer, image])), None);
    assert_eq!(
        refusal(check_distinct(&[first, layer, first])),
        Some("a scope names each picture once")
    );
}

#[test]
fn reference_pictures_share_an_image_unless_the_profile_separates_them() {
    let [first, second] = [1, 2].map(vk::Image::from_raw);
    let none = vk::VideoCapabilityFlagsKHR::empty();
    let separate = vk::VideoCapabilityFlagsKHR::SEPARATE_REFERENCE_IMAGES;
    assert!(check_reference_images(none, &[]).is_ok());
    assert!(check_reference_images(none, &[first, first]).is_ok());
    assert!(check_reference_images(separate, &[first, second]).is_ok());
    assert!(matches!(
        check_reference_images(none, &[first, first, second]),
        Err(CommandError::Invalid(
            "reference pictures share one image unless the profile allows separate ones"
        ))
    ));
}
