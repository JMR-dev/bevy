//! Device tests for descriptor pools, sets, writes and binds.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::layout_tests::bindless_request;
use super::SetBacking;
use super::{
    BindingDesc, BufferBinding, DescriptorAllocator, DescriptorError, DescriptorWrite,
    ImageBinding, PipelineLayout, SetLayoutCache, SetLayoutDesc,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::buffer_view::BufferView;
use crate::commands::{CommandPool, QueueTimeline};
use crate::error::VulkanError;
use crate::image::{Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::sampler::{SamplerCache, SamplerDesc};
use crate::test_support::{test_device, test_device_offering, TestDevice};

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const COMPUTE_POINT: vk::PipelineBindPoint = vk::PipelineBindPoint::COMPUTE;
const READ_ONLY: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;

struct Resources {
    allocator: Arc<MemoryAllocator>,
    buffer: Arc<Buffer>,
    view: Arc<ImageView>,
}

fn resources(test: &TestDevice) -> Resources {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let usage = vk::BufferUsageFlags::UNIFORM_BUFFER
        | vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::STORAGE_TEXEL_BUFFER;
    let desc = BufferDesc {
        name: "data",
        size: 4096,
        usage,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&allocator, &desc).unwrap();
    let image = Image::new(
        &allocator,
        &ImageDesc::new(
            "texture",
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::SAMPLED,
        ),
    )
    .unwrap();
    let view = ImageView::new(
        &image,
        &ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D),
    )
    .unwrap();
    Resources {
        allocator,
        buffer,
        view,
    }
}

fn mixed_layout() -> SetLayoutDesc {
    SetLayoutDesc {
        bindings: vec![
            BindingDesc::new(0, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, 1, COMPUTE),
            BindingDesc::new(1, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE),
            BindingDesc::new(2, vk::DescriptorType::COMBINED_IMAGE_SAMPLER, 1, COMPUTE),
            BindingDesc::new(3, vk::DescriptorType::STORAGE_TEXEL_BUFFER, 1, COMPUTE),
        ],
        backing: SetBacking::Pool,
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn writes_and_binds_sets_that_retain_their_resources() {
    let Some(test) = test_device("writes_and_binds_sets_that_retain_their_resources") else {
        return;
    };
    let Resources {
        allocator,
        buffer,
        view,
    } = resources(&test);
    let samplers = SamplerCache::new(&test.device);
    let sampler = samplers.get(&SamplerDesc::linear()).unwrap();
    let texels = BufferView::new(&buffer, "texels", vk::Format::R32_UINT, 0, 1024).unwrap();
    let layout = SetLayoutCache::new(&test.device)
        .get(&mixed_layout())
        .unwrap();
    let descriptors = DescriptorAllocator::new(&test.device);
    let set = descriptors.allocate(&layout, "mixed").unwrap();
    let uniform = [BufferBinding {
        buffer: &buffer,
        offset: 0,
        range: 64,
    }];
    let storage = [BufferBinding::whole(&buffer)];
    let missing_sampler = [ImageBinding {
        view: &view,
        layout: READ_ONLY,
        sampler: None,
    }];
    // SAFETY: the set is new, so no submission uses it.
    let refused = unsafe {
        set.write(&[DescriptorWrite::Images {
            binding: 2,
            first_element: 0,
            images: &missing_sampler,
        }])
    };
    assert!(matches!(
        refused,
        Err(VulkanError::Descriptor(DescriptorError::Invalid(_)))
    ));
    let images = [ImageBinding {
        sampler: Some(&sampler),
        ..missing_sampler[0]
    }];
    let buffer_count = Arc::strong_count(&buffer);
    // SAFETY: as above.
    unsafe {
        set.write(&[
            DescriptorWrite::Buffers {
                binding: 0,
                first_element: 0,
                buffers: &uniform,
            },
            DescriptorWrite::Buffers {
                binding: 1,
                first_element: 0,
                buffers: &storage,
            },
            DescriptorWrite::Images {
                binding: 2,
                first_element: 0,
                images: &images,
            },
            DescriptorWrite::TexelBuffers {
                binding: 3,
                first_element: 0,
                views: &[&texels],
            },
        ])
    }
    .unwrap();
    assert_eq!(
        Arc::strong_count(&buffer),
        buffer_count + 3,
        "two buffer bindings and the texel binding hold it"
    );

    let pipeline_layout =
        PipelineLayout::new(&test.device, "mixed", core::slice::from_ref(&layout), &[]).unwrap();
    let alignment =
        u32::try_from(test.device.limits().min_uniform_buffer_offset_alignment).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "binds").unwrap();
    let mut recorder = pool.begin().unwrap();
    let no_offset = recorder.bind_descriptor_sets(COMPUTE_POINT, &pipeline_layout, 0, &[&set], &[]);
    assert!(matches!(
        no_offset,
        Err(VulkanError::Descriptor(DescriptorError::Invalid(_)))
    ));
    let past_end =
        recorder.bind_descriptor_sets(COMPUTE_POINT, &pipeline_layout, 0, &[&set], &[4096]);
    assert!(matches!(
        past_end,
        Err(VulkanError::Descriptor(DescriptorError::Invalid(_)))
    ));
    recorder
        .bind_descriptor_sets(COMPUTE_POINT, &pipeline_layout, 0, &[&set], &[alignment])
        .unwrap();
    let list = recorder.finish().unwrap();
    drop((set, texels, pipeline_layout));
    // SAFETY: no semaphores; the list only binds a set.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    timeline.maintain(usize::MAX);
    assert_eq!(
        Arc::strong_count(&buffer),
        buffer_count - 1,
        "the set and texel view released the buffer"
    );
    drop((
        pool,
        timeline,
        descriptors,
        layout,
        sampler,
        samplers,
        view,
        buffer,
        allocator,
    ));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn grows_pools_and_reuses_freed_sets() {
    let Some(test) = test_device("grows_pools_and_reuses_freed_sets") else {
        return;
    };
    let layout = SetLayoutCache::new(&test.device)
        .get(&mixed_layout())
        .unwrap();
    let descriptors = DescriptorAllocator::new(&test.device);
    let sets: Vec<_> = (0..100)
        .map(|_| descriptors.allocate(&layout, "many").unwrap())
        .collect();
    assert_eq!(descriptors.pool_count(), 2, "64 sets, then 128");
    drop(sets);
    let again: Vec<_> = (0..100)
        .map(|_| descriptors.allocate(&layout, "again").unwrap())
        .collect();
    assert_eq!(descriptors.pool_count(), 2, "freed sets are reused");
    drop((again, descriptors, layout));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn variable_count_sets_leave_no_pools_behind() {
    let Some(test) = test_device_offering(
        "variable_count_sets_leave_no_pools_behind",
        &bindless_request(),
    ) else {
        return;
    };
    let flags = vk::DescriptorBindingFlags::PARTIALLY_BOUND
        | vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT;
    let desc = SetLayoutDesc {
        bindings: vec![
            BindingDesc::new(0, vk::DescriptorType::SAMPLED_IMAGE, 1024, COMPUTE).with_flags(flags),
        ],
        backing: SetBacking::Pool,
    };
    let layout = SetLayoutCache::new(&test.device).get(&desc).unwrap();
    let descriptors = DescriptorAllocator::new(&test.device);
    for count in 1..=50 {
        let sets = [(); 2].map(|()| {
            descriptors
                .allocate_variable(&layout, count, "growing")
                .unwrap()
        });
        assert_eq!(sets[1].variable_count(), count);
    }
    assert_eq!(descriptors.pool_count(), 0);
    drop((descriptors, layout));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn updates_bindless_sets_after_binding() {
    let Some(test) =
        test_device_offering("updates_bindless_sets_after_binding", &bindless_request())
    else {
        return;
    };
    let Resources {
        allocator,
        buffer,
        view,
    } = resources(&test);
    let flags = vk::DescriptorBindingFlags::UPDATE_AFTER_BIND
        | vk::DescriptorBindingFlags::PARTIALLY_BOUND
        | vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT;
    let desc = SetLayoutDesc {
        bindings: vec![
            BindingDesc::new(0, vk::DescriptorType::SAMPLED_IMAGE, 1024, COMPUTE).with_flags(flags),
        ],
        backing: SetBacking::Pool,
    };
    let layout = SetLayoutCache::new(&test.device).get(&desc).unwrap();
    let descriptors = DescriptorAllocator::new(&test.device);
    assert!(
        descriptors.allocate(&layout, "no count").is_err(),
        "variable-count layouts need a count"
    );
    let set = descriptors
        .allocate_variable(&layout, 16, "bindless")
        .unwrap();
    let images = [ImageBinding {
        view: &view,
        layout: READ_ONLY,
        sampler: None,
    }];
    // SAFETY: the binding updates after bind and no submission is pending.
    let past_count = unsafe {
        set.write(&[DescriptorWrite::Images {
            binding: 0,
            first_element: 16,
            images: &images,
        }])
    };
    assert!(past_count.is_err());

    let pipeline_layout = PipelineLayout::new(
        &test.device,
        "bindless",
        core::slice::from_ref(&layout),
        &[],
    )
    .unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "bindless").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder
        .bind_descriptor_sets(COMPUTE_POINT, &pipeline_layout, 0, &[&set], &[])
        .unwrap();
    // SAFETY: update-after-bind allows writing between binding and submitting.
    unsafe {
        set.write(&[DescriptorWrite::Images {
            binding: 0,
            first_element: 15,
            images: &images,
        }])
    }
    .unwrap();
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores; the list only binds a set.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    timeline.maintain(usize::MAX);
    drop((
        set,
        pipeline_layout,
        pool,
        timeline,
        descriptors,
        layout,
        view,
        buffer,
        allocator,
    ));
    test.finish();
}
