//! Device tests for device groups on single-device groups: listing them,
//! device masks, dispatching from a base workgroup, and group presenting.

use core::time::Duration;

use ash::vk;

use super::{
    physical_device_groups, present_capabilities, present_rectangles, surface_present_modes,
    DeviceGroupError,
};
use crate::barrier::{Access, Shader};
use crate::commands::{CommandPool, QueueTimeline};
use crate::descriptor::DescriptorAllocator;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, MemoryAllocator, MemoryUsage};
use crate::pipeline::compute_tests::{scale_layout, scale_set, storage, COMPUTE, SCALE, VALUES};
use crate::pipeline::{spirv_words, ComputePipelineDesc, Pipeline, ShaderModule, ShaderStage};
use crate::queue_selection::QueueRole;
use crate::surface::WindowSurface;
use crate::test_support::{skip, test_device, test_device_with};

const WORKGROUP: u32 = 64;

#[test]
#[ignore = "needs a Vulkan device"]
fn the_device_belongs_to_a_group() {
    let Some(test) = test_device("the_device_belongs_to_a_group") else {
        return;
    };
    let groups = physical_device_groups(&test.device.instance).unwrap();
    let ours = groups
        .iter()
        .find(|group| group.devices.contains(&test.device.physical_device))
        .expect("every physical device is in a group");
    assert!(!ours.devices.is_empty());
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn dispatches_from_a_base_workgroup_on_the_masked_device() {
    let Some(test) = test_device("dispatches_from_a_base_workgroup_on_the_masked_device") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let source = storage(&allocator, "source", MemoryUsage::Upload);
    let destination = storage(&allocator, "destination", MemoryUsage::Readback);
    let input: Vec<u8> = (0..VALUES).flat_map(u32::to_ne_bytes).collect();
    source.map().unwrap().write(0, &input).unwrap();
    destination
        .map()
        .unwrap()
        .write(0, &vec![0; input.len()])
        .unwrap();
    let (layouts, layout) = scale_layout(&test);
    let descriptors = DescriptorAllocator::new(&test.device);
    let set = scale_set(&descriptors, &layout, (&source, &destination));
    let module = ShaderModule::new(&test.device, "scale", &spirv_words(SCALE).unwrap()).unwrap();
    let desc = ComputePipelineDesc {
        flags: vk::PipelineCreateFlags2KHR::DISPATCH_BASE,
        ..ComputePipelineDesc::new("scale", &layout, ShaderStage::new(COMPUTE, &module))
    };
    let pipeline = Pipeline::compute(&desc).unwrap();

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "dispatch base").unwrap();
    let mut recorder = pool.begin().unwrap();
    assert!(matches!(
        recorder.set_device_mask(0b10),
        Err(VulkanError::DeviceGroup(
            DeviceGroupError::DeviceMask { .. }
        ))
    ));
    recorder.set_device_mask(0b1).unwrap();
    recorder.bind_pipeline(&pipeline).unwrap();
    recorder
        .bind_descriptor_sets(vk::PipelineBindPoint::COMPUTE, &layout, 0, &[&set], &[])
        .unwrap();
    recorder
        .push_constants(&layout, COMPUTE, 0, &2_u32.to_ne_bytes())
        .unwrap();
    let max = test.device.limits().max_compute_work_group_count[0];
    // SAFETY: refused before recording.
    assert!(unsafe { recorder.dispatch_base([max, 0, 0], [1, 1, 1]) }.is_err());
    // SAFETY: the pipeline has the dispatch-base flag; host writes before
    // submission are visible, and the barrier orders the shader's writes
    // before the host reads.
    unsafe { recorder.dispatch_base([1, 0, 0], [VALUES / WORKGROUP - 1, 1, 1]) }.unwrap();
    recorder
        .buffer_barrier(
            &destination,
            &[Access::ShaderStorageWrite(Shader::Compute)],
            &[Access::HostRead],
        )
        .unwrap();
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    let mut output = vec![0_u8; input.len()];
    destination.map().unwrap().read(0, &mut output).unwrap();
    for (index, value) in output.as_chunks::<4>().0.iter().enumerate() {
        let skipped = (index as u32) < WORKGROUP;
        let expected = if skipped { 0 } else { index as u32 * 2 };
        assert_eq!(u32::from_ne_bytes(*value), expected, "value {index}");
    }
    timeline.maintain(usize::MAX);
    drop((pool, timeline, pipeline, module, set, descriptors));
    drop((layout, layouts, source, destination, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_single_device_group_presents_its_own_images() {
    let test_name = "a_single_device_group_presents_its_own_images";
    let mut request = DeviceRequest::default();
    request.extensions.push(ash::khr::swapchain::NAME);
    let Some(test) = test_device_with(test_name, &request) else {
        return;
    };
    let capabilities = present_capabilities(&test.device).unwrap();
    assert_eq!(capabilities.present_masks[0] & 1, 1);
    assert!(capabilities
        .modes
        .contains(vk::DeviceGroupPresentModeFlagsKHR::LOCAL));
    // The loader offers headless surfaces when any driver does, so the
    // device's own driver may still refuse them.
    let surface = WindowSurface::headless(&test.device.instance).and_then(|surface| {
        test.device.ensure_can_present_to(&surface)?;
        Ok(surface)
    });
    match surface {
        Ok(surface) => {
            let modes = surface_present_modes(&test.device, &surface).unwrap();
            assert!(modes.contains(vk::DeviceGroupPresentModeFlagsKHR::LOCAL));
            present_rectangles(&test.device, &surface).unwrap();
        }
        Err(error) => skip(test_name, &error),
    }
    test.finish();
}
