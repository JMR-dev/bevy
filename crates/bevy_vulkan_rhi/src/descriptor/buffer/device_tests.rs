//! Device tests for descriptor heaps: compute shaders reading buffers,
//! images and embedded samplers through descriptor buffers.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{DescriptorHeap, HeapKind};
use crate::barrier::{Access, Contents, Shader};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, CommandRecorder, QueueTimeline};
use crate::descriptor::{
    BindingDesc, BufferBinding, DescriptorAllocator, DescriptorWrite, ImageBinding, PipelineLayout,
    SetBacking, SetLayoutCache, SetLayoutDesc,
};
use crate::device_request::DeviceRequest;
use crate::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::{ComputePipelineDesc, Pipeline, ShaderStage};
use crate::queue_selection::QueueRole;
use crate::sampler::{SamplerCache, SamplerDesc};
use crate::staging::StagingRing;
use crate::test_support::{test_device_offering, TestDevice};

const SCALE: &[u8] = include_bytes!("../../test_shaders/scale.comp.spv");
const SAMPLE: &[u8] = include_bytes!("../../test_shaders/sample.comp.spv");
const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const POINT: vk::PipelineBindPoint = vk::PipelineBindPoint::COMPUTE;
const WAIT: Duration = Duration::from_secs(10);
const VALUES: u32 = 256;

fn device(test_name: &'static str) -> Option<TestDevice> {
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::descriptor_buffer::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceDescriptorBufferFeaturesEXT| f.descriptor_buffer(true));
    test_device_offering(test_name, &request)
}

