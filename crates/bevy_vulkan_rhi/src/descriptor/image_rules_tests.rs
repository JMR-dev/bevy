//! Tests for which views and layouts image descriptors read.

use ash::vk;
use ash::vk::DescriptorType as T;
use ash::vk::ImageAspectFlags as A;
use ash::vk::ImageLayout as L;

use super::image_rules::{check_readable, check_volume_view, ViewFacts, VolumeView};
use super::DescriptorError;

const BAD_LAYOUT: &str = "this descriptor type can't read images in this layout";

fn check(kind: T, aspects: A, layout: L) -> Result<(), DescriptorError> {
    let view = ViewFacts {
        aspects,
        identity_swizzle: true,
    };
    check_readable(kind, view, layout)
}

#[test]
fn each_type_reads_its_own_layouts() {
    let refused = || Err(DescriptorError::Invalid(BAD_LAYOUT));
    let cases = [
        (T::SAMPLED_IMAGE, L::SHADER_READ_ONLY_OPTIMAL, Ok(())),
        (T::SAMPLED_IMAGE, L::READ_ONLY_OPTIMAL, Ok(())),
        (T::SAMPLED_IMAGE, L::GENERAL, Ok(())),
        (T::SAMPLED_IMAGE, L::UNDEFINED, refused()),
        (T::SAMPLED_IMAGE, L::RENDERING_LOCAL_READ_KHR, refused()),
        (
            T::COMBINED_IMAGE_SAMPLER,
            L::ATTACHMENT_FEEDBACK_LOOP_OPTIMAL_EXT,
            Ok(()),
        ),
        (
            T::COMBINED_IMAGE_SAMPLER,
            L::COLOR_ATTACHMENT_OPTIMAL,
            refused(),
        ),
        (T::STORAGE_IMAGE, L::GENERAL, Ok(())),
        (T::STORAGE_IMAGE, L::SHARED_PRESENT_KHR, Ok(())),
        (T::STORAGE_IMAGE, L::SHADER_READ_ONLY_OPTIMAL, refused()),
        (T::INPUT_ATTACHMENT, L::RENDERING_LOCAL_READ_KHR, Ok(())),
        (T::INPUT_ATTACHMENT, L::SHADER_READ_ONLY_OPTIMAL, Ok(())),
        (T::INPUT_ATTACHMENT, L::TRANSFER_SRC_OPTIMAL, refused()),
    ];
    for (kind, layout, expected) in cases {
        assert_eq!(
            check(kind, A::COLOR, layout),
            expected,
            "{kind:?} {layout:?}"
        );
    }
}

#[test]
fn descriptors_read_one_of_depth_and_stencil() {
    let layout = L::DEPTH_STENCIL_READ_ONLY_OPTIMAL;
    assert_eq!(check(T::SAMPLED_IMAGE, A::DEPTH, layout), Ok(()));
    assert_eq!(check(T::SAMPLED_IMAGE, A::STENCIL, layout), Ok(()));
    assert_eq!(
        check(T::SAMPLED_IMAGE, A::DEPTH | A::STENCIL, layout),
        Err(DescriptorError::Invalid(
            "descriptors read depth or stencil, not both"
        ))
    );
    assert_eq!(
        check(T::SAMPLED_IMAGE, A::COLOR, layout),
        Err(DescriptorError::Invalid(
            "color images are never in depth or stencil layouts"
        ))
    );
    assert_eq!(
        check(T::SAMPLED_IMAGE, A::PLANE_0, L::SHADER_READ_ONLY_OPTIMAL),
        Ok(())
    );
}

#[test]
fn slices_of_3d_images_need_their_flag_and_feature() {
    let compatible = vk::ImageCreateFlags::TYPE_2D_VIEW_COMPATIBLE_EXT;
    let slice = VolumeView {
        view_type: vk::ImageViewType::TYPE_2D,
        image_flags: compatible,
        storage_slices: true,
        sampled_slices: true,
    };
    let only_storage = VolumeView {
        sampled_slices: false,
        ..slice
    };
    let only_sampled = VolumeView {
        storage_slices: false,
        ..slice
    };
    let whole = VolumeView {
        view_type: vk::ImageViewType::TYPE_3D,
        image_flags: vk::ImageCreateFlags::empty(),
        storage_slices: false,
        sampled_slices: false,
    };
    let layers = VolumeView {
        view_type: vk::ImageViewType::TYPE_2D_ARRAY,
        ..slice
    };
    let for_rendering = VolumeView {
        image_flags: vk::ImageCreateFlags::TYPE_2D_ARRAY_COMPATIBLE,
        ..slice
    };
    let invalid = |reason| Err(DescriptorError::Invalid(reason));
    let missing = |feature| Err(DescriptorError::FeatureNotEnabled(feature));
    let array = "descriptors can't read a 3D image through a 2D array view";
    let flag = "descriptors read 2D views of 3D images made 2D view compatible";
    let input = "input attachments can't be 2D views of 3D images";
    let cases = [
        (T::STORAGE_IMAGE, only_storage, Ok(())),
        (T::STORAGE_IMAGE, only_sampled, missing("image2DViewOf3D")),
        (T::SAMPLED_IMAGE, only_sampled, Ok(())),
        (T::SAMPLED_IMAGE, only_storage, missing("sampler2DViewOf3D")),
        (T::COMBINED_IMAGE_SAMPLER, only_sampled, Ok(())),
        (
            T::COMBINED_IMAGE_SAMPLER,
            only_storage,
            missing("sampler2DViewOf3D"),
        ),
        (T::INPUT_ATTACHMENT, slice, invalid(input)),
        (T::INPUT_ATTACHMENT, whole, Ok(())),
        (T::SAMPLED_IMAGE, whole, Ok(())),
        (T::SAMPLED_IMAGE, layers, invalid(array)),
        (T::STORAGE_IMAGE, for_rendering, invalid(flag)),
    ];
    for (kind, view, expected) in cases {
        assert_eq!(check_volume_view(kind, view), expected, "{kind:?} {view:?}");
    }
}

#[test]
fn only_sampled_images_are_swizzled() {
    let swizzled = ViewFacts {
        aspects: A::COLOR,
        identity_swizzle: false,
    };
    let refused = Err(DescriptorError::Invalid(
        "only sampled images can have a swizzle",
    ));
    let cases = [
        (T::SAMPLED_IMAGE, Ok(())),
        (T::COMBINED_IMAGE_SAMPLER, Ok(())),
        (T::STORAGE_IMAGE, refused.clone()),
        (T::INPUT_ATTACHMENT, refused),
    ];
    for (kind, expected) in cases {
        let checked = check_readable(kind, swizzled, vk::ImageLayout::GENERAL);
        assert_eq!(checked, expected, "{kind:?}");
    }
}
