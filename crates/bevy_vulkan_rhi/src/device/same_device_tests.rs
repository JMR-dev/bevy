//! Device tests that one device's objects are refused by another's.

use alloc::string::{String, ToString};
use alloc::sync::Arc;

use ash::vk;

use super::DeviceShared;
use crate::barrier::Access;
use crate::buffer::Buffer;
use crate::commands::{CommandPool, IndexType};
use crate::descriptor::{
    BindingDesc, DescriptorAllocator, DescriptorSet, PipelineLayout, SetBacking, SetLayout,
    SetLayoutCache, SetLayoutDesc,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::format::format_features;
use crate::image::{HostImageRegion, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, MemoryAllocator, MemoryUsage};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::{ComputePipelineDesc, Pipeline, PipelineCache, ShaderModule, ShaderStage};
use crate::render_pass::{Framebuffer, RenderPass, RenderPassDesc, SubpassDesc};
use crate::sampler::{SamplerCache, SamplerDesc};
use crate::staging::StagingRing;
use crate::test_fixture::Fixture;
use crate::test_support::{skip, test_device, test_device_offering};

const SCALE: &[u8] = include_bytes!("../test_shaders/scale.comp.spv");
const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const EXTENT: vk::Extent2D = vk::Extent2D {
    width: 4,
    height: 4,
};

const BUFFER: &str = "the buffer is from another device";
const PIPELINE_LAYOUT: &str = "the pipeline layout is from another device";
const SET_LAYOUT: &str = "the set layout is from another device";

/// One of each object, all made on one device.
struct Objects {
    fixture: Fixture,
    buffer: Arc<Buffer>,
    set_layout: Arc<SetLayout>,
    set: Arc<DescriptorSet>,
    layout: Arc<PipelineLayout>,
    module: Arc<ShaderModule>,
    cache: Arc<PipelineCache>,
    pipeline: Arc<Pipeline>,
}

impl Objects {
    fn on(device: &Arc<DeviceShared>) -> Self {
        let fixture = Fixture::on(device);
        let usage = vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::INDEX_BUFFER;
        let buffer = fixture.buffer(&[0; 64], usage, MemoryUsage::Upload);
        let set_layout = SetLayoutCache::new(device).get(&storage_buffers()).unwrap();
        let set = DescriptorAllocator::new(device)
            .allocate(&set_layout, "set")
            .unwrap();
        let push = vk::PushConstantRange {
            stage_flags: COMPUTE,
            offset: 0,
            size: 4,
        };
        let layouts = core::slice::from_ref(&set_layout);
        let layout = PipelineLayout::new(device, "layout", layouts, &[push]).unwrap();
        let module = test_module(device, "scale", SCALE);
        let stage = ShaderStage::new(COMPUTE, &module);
        let desc = ComputePipelineDesc::new("scale", &layout, stage);
        let pipeline = Pipeline::compute(&desc).unwrap();
        Self {
            fixture,
            buffer,
            set_layout,
            set,
            layout,
            module,
            cache: PipelineCache::new(device, "cache").unwrap(),
            pipeline,
        }
    }

    fn view(&self) -> Arc<ImageView> {
        let desc = ImageDesc {
            extent: EXTENT.into(),
            ..ImageDesc::new("target", FORMAT, vk::ImageUsageFlags::COLOR_ATTACHMENT)
        };
        let image = Image::new(&self.fixture.allocator, &desc).unwrap();
        let whole = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
        ImageView::new(&image, &whole).unwrap()
    }
}

/// The two storage buffers the scale shader reads and writes.
fn storage_buffers() -> SetLayoutDesc {
    let binding = |number| BindingDesc::new(number, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE);
    SetLayoutDesc {
        bindings: vec![binding(0), binding(1)],
        backing: SetBacking::Pool,
    }
}

fn one_color_pass(device: &Arc<DeviceShared>) -> Arc<RenderPass> {
    let layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
    let attachment = vk::AttachmentDescription2::default()
        .format(FORMAT)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .final_layout(layout);
    let colors = [vk::AttachmentReference2::default()
        .layout(layout)
        .aspect_mask(vk::ImageAspectFlags::COLOR)];
    let desc = RenderPassDesc {
        name: "one color",
        attachments: &[attachment],
        subpasses: &[SubpassDesc::colors(&colors)],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    RenderPass::new(device, &desc).unwrap()
}

/// Why `result` was refused.
fn refusal<T>(result: Result<T, VulkanError>) -> String {
    match result {
        Ok(_) => "accepted".to_string(),
        Err(error) => error.to_string(),
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn descriptor_objects_refuse_another_devices_layouts_and_samplers() {
    let name = "descriptor_objects_refuse_another_devices_layouts_and_samplers";
    let Some(test) = test_device(name) else {
        return;
    };
    let foreign = Objects::on(&test.another_device());
    let set = DescriptorAllocator::new(&test.device).allocate(&foreign.set_layout, "foreign");
    assert_eq!(refusal(set), SET_LAYOUT);
    let set_layouts = core::slice::from_ref(&foreign.set_layout);
    let layout = PipelineLayout::new(&test.device, "foreign", set_layouts, &[]);
    assert_eq!(refusal(layout), SET_LAYOUT);
    let sampler = SamplerCache::new(foreign.set_layout.device())
        .get(&SamplerDesc::linear())
        .unwrap();
    let binding = BindingDesc::new(0, vk::DescriptorType::SAMPLER, 1, COMPUTE)
        .with_immutable_samplers(&[sampler]);
    let desc = SetLayoutDesc {
        bindings: vec![binding],
        backing: SetBacking::Pool,
    };
    let set_layout = SetLayoutCache::new(&test.device).get(&desc);
    assert_eq!(
        refusal(set_layout),
        "the immutable sampler is from another device"
    );
    drop((foreign, desc));
    test.finish();
}

/// An image of `device`'s that host copies may use.
fn host_copied_image(device: &Arc<DeviceShared>) -> Arc<Image> {
    let allocator = MemoryAllocator::new(device, AllocatorConfig::default()).unwrap();
    let usage = vk::ImageUsageFlags::HOST_TRANSFER_EXT | vk::ImageUsageFlags::SAMPLED;
    let desc = ImageDesc {
        extent: EXTENT.into(),
        ..ImageDesc::new("host copied", FORMAT, usage)
    };
    Image::new(&allocator, &desc).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn host_copies_refuse_images_of_two_devices() {
    const TEST: &str = "host_copies_refuse_images_of_two_devices";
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
    if !format_features(&test.device, FORMAT)
        .optimal
        .contains(needed)
    {
        skip(TEST, &"RGBA8 doesn't support host image transfer");
        return test.finish();
    }
    let own = host_copied_image(&test.device);
    let foreign = host_copied_image(&test.another_device_with(&request));
    let region = HostImageRegion::whole_level(&own, 0, vk::ImageAspectFlags::COLOR).unwrap();
    let general = vk::ImageLayout::GENERAL;
    for (src, dst) in [(&own, &foreign), (&foreign, &own)] {
        // SAFETY: the call refuses the images before touching either.
        let copied =
            unsafe { Image::copy_on_host(src, general, dst, general, &[region.as_image_copy()]) };
        assert_eq!(
            refusal(copied),
            "the destination image is from another device"
        );
    }
    drop((own, foreign));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn command_lists_refuse_another_devices_objects() {
    let Some(test) = test_device("command_lists_refuse_another_devices_objects") else {
        return;
    };
    let own = Objects::on(&test.device);
    let foreign = Objects::on(&test.another_device());
    let mut pool = CommandPool::new(&own.fixture.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let buffer = &foreign.buffer;
    let barrier = recorder.buffer_barrier(buffer, &[Access::TransferWrite], &[Access::HostRead]);
    assert_eq!(refusal(barrier), BUFFER);
    let vertices = recorder.bind_vertex_buffers(0, &[(buffer, 0)]);
    assert_eq!(refusal(vertices), BUFFER);
    let strided = recorder.bind_vertex_buffers_with_strides(0, &[(buffer, 0, 4)]);
    assert_eq!(refusal(strided), BUFFER);
    let indices = recorder.bind_index_buffer(buffer, 0, None, IndexType::U16);
    assert_eq!(refusal(indices), BUFFER);
    let pipeline = recorder.bind_pipeline(&foreign.pipeline);
    assert_eq!(refusal(pipeline), "the pipeline is from another device");
    let push = recorder.push_constants(&foreign.layout, COMPUTE, 0, &[0; 4]);
    assert_eq!(refusal(push), PIPELINE_LAYOUT);
    let point = vk::PipelineBindPoint::COMPUTE;
    let layout = recorder.bind_descriptor_sets(point, &foreign.layout, 0, &[&own.set], &[]);
    assert_eq!(refusal(layout), PIPELINE_LAYOUT);
    let set = recorder.bind_descriptor_sets(point, &own.layout, 0, &[&foreign.set], &[]);
    assert_eq!(refusal(set), "the descriptor set is from another device");
    drop(recorder.finish().unwrap());
    drop((pool, own, foreign));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn creation_refuses_another_devices_objects() {
    let Some(test) = test_device("creation_refuses_another_devices_objects") else {
        return;
    };
    let own = Objects::on(&test.device);
    let foreign = Objects::on(&test.another_device());
    let foreign_stage = ShaderStage::new(COMPUTE, &foreign.module);
    let module = Pipeline::compute(&ComputePipelineDesc::new(
        "module",
        &own.layout,
        foreign_stage,
    ));
    assert_eq!(refusal(module), "the shader module is from another device");
    let stage = ShaderStage::new(COMPUTE, &own.module);
    let cached = ComputePipelineDesc::new("cache", &own.layout, stage).with_cache(&foreign.cache);
    let another_cache = "the pipeline cache is from another device";
    assert_eq!(refusal(Pipeline::compute(&cached)), another_cache);
    assert_eq!(refusal(own.cache.merge(&[&foreign.cache])), another_cache);
    let ring = StagingRing::new(&foreign.fixture.allocator, &own.fixture.timeline, 256);
    assert_eq!(
        refusal(ring),
        "the allocator and timeline are for different devices"
    );
    let view = foreign.view();
    let framebuffer = Framebuffer::new(
        &one_color_pass(&test.device),
        "foreign view",
        &[&view],
        EXTENT,
        1,
    );
    assert_eq!(
        refusal(framebuffer),
        "invalid render pass: an image view is from another device"
    );
    drop((view, own, foreign));
    test.finish();
}