fn storage(
    allocator: &Arc<MemoryAllocator>,
    name: &str,
    memory: MemoryUsage,
    size: u64,
) -> Arc<Buffer> {
    let desc = BufferDesc {
        name,
        size,
        usage: vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

fn compute(test: &TestDevice, layout: &Arc<PipelineLayout>, spirv: &[u8]) -> Arc<Pipeline> {
    let module = test_module(&test.device, "shader", spirv);
    let stage = ShaderStage::new(COMPUTE, &module);
    test_pipelines::compute(&ComputePipelineDesc::new(
        "descriptor buffer",
        layout,
        stage,
    ))
    .unwrap()
}

/// Submits `recorder`'s list and waits for it, then releases what it held.
fn run(timeline: &Arc<QueueTimeline>, recorder: CommandRecorder<'_>) {
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores; each test orders its own work with barriers.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());
    timeline.maintain(usize::MAX);
}

fn two_storage_buffers() -> SetLayoutDesc {
    SetLayoutDesc {
        bindings: vec![
            BindingDesc::new(0, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE),
            BindingDesc::new(1, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE),
        ],
        backing: SetBacking::Buffer,
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn dispatches_through_a_descriptor_heap() {
    let Some(test) = device("dispatches_through_a_descriptor_heap") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let size = u64::from(VALUES) * 4;
    let source = storage(&allocator, "source", MemoryUsage::Upload, size);
    let destination = storage(&allocator, "destination", MemoryUsage::Readback, size);
    let input: Vec<u8> = (0..VALUES).flat_map(u32::to_ne_bytes).collect();
    source.map().unwrap().write(0, &input).unwrap();

    let layouts = SetLayoutCache::new(&test.device);
    let set_layout = layouts.get(&two_storage_buffers()).unwrap();
    let push = [vk::PushConstantRange {
        stage_flags: COMPUTE,
        offset: 0,
        size: 4,
    }];
    let layout = PipelineLayout::new(
        &test.device,
        "scale",
        core::slice::from_ref(&set_layout),
        &push,
    )
    .unwrap();
    assert!(layout.uses_descriptor_buffers());
    let pipeline = compute(&test, &layout, SCALE);

    let mut heap = DescriptorHeap::new(&allocator, "heap", HeapKind::Resources, 4096).unwrap();
    let set = heap.allocate(&set_layout).unwrap();
    let (src, dst) = (
        [BufferBinding::whole(&source)],
        [BufferBinding::whole(&destination)],
    );
    // SAFETY: the set is new, so nothing reads it.
    unsafe {
        set.write(&[
            DescriptorWrite::Buffers {
                binding: 0,
                first_element: 0,
                buffers: &src,
            },
            DescriptorWrite::Buffers {
                binding: 1,
                first_element: 0,
                buffers: &dst,
            },
        ])
    }
    .unwrap();

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "heap").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder.bind_pipeline(&pipeline).unwrap();
    let unbound = recorder.set_descriptor_buffer_offsets(POINT, &layout, 0, &[&set]);
    assert!(unbound.is_err(), "offsets into an unbound heap");
    recorder.bind_descriptor_heaps(&[&heap]).unwrap();
    recorder
        .set_descriptor_buffer_offsets(POINT, &layout, 0, &[&set])
        .unwrap();
    recorder
        .push_constants(&layout, COMPUTE, 0, &3_u32.to_ne_bytes())
        .unwrap();
    // SAFETY: host writes before submission are visible to the dispatch, and
    // the barrier orders its writes before the host reads.
    unsafe { recorder.dispatch(VALUES / 64, 1, 1) }.unwrap();
    let written = [Access::ShaderStorageWrite(Shader::Compute)];
    recorder
        .buffer_barrier(&destination, &written, &[Access::HostRead])
        .unwrap();
    run(&timeline, recorder);

    let mut output = vec![0_u8; input.len()];
    destination.map().unwrap().read(0, &mut output).unwrap();
    for (index, value) in output.as_chunks::<4>().0.iter().enumerate() {
        assert_eq!(
            u32::from_ne_bytes(*value),
            index as u32 * 3,
            "value {index}"
        );
    }

    assert!(heap.reset().is_err(), "the set still holds the heap");
    drop(set);
    heap.reset().unwrap();
    drop((pool, timeline, pipeline, layout, set_layout, layouts, heap));
    drop((source, destination, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_sets_where_they_cannot_live() {
    let Some(test) = device("refuses_sets_where_they_cannot_live") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let layouts = SetLayoutCache::new(&test.device);
    let buffered = layouts.get(&two_storage_buffers()).unwrap();
    let samplers = DescriptorHeap::new(&allocator, "samplers", HeapKind::Samplers, 4096).unwrap();
    assert!(
        samplers.allocate(&buffered).is_err(),
        "storage buffers in a sampler heap"
    );
    let pooled = layouts
        .get(&SetLayoutDesc {
            backing: SetBacking::Pool,
            ..two_storage_buffers()
        })
        .unwrap();
    let resources = DescriptorHeap::new(&allocator, "resources", HeapKind::Resources, 64).unwrap();
    assert!(
        resources.allocate(&pooled).is_err(),
        "a pooled layout in a heap"
    );
    assert!(DescriptorAllocator::new(&test.device)
        .allocate(&buffered, "set")
        .is_err());
    let mixed = PipelineLayout::new(
        &test.device,
        "mixed",
        &[buffered.clone(), pooled.clone()],
        &[],
    );
    assert!(mixed.is_err(), "pooled and buffered sets in one layout");
    drop((
        mixed, resources, samplers, pooled, buffered, layouts, allocator,
    ));
    test.finish();
}

/// A 2x2 image holding red, green, blue and white, ready to sample.
fn texels(allocator: &Arc<MemoryAllocator>, timeline: &Arc<QueueTimeline>) -> Arc<ImageView> {
    let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
    let extent = vk::Extent3D {
        width: 2,
        height: 2,
        depth: 1,
    };
    let desc = ImageDesc {
        extent,
        ..ImageDesc::new("texels", vk::Format::R8G8B8A8_UNORM, usage)
    };
    let image = Image::new(allocator, &desc).unwrap();
    let ring = StagingRing::new(allocator, timeline, 1 << 12).unwrap();
    let bytes = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
    ];
    let slice = ring.write(&bytes, 4, WAIT).unwrap();
    let layers = vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1);
    let region = vk::BufferImageCopy::default()
        .image_subresource(layers)
        .image_extent(extent);
    let range = full_range(&image);
    let mut pool = CommandPool::new(timeline, "upload").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the barriers move the image to the transfer layout and then to
    // the sampled layout, ordering the copy between them.
    unsafe {
        recorder
            .image_barrier_on(
                &image,
                range,
                &[],
                &[Access::TransferWrite],
                Contents::Discard,
            )
            .unwrap();
        recorder
            .upload_to_image(
                &slice,
                &image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                region,
            )
            .unwrap();
        let sampled = [Access::ShaderSampledRead(Shader::Compute)];
        recorder
            .image_barrier_on(
                &image,
                range,
                &[Access::TransferWrite],
                &sampled,
                Contents::Keep,
            )
            .unwrap();
    }
    run(timeline, recorder);
    drop((slice, ring, pool));
    ImageView::new(
        &image,
        &ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D),
    )
    .unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn samples_through_an_embedded_sampler() {
    let Some(test) = device("samples_through_an_embedded_sampler") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let view = texels(&allocator, &timeline);
    let output = storage(&allocator, "texels", MemoryUsage::Readback, 64);

    let samplers = SamplerCache::new(&test.device);
    let nearest = samplers.get(&SamplerDesc::default()).unwrap();
    let layouts = SetLayoutCache::new(&test.device);
    let embedded = SetLayoutDesc {
        bindings: vec![BindingDesc::new(0, vk::DescriptorType::SAMPLER, 1, COMPUTE)
            .with_immutable_samplers(core::slice::from_ref(&nearest))],
        backing: SetBacking::EmbeddedSamplers,
    };
    let resources = SetLayoutDesc {
        bindings: vec![
            BindingDesc::new(0, vk::DescriptorType::SAMPLED_IMAGE, 1, COMPUTE),
            BindingDesc::new(1, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE),
        ],
        backing: SetBacking::Buffer,
    };
    let set_layouts = [
        layouts.get(&embedded).unwrap(),
        layouts.get(&resources).unwrap(),
    ];
    let layout = PipelineLayout::new(&test.device, "sample", &set_layouts, &[]).unwrap();
    let pipeline = compute(&test, &layout, SAMPLE);

    let heap = DescriptorHeap::new(&allocator, "heap", HeapKind::Resources, 4096).unwrap();
    let set = heap.allocate(&set_layouts[1]).unwrap();
    let image = [ImageBinding {
        view: &view,
        layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        sampler: None,
    }];
    let buffer = [BufferBinding::whole(&output)];
    // SAFETY: the set is new, and the image is in the sampled layout.
    unsafe {
        set.write(&[
            DescriptorWrite::Images {
                binding: 0,
                first_element: 0,
                images: &image,
            },
            DescriptorWrite::Buffers {
                binding: 1,
                first_element: 0,
                buffers: &buffer,
            },
        ])
    }
    .unwrap();

    let mut pool = CommandPool::new(&timeline, "sample").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder.bind_pipeline(&pipeline).unwrap();
    assert!(
        recorder.bind_embedded_samplers(POINT, &layout, 1).is_err(),
        "set 1 isn't embedded"
    );
    recorder.bind_embedded_samplers(POINT, &layout, 0).unwrap();
    recorder.bind_descriptor_heaps(&[&heap]).unwrap();
    recorder
        .set_descriptor_buffer_offsets(POINT, &layout, 1, &[&set])
        .unwrap();
    // SAFETY: the upload finished before this list, and the barrier orders
    // the shader's writes before the host reads.
    unsafe { recorder.dispatch(1, 1, 1) }.unwrap();
    let written = [Access::ShaderStorageWrite(Shader::Compute)];
    recorder
        .buffer_barrier(&output, &written, &[Access::HostRead])
        .unwrap();
    run(&timeline, recorder);

    let mut bytes = [0_u8; 64];
    output.map().unwrap().read(0, &mut bytes).unwrap();
    let read: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_ne_bytes(*b))
        .collect();
    let expected = [
        1., 0., 0., 1., 0., 1., 0., 1., 0., 0., 1., 1., 1., 1., 1., 1.,
    ];
    assert_eq!(read, expected);
    drop((
        pool,
        timeline,
        set,
        heap,
        pipeline,
        layout,
        set_layouts,
        layouts,
    ));
    drop((nearest, samplers, output, view, allocator));
    test.finish();
}
