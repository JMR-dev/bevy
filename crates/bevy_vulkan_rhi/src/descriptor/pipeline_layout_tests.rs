//! Device tests for pipeline layouts and push constants.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::SetBacking;
use super::{BindingDesc, DescriptorError, PipelineLayout, SetLayoutCache, SetLayoutDesc};
use crate::commands::{CommandPool, QueueTimeline};
use crate::error::VulkanError;
use crate::queue_selection::QueueRole;
use crate::test_support::test_device;

const VERTEX: vk::ShaderStageFlags = vk::ShaderStageFlags::VERTEX;
const FRAGMENT: vk::ShaderStageFlags = vk::ShaderStageFlags::FRAGMENT;

fn range(stages: vk::ShaderStageFlags, offset: u32, size: u32) -> vk::PushConstantRange {
    vk::PushConstantRange {
        stage_flags: stages,
        offset,
        size,
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pushes_constants_through_a_pipeline_layout() {
    let Some(test) = test_device("pushes_constants_through_a_pipeline_layout") else {
        return;
    };
    let layouts = SetLayoutCache::new(&test.device);
    let set = layouts
        .get(&SetLayoutDesc {
            bindings: vec![BindingDesc::new(
                0,
                vk::DescriptorType::UNIFORM_BUFFER,
                1,
                VERTEX | FRAGMENT,
            )],
            backing: SetBacking::Pool,
        })
        .unwrap();
    let ranges = [range(VERTEX, 0, 16), range(FRAGMENT, 16, 16)];
    let layout =
        PipelineLayout::new(&test.device, "push", &[set.clone(), set.clone()], &ranges).unwrap();
    assert_eq!(layout.set_layouts().len(), 2);

    let shared = [range(VERTEX, 0, 16), range(VERTEX | FRAGMENT, 0, 16)];
    let refused = PipelineLayout::new(&test.device, "shared stage", &[], &shared);
    assert!(matches!(
        refused,
        Err(VulkanError::Descriptor(DescriptorError::Invalid(_)))
    ));

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "push").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder
        .push_constants(&layout, VERTEX, 0, &[1, 2, 3, 4, 5, 6, 7, 8])
        .unwrap();
    recorder
        .push_constants(&layout, FRAGMENT, 16, &[0; 16])
        .unwrap();
    let outside = recorder.push_constants(&layout, VERTEX, 8, &[0; 16]);
    assert!(matches!(
        outside,
        Err(VulkanError::Descriptor(DescriptorError::Invalid(_)))
    ));
    let list = recorder.finish().unwrap();
    drop(layout);
    // SAFETY: no semaphores; the list only sets push constants.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    timeline.maintain(usize::MAX);
    assert_eq!(
        Arc::strong_count(&set),
        2,
        "the cache and this test hold the set layout"
    );
    drop((set, layouts, pool, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn layouts_stay_within_the_descriptor_limits() {
    let Some(test) = test_device("layouts_stay_within_the_descriptor_limits") else {
        return;
    };
    let max = test
        .device
        .limits()
        .max_descriptor_set_storage_buffers_dynamic;
    let layouts = SetLayoutCache::new(&test.device);
    let buffers = |count| {
        let kind = vk::DescriptorType::STORAGE_BUFFER_DYNAMIC;
        let desc = SetLayoutDesc {
            bindings: vec![BindingDesc::new(0, kind, count, FRAGMENT)],
            backing: SetBacking::Pool,
        };
        layouts.get(&desc).unwrap()
    };
    let (most, one) = (buffers(max), buffers(1));
    PipelineLayout::new(&test.device, "most", core::slice::from_ref(&most), &[]).unwrap();
    let refused = PipelineLayout::new(&test.device, "too many", &[most, one], &[]);
    assert!(
        matches!(
            refused,
            Err(VulkanError::Descriptor(DescriptorError::Limit {
                what: "maxDescriptorSetStorageBuffersDynamic",
                value,
                ..
            })) if value == max + 1
        ),
        "{refused:?}"
    );
    drop(layouts);
    test.finish();
}
