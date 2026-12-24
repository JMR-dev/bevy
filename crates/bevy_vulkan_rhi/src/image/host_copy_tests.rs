//! Device tests for copies between host memory and images.

use ash::vk;

use super::host_copy::HostImageRegion;
use super::{drm_format_modifiers, full_range, Image, ImageDesc, ImageError};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::format::{first_supported, format_features};
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::test_fixture::assert_refused;
use crate::test_support::{skip, test_device, test_device_offering};

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
const EXTENT: vk::Extent3D = vk::Extent3D {
    width: 4,
    height: 4,
    depth: 1,
};

const COLOR: vk::ImageAspectFlags = vk::ImageAspectFlags::COLOR;
const DEPTH: vk::ImageAspectFlags = vk::ImageAspectFlags::DEPTH;
const STENCIL: vk::ImageAspectFlags = vk::ImageAspectFlags::STENCIL;

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn whole_levels_name_the_aspect_asked_for() {
    let Some(test) = test_device("whole_levels_name_the_aspect_asked_for") else {
        return;
    };
    let candidates = [
        vk::Format::D24_UNORM_S8_UINT,
        vk::Format::D32_SFLOAT_S8_UINT,
    ];
    let attachment = vk::FormatFeatureFlags2::DEPTH_STENCIL_ATTACHMENT;
    let format = first_supported(&test.device, &candidates, attachment).unwrap();
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT;
    let image = Image::new(&allocator, &ImageDesc::new("depth", format, usage)).unwrap();
    for aspect in [DEPTH, STENCIL] {
        let region = HostImageRegion::whole_level(&image, 0, aspect).unwrap();
        assert_eq!(region.subresource.aspect_mask, aspect);
    }
    drop((image, allocator));
    test.finish();
}

fn desc(name: &str, usage: vk::ImageUsageFlags) -> ImageDesc<'_> {
    ImageDesc {
        extent: EXTENT,
        ..ImageDesc::new(name, RGBA8, usage)
    }
}

