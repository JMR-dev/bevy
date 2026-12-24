//! Device test for a compute shader object, specialized, reading and
//! writing through a descriptor set and push constants.

use core::time::Duration;

use super::device_tests::shader_object_device;
use super::{ShaderObject, ShaderObjectCode, ShaderObjectDesc};
use crate::barrier::{Access, Shader};
use crate::commands::{CommandPool, QueueTimeline};
use crate::descriptor::DescriptorAllocator;
use crate::memory::{AllocatorConfig, MemoryAllocator, MemoryUsage};
use crate::pipeline::compute_tests::{scale_layout, scale_set, storage, COMPUTE, SCALE, VALUES};
use crate::pipeline::{spirv_words, Specialization};
use crate::queue_selection::QueueRole;

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn dispatches_a_compute_shader_object() {
    let Some(test) = shader_object_device("dispatches_a_compute_shader_object") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let source = storage(&allocator, "source", MemoryUsage::Upload);
    let destination = storage(&allocator, "destination", MemoryUsage::Readback);
    let input: Vec<u8> = (0..VALUES).flat_map(u32::to_ne_bytes).collect();
    source.map().unwrap().write(0, &input).unwrap();
    let (_layouts, layout) = scale_layout(&test);
    let descriptors = DescriptorAllocator::new(&test.device);
    let set = scale_set(&descriptors, &layout, (&source, &destination));
    let words = spirv_words(SCALE).unwrap();
    let constants = Specialization::default().u32(0, 7);
    let desc = ShaderObjectDesc {
        specialization: Some(&constants),
        ..ShaderObjectDesc::new("scale", COMPUTE, ShaderObjectCode::Spirv(&words), &layout)
    };
    // SAFETY: `glslc` wrote the words.
    let shader = unsafe { ShaderObject::new(&desc) }.unwrap();

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "compute shader object").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder.bind_shaders(&[(COMPUTE, Some(&shader))]).unwrap();
    recorder
        .bind_descriptor_sets(
            ash::vk::PipelineBindPoint::COMPUTE,
            &layout,
            0,
            &[&set],
            &[],
        )
        .unwrap();
    recorder
        .push_constants(&layout, COMPUTE, 0, &3_u32.to_ne_bytes())
        .unwrap();
    // SAFETY: host writes before submission are visible to the dispatch, and
    // the barrier below orders its writes before the host reads.
    unsafe { recorder.dispatch(VALUES / 64, 1, 1) }.unwrap();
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
    timeline.maintain(usize::MAX);
    let mut output = vec![0_u8; input.len()];
    destination.map().unwrap().read(0, &mut output).unwrap();
    for (index, value) in output.as_chunks::<4>().0.iter().enumerate() {
        assert_eq!(
            u32::from_ne_bytes(*value),
            index as u32 * 3 + 7,
            "value {index}"
        );
    }
    test.finish();
}
