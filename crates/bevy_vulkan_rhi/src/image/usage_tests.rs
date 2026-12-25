//! Device tests for the usages an image can be made with.

use ash::vk::{self, ImageUsageFlags as U};

use super::format::format_features;
use super::{Image, ImageDesc, ImageError, ImageView, ImageViewDesc};
use crate::device_request::DeviceRequest;
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::test_fixture::assert_refused;
use crate::test_support::{test_device, test_device_offering, TestDevice};

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn multisampled_storage_images_need_their_feature() {
    const TEST: &str = "multisampled_storage_images_need_their_feature";
    let mut request = DeviceRequest::default();
    let desc = ImageDesc {
        samples: vk::SampleCountFlags::TYPE_4,
        ..ImageDesc::new("image", RGBA8, U::STORAGE)
    };
    let image = |test: &TestDevice| {
        let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
        Image::new(&allocator, &desc)
    };
    let Some(without) = test_device_offering(TEST, &request) else {
        return;
    };
    let reason = "multisampled storage images need the shaderStorageImageMultisample feature";
    assert_refused(image(&without), ImageError::Invalid(reason));
    without.finish();
    request
        .features
        .enable_core(|f| f.shader_storage_image_multisample(true));
    let Some(with) = test_device_offering(TEST, &request) else {
        return;
    };
    drop(image(&with).unwrap());
    with.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn sliceable_volumes_need_their_extension() {
    const TEST: &str = "sliceable_volumes_need_their_extension";
    let volume = ImageDesc {
        image_type: vk::ImageType::TYPE_3D,
        flags: vk::ImageCreateFlags::TYPE_2D_VIEW_COMPATIBLE_EXT,
        ..ImageDesc::new("volume", RGBA8, U::SAMPLED)
    };
    let image = |test: &TestDevice, desc| {
        let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
        Image::new(&allocator, desc)
    };
    let Some(without) = test_device(TEST) else {
        return;
    };
    let off = "the device isn't opened for one of the image's flags";
    assert_refused(image(&without, &volume), ImageError::Invalid(off));
    without.finish();
    let request = DeviceRequest {
        extensions: vec![ash::ext::image_2d_view_of_3d::NAME],
        ..DeviceRequest::default()
    };
    let Some(with) = test_device_offering(TEST, &request) else {
        return;
    };
    drop(image(&with, &volume).unwrap());
    let flat = ImageDesc {
        image_type: vk::ImageType::TYPE_2D,
        ..volume
    };
    let sliced = "a 2D view compatible image is 3D and not sparse";
    assert_refused(image(&with, &flat), ImageError::Invalid(sliced));
    with.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn transient_images_are_attachments_and_nothing_else() {
    let test_name = "transient_images_are_attachments_and_nothing_else";
    let Some(test) = test_device(test_name) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let transient = U::TRANSIENT_ATTACHMENT;
    let attached = "a transient image is an attachment and nothing else";
    let cases = [
        (U::empty(), "an image has at least one usage"),
        (transient, attached),
        (transient | U::SAMPLED, attached),
        (transient | U::COLOR_ATTACHMENT | U::TRANSFER_DST, attached),
    ];
    for (usage, reason) in cases {
        let desc = ImageDesc::new("image", RGBA8, usage);
        let refusal = ImageError::Invalid(reason);
        assert_refused(Image::new(&allocator, &desc), refusal);
        assert_refused(Image::requirements(&allocator, &desc), refusal);
    }
    let input = transient | U::COLOR_ATTACHMENT | U::INPUT_ATTACHMENT;
    drop(Image::new(&allocator, &ImageDesc::new("image", RGBA8, input)).unwrap());
    drop(allocator);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn views_in_another_format_need_its_features() {
    const SRGB: vk::Format = vk::Format::R8G8B8A8_SRGB;
    let Some(test) = test_device("views_in_another_format_need_its_features") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = ImageDesc {
        flags: vk::ImageCreateFlags::MUTABLE_FORMAT,
        ..ImageDesc::new("image", RGBA8, U::SAMPLED | U::STORAGE)
    };
    let image = Image::new(&allocator, &desc).unwrap();
    let whole = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
    let view = |format, usage| {
        ImageView::new(
            &image,
            &ImageViewDesc {
                format,
                usage,
                ..whole
            },
        )
    };
    drop(view(RGBA8, None).unwrap());
    drop(view(SRGB, Some(U::SAMPLED)).unwrap());
    let stored = view(SRGB, None);
    let storage = vk::FormatFeatureFlags2::STORAGE_IMAGE;
    if format_features(&test.device, SRGB)
        .optimal
        .contains(storage)
    {
        drop(stored.unwrap());
    } else {
        let reason = "the device can't use the view's format as the view's usage says";
        assert_refused(stored, ImageError::Invalid(reason));
    }
    drop((image, allocator));
    test.finish();
}
