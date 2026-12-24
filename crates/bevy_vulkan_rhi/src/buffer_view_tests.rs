//! Tests for buffer views and the texels they may hold.

use ash::vk;

use crate::buffer::{Buffer, BufferDesc};
use crate::buffer_view::BufferView;
use crate::buffer_view_rules::{check_texels, TexelRange};
use crate::descriptor::DescriptorError;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::test_support::test_device;

const PARTIAL: DescriptorError = DescriptorError::Invalid("the view's range must be whole texels");
const TOO_MANY: DescriptorError =
    DescriptorError::Invalid("the view holds more texels than maxTexelBufferElements");

#[test]
fn views_hold_whole_texels_up_to_the_limit() {
    use TexelRange::{Exactly, ToEnd};
    let rgb32 = vk::Format::R32G32B32_SFLOAT;
    let rgba4 = vk::Format::A4R4G4B4_UNORM_PACK16;
    let alpha = vk::Format::A8_UNORM_KHR;
    let two_texel_blocks = vk::Format::G8B8G8R8_422_UNORM;
    let unknown = Err(DescriptorError::Invalid(
        "the format's texel size isn't known",
    ));
    let cases = [
        (rgb32, Exactly(120), Ok(())),
        (rgb32, Exactly(121), Err(PARTIAL)),
        (rgb32, Exactly(132), Err(TOO_MANY)),
        (rgb32, ToEnd(131), Ok(())),
        (rgb32, ToEnd(132), Err(TOO_MANY)),
        (rgba4, Exactly(20), Ok(())),
        (rgba4, Exactly(3), Err(PARTIAL)),
        (alpha, Exactly(10), Ok(())),
        (alpha, Exactly(11), Err(TOO_MANY)),
        (alpha, ToEnd(11), Err(TOO_MANY)),
        (two_texel_blocks, Exactly(20), Ok(())),
        (two_texel_blocks, Exactly(24), Err(TOO_MANY)),
        (vk::Format::UNDEFINED, Exactly(4), unknown.clone()),
        (vk::Format::from_raw(i32::MAX), ToEnd(4), unknown),
    ];
    for (format, range, expected) in cases {
        assert_eq!(
            check_texels(format, range, 10),
            expected,
            "{format:?} {range:?}"
        );
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_views_of_partial_texels() {
    let Some(test) = test_device("refuses_views_of_partial_texels") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = BufferDesc {
        name: "texels",
        size: 1022,
        usage: vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&allocator, &desc).unwrap();
    let view = |range| BufferView::new(&buffer, "view", vk::Format::R32_UINT, 0, range);
    let refused = view(1022);
    assert!(
        matches!(&refused, Err(VulkanError::Descriptor(error)) if *error == PARTIAL),
        "{refused:?}"
    );
    let whole = [view(1020).unwrap(), view(vk::WHOLE_SIZE).unwrap()];
    drop((whole, refused, buffer, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_views_the_buffer_or_device_cant_take() {
    let Some(test) = test_device("refuses_views_the_buffer_or_device_cant_take") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let make = |usage| {
        let desc = BufferDesc {
            name: "texels",
            size: 1024,
            usage,
            memory: MemoryUsage::DeviceLocal,
            lifetime: Lifetime::General,
            priority: None,
        };
        Buffer::new(&allocator, &desc).unwrap()
    };
    let texels = make(vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER);
    let storage = make(vk::BufferUsageFlags::STORAGE_BUFFER);
    let alignment = test.device.limits().min_texel_buffer_offset_alignment;
    let invalid = DescriptorError::Invalid;
    let outside = invalid("the view's range must be non-empty and inside the buffer");
    let byte = vk::Format::R8_UINT;
    let block = vk::Format::BC1_RGB_UNORM_BLOCK;
    let cases = [
        (
            (&storage, byte, 0, 256),
            DescriptorError::MissingUsage("UNIFORM_TEXEL_BUFFER or STORAGE_TEXEL_BUFFER"),
        ),
        (
            (&texels, block, 0, 256),
            invalid("the format can't be used for this buffer's texel usage"),
        ),
        ((&texels, byte, 0, 0), outside.clone()),
        ((&texels, byte, 0, 1025), outside.clone()),
        ((&texels, byte, 1024, vk::WHOLE_SIZE), outside),
    ];
    for ((buffer, format, offset, range), expected) in cases {
        let refused = BufferView::new(buffer, "view", format, offset, range);
        assert!(
            matches!(&refused, Err(VulkanError::Descriptor(error)) if *error == expected),
            "{expected}: {refused:?}"
        );
    }
    // Where any offset is aligned, there's nothing to refuse.
    if alignment > 1 {
        let unaligned = BufferView::new(&texels, "view", byte, 1, 256);
        let expected =
            invalid("texel buffer offsets are multiples of minTexelBufferOffsetAlignment");
        assert!(
            matches!(&unaligned, Err(VulkanError::Descriptor(error)) if *error == expected),
            "{unaligned:?}"
        );
    }
    let last = BufferView::new(&texels, "view", byte, 1024 - alignment, alignment).unwrap();
    drop((last, texels, storage, allocator));
    test.finish();
}