fn host_copy_request() -> DeviceRequest {
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::host_image_copy::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceHostImageCopyFeaturesEXT| f.host_image_copy(true));
    request
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn copies_between_host_memory_and_images() {
    const TEST: &str = "copies_between_host_memory_and_images";
    let Some(test) = test_device_offering(TEST, &host_copy_request()) else {
        return;
    };
    let needed = vk::FormatFeatureFlags2::HOST_IMAGE_TRANSFER_EXT;
    if !format_features(&test.device, RGBA8)
        .optimal
        .contains(needed)
    {
        skip(TEST, &"RGBA8 doesn't support host image transfer");
        return test.finish();
    }
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let usage = vk::ImageUsageFlags::HOST_TRANSFER_EXT | vk::ImageUsageFlags::SAMPLED;
    let first = Image::new(&allocator, &desc("first", usage)).unwrap();
    let second = Image::new(&allocator, &desc("second", usage)).unwrap();
    let general = vk::ImageLayout::GENERAL;
    let region = HostImageRegion::whole_level(&first, 0, COLOR).unwrap();
    let texels: Vec<u8> = (0..64).collect();
    let mut read = vec![0_u8; 64];
    // SAFETY: the GPU never touches these images, the layouts are tracked
    // here, and both slices hold a 4x4 RGBA8 level.
    unsafe {
        for image in [&first, &second] {
            image
                .transition_on_host(vk::ImageLayout::UNDEFINED, general, full_range(image))
                .unwrap();
        }
        first.write_from_host(general, &texels, &region).unwrap();
        Image::copy_on_host(&first, general, &second, general, &[region.as_image_copy()]).unwrap();
        second.read_to_host(general, &mut read, &region).unwrap();
    }
    assert_eq!(read, texels);
    let shifted = HostImageRegion {
        offset: vk::Offset3D { x: 1, y: 0, z: 0 },
        ..region
    };
    let two_levels = vk::ImageSubresourceRange {
        level_count: 2,
        ..full_range(&first)
    };
    // SAFETY: as above, and the calls refuse what lies outside the image.
    let refusals = unsafe {
        [
            first.write_from_host(general, &texels, &shifted),
            first.read_to_host(general, &mut read, &shifted),
            first.transition_on_host(general, general, two_levels),
        ]
    };
    for refused in refusals {
        assert!(
            matches!(refused, Err(VulkanError::Image(ImageError::Invalid(_)))),
            "{refused:?}"
        );
    }
    let layered = ImageDesc {
        array_layers: 2,
        ..desc("layered", usage)
    };
    let layered = Image::new(&allocator, &layered).unwrap();
    // SAFETY: the call refuses the images before touching either.
    let unlike = unsafe {
        Image::copy_on_host(
            &first,
            general,
            &layered,
            general,
            &[region.as_image_copy()],
        )
    };
    assert!(
        matches!(
            unlike,
            Err(VulkanError::Image(ImageError::Invalid(
                "host copies need images created alike"
            )))
        ),
        "{unlike:?}"
    );
    drop(layered);
    let plain = Image::new(&allocator, &desc("plain", vk::ImageUsageFlags::SAMPLED)).unwrap();
    // SAFETY: the call fails its usage check before touching the image.
    let refused = unsafe { plain.write_from_host(general, &texels, &region) };
    assert!(matches!(
        refused,
        Err(VulkanError::Image(ImageError::MissingUsage(
            "HOST_TRANSFER"
        )))
    ));
    drop((plain, first, second, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn host_copies_refuse_images_tiled_differently() {
    let name = "host_copies_refuse_images_tiled_differently";
    let mut request = host_copy_request();
    request
        .extensions
        .push(ash::ext::image_drm_format_modifier::NAME);
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let needed = vk::FormatFeatureFlags2::HOST_IMAGE_TRANSFER_EXT;
    let optimal = format_features(&test.device, RGBA8).optimal;
    let listed = drm_format_modifiers(&test.device, RGBA8).unwrap();
    let chosen = listed
        .iter()
        .find(|listed| listed.plane_count == 1 && listed.features.contains(needed))
        .filter(|_| optimal.contains(needed));
    let Some(chosen) = chosen else {
        skip(name, &"no modifier of RGBA8 supports host image transfer");
        return test.finish();
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = desc("tiled", vk::ImageUsageFlags::HOST_TRANSFER_EXT);
    let unshared = vk::ExternalMemoryHandleTypeFlags::empty();
    let modified =
        Image::new_with_modifiers(&allocator, &desc, &[chosen.modifier], unshared).unwrap();
    let optimal = Image::new(&allocator, &desc).unwrap();
    let region = HostImageRegion::whole_level(&optimal, 0, COLOR).unwrap();
    let general = vk::ImageLayout::GENERAL;
    let regions = [region.as_image_copy()];
    // SAFETY: the call refuses the images before touching either.
    let copied = unsafe { Image::copy_on_host(&optimal, general, &modified, general, &regions) };
    let refusal = ImageError::Invalid("host copies need images created alike");
    assert_refused(copied, refusal);
    drop((optimal, modified, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn host_copies_need_the_extension_enabled() {
    let Some(test) = test_device("host_copies_need_the_extension_enabled") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let image = Image::new(&allocator, &desc("plain", vk::ImageUsageFlags::SAMPLED)).unwrap();
    let region = HostImageRegion::whole_level(&image, 0, COLOR).unwrap();
    // SAFETY: the call fails its enablement check before touching the image.
    let result = unsafe { image.write_from_host(vk::ImageLayout::GENERAL, &[0; 64], &region) };
    assert!(matches!(
        result,
        Err(VulkanError::Image(ImageError::HostCopyNotEnabled))
    ));
    drop((image, allocator));
    test.finish();
}
