//! Device tests for compute pipelines: shaders read and write through
//! descriptor sets, push constants and specialization constants.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{
    spirv_words, ComputePipelineDesc, PipelineCache, PipelineError, ShaderStage, Specialization,
};
use crate::barrier::{Access, Shader};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, QueueTimeline};
use crate::descriptor::SetBacking;
use crate::descriptor::{
    BindingDesc, BufferBinding, DescriptorAllocator, DescriptorSet, DescriptorWrite,
    PipelineLayout, SetLayoutCache, SetLayoutDesc,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, test_device_offering, TestDevice};

pub(crate) const SCALE: &[u8] = include_bytes!("../test_shaders/scale.comp.spv");
pub(crate) const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
pub(crate) const VALUES: u32 = 256;

pub(crate) fn storage(
    allocator: &Arc<MemoryAllocator>,
    name: &str,
    memory: MemoryUsage,
) -> Arc<Buffer> {
    let size = u64::from(VALUES) * 4;
    let desc = BufferDesc {
        name,
        size,
        usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

/// The scale shader's pipeline layout: two storage buffers and a `uint`.
pub(crate) fn scale_layout(test: &TestDevice) -> (SetLayoutCache, Arc<PipelineLayout>) {
    let layouts = SetLayoutCache::new(&test.device);
    let set = layouts
        .get(&SetLayoutDesc {
            bindings: vec![
                BindingDesc::new(0, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE),
                BindingDesc::new(1, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE),
            ],
            backing: SetBacking::Pool,
        })
        .unwrap();
    let push = [vk::PushConstantRange {
        stage_flags: COMPUTE,
        offset: 0,
        size: 4,
    }];
    let layout = PipelineLayout::new(&test.device, "scale", &[set], &push).unwrap();
    (layouts, layout)
}

/// A set of the scale layout that reads `source` and writes `destination`.
pub(crate) fn scale_set(
    descriptors: &DescriptorAllocator,
    layout: &PipelineLayout,
    (source, destination): (&Arc<Buffer>, &Arc<Buffer>),
) -> Arc<DescriptorSet> {
    let set = descriptors
        .allocate(&layout.set_layouts()[0], "scale")
        .unwrap();
    let (src, dst) = (
        [BufferBinding::whole(source)],
        [BufferBinding::whole(destination)],
    );
    // SAFETY: the set is new, so no submission uses it.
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
    set
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn dispatches_a_shader_reading_through_descriptors() {
    let Some(test) = test_device("dispatches_a_shader_reading_through_descriptors") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let source = storage(&allocator, "source", MemoryUsage::Upload);
    let destination = storage(&allocator, "destination", MemoryUsage::Readback);
    let input: Vec<u8> = (0..VALUES).flat_map(u32::to_ne_bytes).collect();
    source.map().unwrap().write(0, &input).unwrap();

    let (layouts, layout) = scale_layout(&test);
    let descriptors = DescriptorAllocator::new(&test.device);
    let set = scale_set(&descriptors, &layout, (&source, &destination));
    let module = test_module(&test.device, "scale", SCALE);
    let constants = Specialization::default().u32(0, 7);
    let stage = ShaderStage {
        specialization: Some(&constants),
        ..ShaderStage::new(COMPUTE, &module)
    };
    let cache = PipelineCache::new(&test.device, "scale").unwrap();
    let desc = ComputePipelineDesc::new("scale", &layout, stage).with_cache(&cache);
    let pipeline = test_pipelines::compute(&desc).unwrap();
    drop(module);

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "scale").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder.bind_pipeline(&pipeline).unwrap();
    recorder
        .bind_descriptor_sets(vk::PipelineBindPoint::COMPUTE, &layout, 0, &[&set], &[])
        .unwrap();
    recorder
        .push_constants(&layout, COMPUTE, 0, &3_u32.to_ne_bytes())
        .unwrap();
    let too_many = test.device.limits().max_compute_work_group_count[0].saturating_add(1);
    // SAFETY: refused before recording.
    assert!(unsafe { recorder.dispatch(too_many, 1, 1) }.is_err());
    // SAFETY: host writes before submission are visible to the dispatch, and
    // the barrier below orders its writes before the host reads.
    unsafe { recorder.dispatch(VALUES / 64, 1, 1) }.unwrap();
    let after = [Access::HostRead];
    recorder
        .buffer_barrier(
            &destination,
            &[Access::ShaderStorageWrite(Shader::Compute)],
            &after,
        )
        .unwrap();
    let list = recorder.finish().unwrap();
    drop((pipeline, set));
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    let mut output = vec![0_u8; input.len()];
    destination.map().unwrap().read(0, &mut output).unwrap();
    for (index, value) in output.as_chunks::<4>().0.iter().enumerate() {
        let value = u32::from_ne_bytes(*value);
        assert_eq!(value, index as u32 * 3 + 7, "value {index}");
    }
    timeline.maintain(usize::MAX);
    drop((
        pool,
        timeline,
        descriptors,
        layout,
        layouts,
        cache,
        source,
        destination,
        allocator,
    ));
    test.finish();
}

/// A request for compile-required checks and pipelines without modules.
fn cache_control_request() -> DeviceRequest {
    let mut request = DeviceRequest {
        extensions: vec![ash::khr::maintenance5::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan13Features| f.pipeline_creation_cache_control(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceMaintenance5FeaturesKHR| f.maintenance5(true));
    request
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn fails_fast_when_compiling_is_ruled_out() {
    let Some(test) = test_device_offering(
        "fails_fast_when_compiling_is_ruled_out",
        &cache_control_request(),
    ) else {
        return;
    };
    let (layouts, layout) = scale_layout(&test);
    let words = spirv_words(SCALE).unwrap();
    // SAFETY: `glslc` wrote the words.
    let stage = unsafe { ShaderStage::inline(COMPUTE, &words) };
    let cache = PipelineCache::new(&test.device, "cold").unwrap();
    let no_compile = vk::PipelineCreateFlags2KHR::FAIL_ON_PIPELINE_COMPILE_REQUIRED;
    let desc = ComputePipelineDesc {
        flags: no_compile,
        ..ComputePipelineDesc::new("cold", &layout, stage).with_cache(&cache)
    };
    let cold = test_pipelines::compute(&desc);
    assert!(
        matches!(
            cold,
            Ok(_) | Err(VulkanError::Pipeline(PipelineError::CompileRequired))
        ),
        "{cold:?}"
    );
    let compiled = test_pipelines::compute(&ComputePipelineDesc {
        flags: vk::PipelineCreateFlags2KHR::empty(),
        ..desc
    });
    assert!(compiled.is_ok());
    drop((cold, compiled, cache, layout, layouts));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn needs_cache_control_to_rule_out_compiling() {
    let Some(test) = test_device("needs_cache_control_to_rule_out_compiling") else {
        return;
    };
    let (layouts, layout) = scale_layout(&test);
    let words = spirv_words(SCALE).unwrap();
    let module = test_module(&test.device, "scale", SCALE);
    let desc = ComputePipelineDesc {
        flags: vk::PipelineCreateFlags2KHR::FAIL_ON_PIPELINE_COMPILE_REQUIRED,
        ..ComputePipelineDesc::new("refused", &layout, ShaderStage::new(COMPUTE, &module))
    };
    let refused = test_pipelines::compute(&desc);
    assert!(matches!(
        refused,
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(_)))
    ));
    // SAFETY: `glslc` wrote the words.
    let inline = unsafe { ShaderStage::inline(COMPUTE, &words) };
    let no_maintenance5 =
        test_pipelines::compute(&ComputePipelineDesc::new("inline", &layout, inline));
    assert!(matches!(
        no_maintenance5,
        Err(VulkanError::Pipeline(PipelineError::NeedsExtension(_)))
    ));
    drop((module, layout, layouts));
    test.finish();
}
