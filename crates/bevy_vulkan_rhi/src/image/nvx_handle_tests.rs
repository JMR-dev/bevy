//! Tests for NVIDIA's image view handles and addresses.

use alloc::sync::Arc;

use ash::vk;

use super::nvx_handle::check_handle_request;
use super::{Image, ImageDesc, ImageError, ImageView, ImageViewDesc};
use crate::commands::CommandError;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

const SAMPLED: vk::ImageUsageFlags = vk::ImageUsageFlags::SAMPLED;
const STORAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::STORAGE;

#[test]
fn handles_are_for_descriptor_types_the_view_supports() {
    let both = SAMPLED | STORAGE;
    assert!(check_handle_request(vk::DescriptorType::SAMPLED_IMAGE, both, false).is_ok());
    assert!(check_handle_request(vk::DescriptorType::STORAGE_IMAGE, both, false).is_ok());
    let combined = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    assert!(check_handle_request(combined, SAMPLED, true).is_ok());
    let refused = [
        (vk::DescriptorType::SAMPLED_IMAGE, STORAGE, false),
        (vk::DescriptorType::STORAGE_IMAGE, SAMPLED, false),
        (combined, SAMPLED, false),
        (vk::DescriptorType::SAMPLED_IMAGE, SAMPLED, true),
        (vk::DescriptorType::UNIFORM_BUFFER, both, false),
    ];
    for (descriptor_type, usage, sampler) in refused {
        assert!(
            matches!(
                check_handle_request(descriptor_type, usage, sampler),
                Err(ImageError::Invalid(_))
            ),
            "{descriptor_type:?} {usage:?} {sampler}"
        );
    }
}

/// A device with NVIDIA's image view handles, or `None` without them.
fn handle_device(test_name: &'static str) -> Option<TestDevice> {
    let extension = ash::nvx::image_view_handle::NAME;
    support_for(test_name, &[extension], &[])?;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    test_device_with(test_name, &request)
}

/// A view of a fresh 4 × 4 image with `usage`.
fn view(test: &TestDevice, usage: vk::ImageUsageFlags) -> Arc<ImageView> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: 4,
            height: 4,
            depth: 1,
        },
        ..ImageDesc::new("view handle", vk::Format::R8G8B8A8_UNORM, usage)
    };
    let image = Image::new(&allocator, &desc).unwrap();
    let view_desc = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
    ImageView::new(&image, &view_desc).unwrap()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn views_have_handles_and_addresses() {
    let Some(test) = handle_device("views_have_handles_and_addresses") else {
        return;
    };
    let first = view(&test, SAMPLED | STORAGE);
    let second = view(&test, SAMPLED);
    let sampled = vk::DescriptorType::SAMPLED_IMAGE;
    let first_handle = first.nvx_handle(sampled, None).unwrap();
    let second_handle = second.nvx_handle(sampled, None).unwrap();
    assert_ne!(first_handle, second_handle);
    first
        .nvx_handle(vk::DescriptorType::STORAGE_IMAGE, None)
        .unwrap();
    let refused = second.nvx_handle(vk::DescriptorType::STORAGE_IMAGE, None);
    assert!(matches!(
        refused,
        Err(VulkanError::Image(ImageError::Invalid(_)))
    ));
    let (address, size) = first.nvx_address().unwrap();
    assert!(address != 0 && size > 0);
    drop((first, second));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn view_handles_need_the_extension() {
    let Some(test) = test_device("view_handles_need_the_extension") else {
        return;
    };
    let view = view(&test, SAMPLED);
    let needs = |result: Result<(), VulkanError>| {
        matches!(
            result,
            Err(VulkanError::Command(CommandError::NeedsExtension(_)))
        )
    };
    let handle = view.nvx_handle(vk::DescriptorType::SAMPLED_IMAGE, None);
    assert!(needs(handle.map(drop)));
    assert!(needs(view.nvx_address().map(drop)));
    drop(view);
    test.finish();
}
