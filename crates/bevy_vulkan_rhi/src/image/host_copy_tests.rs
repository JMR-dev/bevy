//! Device tests for copies between host memory and images.

use ash::vk;

use super::host_copy::{check_level, HostImageRegion};
use super::{full_range, Image, ImageDesc, ImageError};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::format::{first_supported, format_features};
use crate::memory::{AllocatorConfig, MemoryAllocator};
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
fn whole_levels_are_one_aspect_of_a_level_the_image_has() {
    const D32S8: vk::Format = vk::Format::D32_SFLOAT_S8_UINT;
    for (format, aspect) in [(RGBA8, COLOR), (D32S8, DEPTH), (D32S8, STENCIL)] {
        assert_eq!(check_level(format, 3, 2, aspect), Ok(()), "{format:?}");
    }
    let no_level = "the image has no such mip level";
    let one_aspect = "a host copy moves one aspect of the image's format";
    let planes = "the planes of a multi-planar image are copied by their own regions";
    let nv12 = vk::Format::G8_B8R8_2PLANE_420_UNORM;
    let refusals = [
        (RGBA8, 3, COLOR, no_level),
        (RGBA8, 32, COLOR, no_level),
        (RGBA8, 0, DEPTH, one_aspect),
        (D32S8, 0, DEPTH | STENCIL, one_aspect),
        (D32S8, 0, vk::ImageAspectFlags::empty(), one_aspect),
        (nv12, 0, COLOR, planes),
        (nv12, 0, vk::ImageAspectFlags::PLANE_1, planes),
    ];
    for (format, level, aspect, reason) in refusals {
        assert_eq!(
            check_level(format, 3, level, aspect),
            Err(ImageError::Invalid(reason)),
            "{format:?} level {level} {aspect:?}"
        );
    }
}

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

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn copies_between_host_memory_and_images() {
    const TEST: &str = "copies_between_host_memory_and_images";
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::host_image_copy::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceHostImageCopyFeaturesEXT| f.host_image_copy(true));
    let Some(test) = test_device_offering(TEST, &request) else {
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
