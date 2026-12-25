//! Device tests for the rules sparse resources and binds are checked
//! against.

use ash::vk;

use super::device_tests::{bind, resident_image, sparse_device};
use super::{RangeBind, SparseBinds, SparseError, SparseUse};
use crate::buffer::Buffer;
use crate::commands::QueueTimeline;
use crate::image::{Image, ImageDesc};
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::queue_selection::QueueRole;
use crate::test_fixture::assert_refused;
use crate::test_support::skip;

#[test]
#[ignore = "needs a Vulkan device"]
fn makes_aliased_resources_that_are_bound_whole() {
    let test_name = "makes_aliased_resources_that_are_bound_whole";
    let Some(test) = sparse_device(test_name, |f| f.sparse_residency_aliased(true)) else {
        return;
    };
    let aliased = SparseUse {
        residency: false,
        aliased: true,
    };
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    drop(Buffer::new_sparse(&test.device, "aliased", (1, usage), aliased).unwrap());
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let format = vk::Format::R8G8B8A8_UNORM;
    let desc = ImageDesc::new("aliased", format, vk::ImageUsageFlags::TRANSFER_DST);
    drop(Image::new_sparse(&allocator, &desc, aliased).unwrap());
    drop(allocator);
    test.finish();
}

/// Memory for images and buffers must be told apart, since a device can
/// want distance between them.
#[test]
#[ignore = "needs a Vulkan device"]
fn only_pages_for_buffers_are_linear() {
    let Some(test) = sparse_device("only_pages_for_buffers_are_linear", |f| f) else {
        return;
    };
    let whole = SparseUse::default();
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    let buffer = Buffer::new_sparse(&test.device, "buffer", (1, usage), whole).unwrap();
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let format = vk::Format::R8G8B8A8_UNORM;
    let desc = ImageDesc::new("image", format, vk::ImageUsageFlags::TRANSFER_DST);
    let image = Image::new_sparse(&allocator, &desc, whole).unwrap();
    assert!(buffer.sparse().unwrap().linear);
    assert!(!image.sparse().unwrap().linear);
    drop((image, buffer, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn metadata_binds_need_an_image_with_metadata() {
    let test_name = "metadata_binds_need_an_image_with_metadata";
    let Some(test) = sparse_device(test_name, |f| f.sparse_residency_image2_d(true)) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let (image, _) = resident_image(&allocator, 1);
    let sparse = image.sparse().unwrap();
    let metadata = vk::ImageAspectFlags::METADATA;
    let has_metadata = sparse
        .image_requirements()
        .iter()
        .any(|aspect| aspect.format_properties.aspect_mask.contains(metadata));
    if has_metadata {
        skip(test_name, &"the image has metadata");
    } else {
        let ranges = [RangeBind {
            metadata: true,
            ..RangeBind::unbind(0, sparse.page_size())
        }];
        let binds = SparseBinds {
            opaque: &[(&image, &ranges)],
            ..SparseBinds::default()
        };
        let refusal = SparseError::Invalid("the image has no metadata to bind");
        assert_refused(bind(&timeline, &binds), refusal);
    }
    drop((image, timeline, allocator));
    test.finish();
}
