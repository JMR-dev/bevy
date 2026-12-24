//! Device tests for the rules sparse resources and binds are checked
//! against.

use ash::vk;

use super::device_tests::{bind, resident_image, sparse_device};
use super::{RangeBind, SparseBinds, SparseError};
use crate::commands::QueueTimeline;
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::queue_selection::QueueRole;
use crate::test_fixture::assert_refused;
use crate::test_support::skip;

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
