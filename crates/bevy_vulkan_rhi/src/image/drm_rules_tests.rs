//! Unit tests for choosing DRM format modifiers and checking plane layouts.

use ash::vk;

#[cfg(unix)]
use super::drm_rules::{check_planes, PlaneError};
use super::drm_rules::{
    check_tiled_by_modifier, features_for_usage, memory_plane_aspect, usable_modifiers, DrmModifier,
};
use super::{ImageDesc, ImageError};

fn modifier(modifier: u64, plane_count: u32, features: vk::FormatFeatureFlags2) -> DrmModifier {
    DrmModifier {
        modifier,
        plane_count,
        features,
    }
}

#[test]
fn usage_maps_to_the_format_features_it_needs() {
    let usage = vk::ImageUsageFlags::TRANSFER_SRC
        | vk::ImageUsageFlags::TRANSFER_DST
        | vk::ImageUsageFlags::SAMPLED
        | vk::ImageUsageFlags::STORAGE
        | vk::ImageUsageFlags::COLOR_ATTACHMENT;
    let expected = vk::FormatFeatureFlags2::TRANSFER_SRC
        | vk::FormatFeatureFlags2::TRANSFER_DST
        | vk::FormatFeatureFlags2::SAMPLED_IMAGE
        | vk::FormatFeatureFlags2::STORAGE_IMAGE
        | vk::FormatFeatureFlags2::COLOR_ATTACHMENT;
    assert_eq!(features_for_usage(usage), expected);
    assert_eq!(
        features_for_usage(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT),
        vk::FormatFeatureFlags2::DEPTH_STENCIL_ATTACHMENT
    );
}

#[test]
fn keeps_single_plane_modifiers_with_every_needed_feature() {
    let copy = vk::FormatFeatureFlags2::TRANSFER_SRC | vk::FormatFeatureFlags2::TRANSFER_DST;
    let listed = [
        modifier(0, 1, copy | vk::FormatFeatureFlags2::SAMPLED_IMAGE),
        modifier(1, 1, vk::FormatFeatureFlags2::TRANSFER_SRC),
        modifier(2, 2, copy),
        modifier(3, 1, copy),
    ];
    assert_eq!(usable_modifiers(&listed, copy), vec![0, 3]);
}

#[cfg(unix)]
#[test]
fn plane_layouts_match_the_plane_count() {
    let layout = vk::SubresourceLayout::default();
    assert!(check_planes(1, &[layout]).is_ok());
    assert!(check_planes(2, &[layout, layout]).is_ok());
    assert_eq!(
        check_planes(2, &[layout]),
        Err(PlaneError::Count {
            expected: 2,
            given: 1
        })
    );
    assert_eq!(
        check_planes(0, &[]),
        Err(PlaneError::Count {
            expected: 0,
            given: 0
        })
    );
    assert_eq!(
        check_planes(5, &[layout; 5]),
        Err(PlaneError::Count {
            expected: 5,
            given: 5
        })
    );
}

#[test]
fn memory_planes_have_their_own_aspects() {
    let expected = [
        vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
        vk::ImageAspectFlags::MEMORY_PLANE_1_EXT,
        vk::ImageAspectFlags::MEMORY_PLANE_2_EXT,
        vk::ImageAspectFlags::MEMORY_PLANE_3_EXT,
    ];
    for (plane, aspect) in expected.into_iter().enumerate() {
        assert_eq!(memory_plane_aspect(plane as u32), Some(aspect));
    }
    assert_eq!(memory_plane_aspect(4), None);
}

#[test]
fn some_images_are_only_tiled_optimally() {
    use ash::vk::{ImageCreateFlags as F, ImageUsageFlags as U};
    let rates = U::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR;
    let refusal = Err(ImageError::Invalid(
        "NVIDIA's shading rate images and subsampled images are tiled optimally",
    ));
    for (usage, flags, nvidia, expected) in [
        (U::SAMPLED, F::empty(), true, Ok(())),
        (rates, F::empty(), false, Ok(())),
        (rates, F::empty(), true, refusal),
        (U::SAMPLED, F::SUBSAMPLED_EXT, false, refusal),
    ] {
        let desc = ImageDesc {
            flags,
            ..ImageDesc::new("image", vk::Format::R8_UINT, usage)
        };
        let checked = check_tiled_by_modifier(&desc, nvidia);
        assert_eq!(checked, expected, "{usage:?} {flags:?} {nvidia}");
    }
}
