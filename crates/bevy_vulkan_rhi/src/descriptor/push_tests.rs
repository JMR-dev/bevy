//! Device tests for push descriptors, update templates, set copies and
//! maintenance6 binds.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk::{self, Handle};

use super::layout_tests::bindless_request;
use super::SetBacking;
use super::{
    BindingDesc, BufferBinding, DescriptorAllocator, DescriptorError, DescriptorUpdateTemplate,
    DescriptorWrite, PipelineLayout, SetCopy, SetLayoutCache, SetLayoutDesc,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandError, CommandPool, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::sampler::{SamplerCache, SamplerDesc};
use crate::test_support::{test_device, test_device_offering, TestDevice};

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const COMPUTE_POINT: vk::PipelineBindPoint = vk::PipelineBindPoint::COMPUTE;
const WAIT: Duration = Duration::from_secs(10);

fn storage(test: &TestDevice) -> (Arc<MemoryAllocator>, Arc<Buffer>) {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
    let desc = BufferDesc {
        name: "storage",
        size: 256,
        usage,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
    };
    (allocator.clone(), Buffer::new(&allocator, &desc).unwrap())
}

fn two_buffers(backing: SetBacking) -> SetLayoutDesc {
    SetLayoutDesc {
        bindings: vec![
            BindingDesc::new(0, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE),
            BindingDesc::new(1, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE),
        ],
        backing,
    }
}

/// Template data for one whole-buffer descriptor.
fn buffer_info_bytes(buffer: &Buffer) -> Vec<u8> {
    [buffer.raw().as_raw(), 0, vk::WHOLE_SIZE]
        .iter()
        .flat_map(|word| word.to_ne_bytes())
        .collect()
}

fn entry(binding: u32) -> vk::DescriptorUpdateTemplateEntry {
    vk::DescriptorUpdateTemplateEntry {
        dst_binding: binding,
        dst_array_element: 0,
        descriptor_count: 1,
        descriptor_type: vk::DescriptorType::STORAGE_BUFFER,
        offset: 0,
        stride: 0,
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pushes_descriptors_directly_and_through_templates() {
    let Some(test) = test_device_offering(
        "pushes_descriptors_directly_and_through_templates",
        &bindless_request(),
    ) else {
        return;
    };
    let (allocator, buffer) = storage(&test);
    let layouts = SetLayoutCache::new(&test.device);
    let plain = layouts.get(&two_buffers(SetBacking::Pool)).unwrap();
    let pushed = layouts.get(&two_buffers(SetBacking::Push)).unwrap();
    let pipeline_layout = PipelineLayout::new(&test.device, "push", &[plain, pushed], &[]).unwrap();
    let template =
        DescriptorUpdateTemplate::for_push(&pipeline_layout, COMPUTE_POINT, 1, "push", &[entry(1)])
            .unwrap();
    let nowhere = vk::PipelineBindPoint::from_raw(77);
    let unbound =
        DescriptorUpdateTemplate::for_push(&pipeline_layout, nowhere, 1, "push", &[entry(1)]);
    assert_refused(
        unbound.map(drop),
        "no pipeline this crate makes has this bind point",
    );
    let data = buffer_info_bytes(&buffer);
    let buffers = [BufferBinding::whole(&buffer)];
    let write = [DescriptorWrite::Buffers {
        binding: 0,
        first_element: 0,
        buffers: &buffers,
    }];
    let before = Arc::strong_count(&buffer);

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "push").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: nothing reads the pushed descriptors; refusals record nothing.
    unsafe {
        let not_push = recorder.push_descriptor_set(COMPUTE_POINT, &pipeline_layout, 0, &write);
        assert!(matches!(
            not_push,
            Err(VulkanError::Descriptor(DescriptorError::Invalid(_)))
        ));
        let nothing = recorder.push_descriptor_set(COMPUTE_POINT, &pipeline_layout, 1, &[]);
        assert!(
            matches!(
                nothing,
                Err(VulkanError::Descriptor(DescriptorError::Invalid(
                    "push at least one descriptor write"
                )))
            ),
            "{nothing:?}"
        );
        recorder
            .push_descriptor_set(COMPUTE_POINT, &pipeline_layout, 1, &write)
            .unwrap();
        let short = recorder.push_descriptor_set_with_template(&template, &data[..16]);
        assert!(matches!(
            short,
            Err(VulkanError::Descriptor(DescriptorError::Invalid(_)))
        ));
        recorder
            .push_descriptor_set_with_template(&template, &data)
            .unwrap();
    }
    assert!(
        Arc::strong_count(&buffer) > before,
        "the list retains pushed buffers"
    );
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());
    timeline.maintain(usize::MAX);
    assert_eq!(Arc::strong_count(&buffer), before);
    drop((
        template,
        pipeline_layout,
        layouts,
        pool,
        timeline,
        buffer,
        allocator,
    ));
    test.finish();
}

/// A request for `VK_KHR_maintenance6` and its feature.
fn maintenance6_request() -> DeviceRequest {
    let mut request = DeviceRequest {
        extensions: vec![ash::khr::maintenance6::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceMaintenance6FeaturesKHR| f.maintenance6(true));
    request
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn updates_copies_and_binds_sets_by_stage() {
    let Some(test) = test_device_offering(
        "updates_copies_and_binds_sets_by_stage",
        &maintenance6_request(),
    ) else {
        return;
    };
    let (allocator, buffer) = storage(&test);
    let layouts = SetLayoutCache::new(&test.device);
    let layout = layouts.get(&two_buffers(SetBacking::Pool)).unwrap();
    let other = layouts
        .get(&SetLayoutDesc {
            bindings: vec![BindingDesc::new(
                1,
                vk::DescriptorType::STORAGE_BUFFER,
                1,
                COMPUTE,
            )],
            backing: SetBacking::Pool,
        })
        .unwrap();
    let descriptors = DescriptorAllocator::new(&test.device);
    let source = descriptors.allocate(&layout, "source").unwrap();
    let target = descriptors.allocate(&layout, "target").unwrap();
    let template = DescriptorUpdateTemplate::for_set(&layout, "set", &[entry(1)]).unwrap();
    let foreign = DescriptorUpdateTemplate::for_set(&other, "other", &[entry(1)]).unwrap();
    let empty = DescriptorUpdateTemplate::for_set(&other, "empty", &[]);
    assert_refused(empty.map(drop), "a template needs at least one entry");
    let data = buffer_info_bytes(&buffer);
    let buffers = [BufferBinding::whole(&buffer)];
    let copy = SetCopy {
        src_binding: 0,
        src_element: 0,
        dst_binding: 1,
        dst_element: 0,
        count: 1,
    };
    // SAFETY: no submission uses either set; the buffer outlives the
    // template-written descriptor.
    unsafe {
        source
            .write(&[DescriptorWrite::Buffers {
                binding: 0,
                first_element: 0,
                buffers: &buffers,
            }])
            .unwrap();
        let mismatched = source.update_with_template(&foreign, &data);
        assert!(matches!(
            mismatched,
            Err(VulkanError::Descriptor(DescriptorError::Invalid(_)))
        ));
        let mut shifted = vec![0; data.len() + 8];
        let start = shifted.as_ptr().align_offset(8) + 1;
        shifted[start..start + data.len()].copy_from_slice(&data);
        assert_refused(
            source.update_with_template(&template, &shifted[start..]),
            "template data isn't aligned for the descriptors in it",
        );
        source.update_with_template(&template, &data).unwrap();
        let before = Arc::strong_count(&buffer);
        target.copy_from(&source, &copy).unwrap();
        assert_eq!(
            Arc::strong_count(&buffer),
            before + 1,
            "the copy holds what it copied"
        );
        let wrong_type = SetCopy {
            src_binding: 0,
            dst_binding: 5,
            ..copy
        };
        assert!(target.copy_from(&source, &wrong_type).is_err());
    }

    let pipeline_layout =
        PipelineLayout::new(&test.device, "stages", core::slice::from_ref(&layout), &[]).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "stages").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder
        .bind_descriptor_sets_for_stages(COMPUTE, &pipeline_layout, 0, &[&target], &[])
        .unwrap();
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());
    timeline.maintain(usize::MAX);
    drop((
        source,
        target,
        template,
        foreign,
        pipeline_layout,
        pool,
        timeline,
        descriptors,
        layout,
        other,
        layouts,
        buffer,
        allocator,
    ));
    test.finish();
}

/// The first descriptor of binding 0, copied to the same place.
const FIRST: SetCopy = SetCopy {
    src_binding: 0,
    src_element: 0,
    dst_binding: 0,
    dst_element: 0,
    count: 1,
};

fn assert_refused(copied: Result<(), VulkanError>, reason: &str) {
    assert!(
        matches!(
            &copied,
            Err(VulkanError::Descriptor(DescriptorError::Invalid(why))) if *why == reason
        ),
        "{copied:?}"
    );
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn sets_that_update_after_bind_copy_among_themselves() {
    let Some(test) = test_device_offering(
        "sets_that_update_after_bind_copy_among_themselves",
        &bindless_request(),
    ) else {
        return;
    };
    let (allocator, buffer) = storage(&test);
    let layouts = SetLayoutCache::new(&test.device);
    let descriptors = DescriptorAllocator::new(&test.device);
    let buffers = [BufferBinding::whole(&buffer)];
    let write = [DescriptorWrite::Buffers {
        binding: 0,
        first_element: 0,
        buffers: &buffers,
    }];
    let written = |flags| {
        let kind = vk::DescriptorType::STORAGE_BUFFER;
        let desc = SetLayoutDesc {
            bindings: vec![BindingDesc::new(0, kind, 1, COMPUTE).with_flags(flags)],
            backing: SetBacking::Pool,
        };
        let set = descriptors.allocate(&layouts.get(&desc).unwrap(), "set");
        let set = set.unwrap();
        // SAFETY: no submission uses the set.
        unsafe { set.write(&write) }.unwrap();
        set
    };
    let ordinary = written(vk::DescriptorBindingFlags::empty());
    let updated = [(); 2].map(|()| written(vk::DescriptorBindingFlags::UPDATE_AFTER_BIND));
    let mixed = "sets that update after bind copy only among themselves";
    // SAFETY: no submission uses any of the sets.
    unsafe {
        assert_refused(ordinary.copy_from(&updated[0], &FIRST), mixed);
        assert_refused(updated[0].copy_from(&ordinary, &FIRST), mixed);
        updated[0].copy_from(&updated[1], &FIRST).unwrap();
    }
    drop((ordinary, updated, descriptors, layouts, buffer, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn copies_leave_immutable_samplers_alone() {
    let Some(test) = test_device("copies_leave_immutable_samplers_alone") else {
        return;
    };
    let sampler = SamplerCache::new(&test.device)
        .get(&SamplerDesc::linear())
        .unwrap();
    let layouts = SetLayoutCache::new(&test.device);
    let descriptors = DescriptorAllocator::new(&test.device);
    let set_of = |binding| {
        let desc = SetLayoutDesc {
            bindings: vec![binding],
            backing: SetBacking::Pool,
        };
        let layout = layouts.get(&desc).unwrap();
        descriptors.allocate(&layout, "samplers").unwrap()
    };
    let plain = BindingDesc::new(0, vk::DescriptorType::SAMPLER, 1, COMPUTE);
    let immutable = plain
        .clone()
        .with_immutable_samplers(core::slice::from_ref(&sampler));
    let [source, target] = [(); 2].map(|()| set_of(plain.clone()));
    let fixed = set_of(immutable);
    // SAFETY: no submission uses any of the sets.
    unsafe {
        source
            .write(&[DescriptorWrite::Samplers {
                binding: 0,
                first_element: 0,
                samplers: &[&sampler],
            }])
            .unwrap();
        target.copy_from(&source, &FIRST).unwrap();
        assert_refused(
            fixed.copy_from(&source, &FIRST),
            "a binding's immutable samplers can't be replaced",
        );
    }
    drop((source, target, fixed, descriptors, layouts, sampler));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn stage_binds_need_maintenance6() {
    let Some(test) =
        test_device_offering("stage_binds_need_maintenance6", &DeviceRequest::default())
    else {
        return;
    };
    let layouts = SetLayoutCache::new(&test.device);
    let layout = layouts.get(&two_buffers(SetBacking::Pool)).unwrap();
    let descriptors = DescriptorAllocator::new(&test.device);
    let set = descriptors.allocate(&layout, "set").unwrap();
    let pipeline_layout =
        PipelineLayout::new(&test.device, "stages", core::slice::from_ref(&layout), &[]).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "stages").unwrap();
    let mut recorder = pool.begin().unwrap();
    let refused =
        recorder.bind_descriptor_sets_for_stages(COMPUTE, &pipeline_layout, 0, &[&set], &[]);
    assert!(matches!(
        refused,
        Err(VulkanError::Command(CommandError::NeedsExtension(
            "VK_KHR_maintenance6"
        )))
    ));
    drop(recorder.finish().unwrap());
    drop((
        set,
        pipeline_layout,
        pool,
        timeline,
        descriptors,
        layout,
        layouts,
    ));
    test.finish();
}
