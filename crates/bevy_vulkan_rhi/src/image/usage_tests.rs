//! Device tests for the usages an image can be made with.

use ash::vk::{self, ImageUsageFlags as U};

use super::{Image, ImageDesc, ImageError};
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::test_fixture::assert_refused;
use crate::test_support::test_device;

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;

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
