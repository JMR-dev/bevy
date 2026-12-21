//! Device tests for copies between host memory and images.

use ash::vk;

use super::host_copy::HostImageRegion;
use super::{full_range, Image, ImageDesc, ImageError};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::format::format_features;
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::test_support::{skip, test_device, test_device_offering};

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
const EXTENT: vk::Extent3D = vk::Extent3D {
    width: 4,
    height: 4,
    depth: 1,
};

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
    let region = HostImageRegion::whole_level(&first, 0);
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
    let region = HostImageRegion::whole_level(&image, 0);
    // SAFETY: the call fails its enablement check before touching the image.
    let result = unsafe { image.write_from_host(vk::ImageLayout::GENERAL, &[0; 64], &region) };
    assert!(matches!(
        result,
        Err(VulkanError::Image(ImageError::HostCopyNotEnabled))
    ));
    drop((image, allocator));
    test.finish();
}
