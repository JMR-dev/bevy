//! Device tests for what sets remember of the descriptors they hold, after
//! template updates and copies.

use alloc::sync::Arc;

use ash::vk::{self, Handle};

use super::{
    BindingDesc, BufferBinding, DescriptorAllocator, DescriptorSet, DescriptorUpdateTemplate,
    DescriptorWrite, PipelineLayout, SetBacking, SetCopy, SetLayout, SetLayoutCache, SetLayoutDesc,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, QueueTimeline};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, TestDevice};

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const DYNAMIC: vk::DescriptorType = vk::DescriptorType::STORAGE_BUFFER_DYNAMIC;
/// Bytes each descriptor covers; any device's offset alignment divides it.
const RANGE: u64 = 256;

struct Setup {
    small: Arc<Buffer>,
    large: Arc<Buffer>,
    layout: Arc<SetLayout>,
    descriptors: DescriptorAllocator,
}

/// A buffer of one range, one of sixteen, and a layout with two dynamic
/// descriptors in binding 0.
fn setup(test: &TestDevice) -> Setup {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let buffer = |name, size| {
        let desc = BufferDesc {
            name,
            size,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            memory: MemoryUsage::DeviceLocal,
            lifetime: Lifetime::General,
            priority: None,
        };
        Buffer::new(&allocator, &desc).unwrap()
    };
    let desc = SetLayoutDesc {
        bindings: vec![BindingDesc::new(0, DYNAMIC, 2, COMPUTE)],
        backing: SetBacking::Pool,
    };
    Setup {
        small: buffer("small", RANGE),
        large: buffer("large", 16 * RANGE),
        layout: SetLayoutCache::new(&test.device).get(&desc).unwrap(),
        descriptors: DescriptorAllocator::new(&test.device),
    }
}

/// Writes the first range of `buffer` into element `element` of `set`.
fn write(set: &DescriptorSet, element: u32, buffer: &Arc<Buffer>) {
    let buffers = [BufferBinding {
        buffer,
        offset: 0,
        range: RANGE,
    }];
    // SAFETY: these tests submit nothing, so no submission uses the set.
    unsafe {
        set.write(&[DescriptorWrite::Buffers {
            binding: 0,
            first_element: element,
            buffers: &buffers,
        }])
    }
    .unwrap();
}

/// Writes the first range of `buffer` into element 0 of `set` through a
/// template.
fn write_through_template(set: &DescriptorSet, buffer: &Buffer) {
    let entry = vk::DescriptorUpdateTemplateEntry {
        dst_binding: 0,
        dst_array_element: 0,
        descriptor_count: 1,
        descriptor_type: DYNAMIC,
        offset: 0,
        stride: 0,
    };
    let template = DescriptorUpdateTemplate::for_set(set.layout(), "template", &[entry]).unwrap();
    let data: Vec<u8> = [buffer.raw().as_raw(), 0, RANGE]
        .iter()
        .flat_map(|word| word.to_ne_bytes())
        .collect();
    // SAFETY: no submission uses the set, the buffer outlives it, and the
    // offsets it's bound with stay inside the buffer.
    unsafe { set.update_with_template(&template, &data) }.unwrap();
}

/// The buffer size each dynamic element of `set` has its offsets checked
/// against.
fn checked_sizes(set: &DescriptorSet) -> Vec<Option<u64>> {
    set.dynamic_slots()
        .iter()
        .map(|slot| slot.extent.map(|(_, _, size)| size))
        .collect()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn templates_replace_what_a_set_remembers() {
    let Some(test) = test_device("templates_replace_what_a_set_remembers") else {
        return;
    };
    let Setup {
        small,
        large,
        layout,
        descriptors,
    } = setup(&test);
    let set = descriptors.allocate(&layout, "set").unwrap();
    write(&set, 0, &small);
    write(&set, 1, &small);
    let held = Arc::strong_count(&small);
    write_through_template(&set, &large);
    assert_eq!(checked_sizes(&set), [None, Some(RANGE)]);
    assert_eq!(set.buffers().len(), 1);
    assert_eq!(
        Arc::strong_count(&small),
        held - 1,
        "the set lets go of what the template replaced"
    );

    let pipeline_layout =
        PipelineLayout::new(&test.device, "set", core::slice::from_ref(&layout), &[]).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "bind").unwrap();
    let mut recorder = pool.begin().unwrap();
    let inside_large = u32::try_from(8 * RANGE).unwrap();
    recorder
        .bind_descriptor_sets(
            vk::PipelineBindPoint::COMPUTE,
            &pipeline_layout,
            0,
            &[&set],
            &[inside_large, 0],
        )
        .expect("the offset stays inside the buffer the template wrote");
    drop(recorder.finish().unwrap());
    drop((pool, timeline, pipeline_layout, set, descriptors, layout));
    drop((small, large));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn copies_replace_what_the_target_remembers() {
    let Some(test) = test_device("copies_replace_what_the_target_remembers") else {
        return;
    };
    let Setup {
        small,
        large,
        layout,
        descriptors,
    } = setup(&test);
    let source = descriptors.allocate(&layout, "source").unwrap();
    let target = descriptors.allocate(&layout, "target").unwrap();
    write_through_template(&source, &small);
    write(&source, 1, &small);
    write(&target, 0, &large);
    write(&target, 1, &large);
    let both = SetCopy {
        src_binding: 0,
        src_element: 0,
        dst_binding: 0,
        dst_element: 0,
        count: 2,
    };
    // SAFETY: nothing is submitted, and `small` outlives both sets.
    unsafe { target.copy_from(&source, &both) }.unwrap();
    assert_eq!(checked_sizes(&target), [None, Some(RANGE)]);
    drop((source, target, descriptors, layout, small, large));
    test.finish();
}
