//! Device tests for which resources a descriptor write takes.

use alloc::sync::Arc;

use ash::vk::{self, DescriptorType as T};

use super::image_write_tests::{image, set_of, set_of_one, READ_ONLY, RGBA8};
use super::layout_tests::immutable;
use super::write_check::check_buffer;
use super::{
    BindingDesc, BufferBinding, BufferLimits, DescriptorError, DescriptorSet, DescriptorWrite,
    ImageBinding, SetBacking, SetLayoutDesc,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::buffer_view::BufferView;
use crate::error::VulkanError;
use crate::image::{ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::sampler::{SamplerCache, SamplerDesc};
use crate::test_support::{test_device, TestDevice};

const GENERAL: vk::ImageLayout = vk::ImageLayout::GENERAL;

/// Bytes in each test buffer.
const SIZE: u64 = 4096;

fn buffer(test: &TestDevice, usage: vk::BufferUsageFlags) -> Arc<Buffer> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = BufferDesc {
        name: "buffer",
        size: SIZE,
        usage,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&allocator, &desc).unwrap()
}

/// What writing `write` to `set` is refused with, or `Ok` when it isn't.
fn written(set: &DescriptorSet, write: DescriptorWrite<'_>) -> Result<(), DescriptorError> {
    // SAFETY: these tests submit nothing, so no submission uses the set.
    match unsafe { set.write(&[write]) } {
        Err(VulkanError::Descriptor(error)) => Err(error),
        other => {
            other.unwrap();
            Ok(())
        }
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn buffer_ranges_fit_the_buffer_and_the_limits() {
    let Some(test) = test_device("buffer_ranges_fit_the_buffer_and_the_limits") else {
        return;
    };
    let usage = vk::BufferUsageFlags::UNIFORM_BUFFER | vk::BufferUsageFlags::STORAGE_BUFFER;
    let buffer = buffer(&test, usage);
    let limits = BufferLimits {
        uniform_alignment: 256,
        storage_alignment: 64,
        max_uniform_range: 1024,
        max_storage_range: 2048,
    };
    let unaligned = Err(DescriptorError::Invalid(
        "buffer descriptor offsets need the device's offset alignment",
    ));
    let outside = Err(DescriptorError::Invalid(
        "buffer descriptor ranges must be inside the buffer and its range limit",
    ));
    let uniform = vk::DescriptorType::UNIFORM_BUFFER;
    let storage = vk::DescriptorType::STORAGE_BUFFER;
    let whole = vk::WHOLE_SIZE;
    let cases = [
        (uniform, 256, 1024, Ok(())),
        (uniform, 64, 1024, unaligned.clone()),
        (uniform, 256, 1025, outside.clone()),
        (uniform, SIZE - 1024, whole, Ok(())),
        (uniform, SIZE - 1280, whole, outside.clone()),
        (storage, 64, 2048, Ok(())),
        (storage, 32, 2048, unaligned),
        (storage, 64, 2049, outside.clone()),
        (storage, SIZE - 64, 64, Ok(())),
        (storage, SIZE - 64, 65, outside.clone()),
        (storage, SIZE, whole, outside.clone()),
        (storage, 0, 0, outside),
    ];
    for (kind, offset, range, expected) in cases {
        assert_eq!(
            check_buffer(kind, &buffer, offset, range, &limits),
            expected,
            "{kind:?} at {offset} for {range}"
        );
    }
    drop(buffer);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn buffer_writes_need_the_descriptors_usage() {
    let Some(test) = test_device("buffer_writes_need_the_descriptors_usage") else {
        return;
    };
    let uniform = buffer(&test, vk::BufferUsageFlags::UNIFORM_BUFFER);
    let storage = buffer(&test, vk::BufferUsageFlags::STORAGE_BUFFER);
    let write = |kind, buffer| {
        let buffers = [BufferBinding {
            buffer,
            offset: 0,
            range: 64,
        }];
        let write = DescriptorWrite::Buffers {
            binding: 0,
            first_element: 0,
            buffers: &buffers,
        };
        written(&set_of_one(&test, kind), write)
    };
    let missing = |usage| Err(DescriptorError::MissingUsage(usage));
    let cases = [
        (T::UNIFORM_BUFFER, "UNIFORM_BUFFER", &uniform, &storage),
        (
            T::UNIFORM_BUFFER_DYNAMIC,
            "UNIFORM_BUFFER",
            &uniform,
            &storage,
        ),
        (T::STORAGE_BUFFER, "STORAGE_BUFFER", &storage, &uniform),
        (
            T::STORAGE_BUFFER_DYNAMIC,
            "STORAGE_BUFFER",
            &storage,
            &uniform,
        ),
    ];
    for (kind, usage, fitting, other) in cases {
        assert_eq!(write(kind, fitting), Ok(()), "{kind:?}");
        assert_eq!(write(kind, other), missing(usage), "{kind:?}");
    }
    drop((uniform, storage));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn texel_writes_need_the_descriptors_usage() {
    let Some(test) = test_device("texel_writes_need_the_descriptors_usage") else {
        return;
    };
    let view = |usage| {
        let buffer = buffer(&test, usage);
        BufferView::new(&buffer, "texels", vk::Format::R32_UINT, 0, 256).unwrap()
    };
    let uniform = view(vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER);
    let storage = view(vk::BufferUsageFlags::STORAGE_TEXEL_BUFFER);
    let write = |kind, view| {
        let write = DescriptorWrite::TexelBuffers {
            binding: 0,
            first_element: 0,
            views: &[view],
        };
        written(&set_of_one(&test, kind), write)
    };
    let missing = |usage| Err(DescriptorError::MissingUsage(usage));
    let kind = vk::DescriptorType::UNIFORM_TEXEL_BUFFER;
    assert_eq!(write(kind, &uniform), Ok(()));
    assert_eq!(write(kind, &storage), missing("UNIFORM_TEXEL_BUFFER"));
    let kind = vk::DescriptorType::STORAGE_TEXEL_BUFFER;
    assert_eq!(write(kind, &storage), Ok(()));
    assert_eq!(write(kind, &uniform), missing("STORAGE_TEXEL_BUFFER"));
    drop((uniform, storage));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn image_writes_need_the_descriptors_usage() {
    let Some(test) = test_device("image_writes_need_the_descriptors_usage") else {
        return;
    };
    let view = |usage| {
        let image = image(&test, RGBA8, usage);
        let desc = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
        ImageView::new(&image, &desc).unwrap()
    };
    let sampled = view(vk::ImageUsageFlags::SAMPLED);
    let storage = view(vk::ImageUsageFlags::STORAGE);
    let input = view(vk::ImageUsageFlags::INPUT_ATTACHMENT);
    let cases = [
        (T::SAMPLED_IMAGE, "SAMPLED", &sampled, &storage),
        (T::STORAGE_IMAGE, "STORAGE", &storage, &sampled),
        (T::INPUT_ATTACHMENT, "INPUT_ATTACHMENT", &input, &sampled),
    ];
    for (kind, usage, fitting, other) in cases {
        let stages = if kind == T::INPUT_ATTACHMENT {
            vk::ShaderStageFlags::FRAGMENT
        } else {
            vk::ShaderStageFlags::COMPUTE
        };
        let desc = SetLayoutDesc {
            bindings: vec![BindingDesc::new(0, kind, 1, stages)],
            backing: SetBacking::Pool,
        };
        let set = set_of(&test, &desc);
        let write = |view| {
            let images = [ImageBinding {
                view,
                layout: GENERAL,
                sampler: None,
            }];
            let write = DescriptorWrite::Images {
                binding: 0,
                first_element: 0,
                images: &images,
            };
            written(&set, write)
        };
        assert_eq!(write(fitting), Ok(()), "{kind:?}");
        let missing = Err(DescriptorError::MissingUsage(usage));
        assert_eq!(write(other), missing, "{kind:?}");
    }
    drop((sampled, storage, input));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn only_combined_bindings_without_their_own_samplers_take_one() {
    let Some(test) = test_device("only_combined_bindings_without_their_own_samplers_take_one")
    else {
        return;
    };
    let sampler = SamplerCache::new(&test.device)
        .get(&SamplerDesc::linear())
        .unwrap();
    let image = image(&test, RGBA8, vk::ImageUsageFlags::SAMPLED);
    let desc = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
    let view = ImageView::new(&image, &desc).unwrap();
    let combined = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    let plain = set_of_one(&test, combined);
    let fixed = set_of(&test, &immutable(combined, core::slice::from_ref(&sampler)));
    let sampled = set_of_one(&test, vk::DescriptorType::SAMPLED_IMAGE);
    let write = |set, sampler| {
        let images = [ImageBinding {
            view: &view,
            layout: READ_ONLY,
            sampler,
        }];
        let write = DescriptorWrite::Images {
            binding: 0,
            first_element: 0,
            images: &images,
        };
        written(set, write)
    };
    let missing = Err(DescriptorError::Invalid(
        "combined image samplers need a sampler unless the binding has immutable ones",
    ));
    let extra = Err(DescriptorError::Invalid(
        "a sampler is given only to combined bindings without immutable samplers",
    ));
    let cases = [
        ("plain with", &plain, Some(&sampler), Ok(())),
        ("plain without", &plain, None, missing),
        ("immutable with", &fixed, Some(&sampler), extra.clone()),
        ("immutable without", &fixed, None, Ok(())),
        ("sampled with", &sampled, Some(&sampler), extra),
        ("sampled without", &sampled, None, Ok(())),
    ];
    for (case, set, sampler, expected) in cases {
        assert_eq!(write(set, sampler), expected, "{case}");
    }
    drop((plain, fixed, sampled, view, image, sampler));
    test.finish();
}
