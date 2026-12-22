//! Device tests for tracking the buffers bound descriptor sets name.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;
use ash::vk::DescriptorBindingFlags as Flags;

use super::gate::Gate;
use super::{CommandList, CommandPool, SecondaryUsage};
use crate::buffer::{Buffer, BufferDesc};
use crate::descriptor::{
    BindingDesc, BufferBinding, DescriptorAllocator, DescriptorSet, DescriptorWrite,
    PipelineLayout, SetBacking, SetLayoutCache, SetLayoutDesc,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{Lifetime, MemoryError, MemoryUsage};
use crate::test_fixture::Fixture;
use crate::test_support::test_device_offering;

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const WAIT: Duration = Duration::from_secs(10);

/// A device whose storage buffer bindings update after they are bound, and
/// while pending when unused.
fn updating_request() -> DeviceRequest {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| {
            f.descriptor_binding_partially_bound(true)
                .descriptor_binding_storage_buffer_update_after_bind(true)
                .descriptor_binding_update_unused_while_pending(true)
        });
    request
}

fn storage(fixture: &Fixture, name: &str) -> Arc<Buffer> {
    let desc = BufferDesc {
        name,
        size: 256,
        usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&fixture.allocator, &desc).unwrap()
}

/// Writes `buffer` into `element` of the set's one binding, which no list
/// reads.
fn write(set: &DescriptorSet, element: u32, buffer: &Arc<Buffer>) {
    let buffers = [BufferBinding::whole(buffer)];
    let writes = [DescriptorWrite::Buffers {
        binding: 0,
        first_element: element,
        buffers: &buffers,
    }];
    // SAFETY: the binding updates after bind, and while pending when unused.
    unsafe { set.write(&writes) }.unwrap();
}

/// Whether the host may map `buffer`, or a submission holds it.
fn maps(buffer: &Buffer) -> bool {
    match buffer.map() {
        Ok(_) => true,
        Err(VulkanError::Memory(MemoryError::InUseByGpu)) => false,
        Err(error) => panic!("mapping failed: {error}"),
    }
}

/// `secondary` wrapped in a primary list that executes it.
fn execute(pool: &mut CommandPool, secondary: CommandList) -> CommandList {
    let mut recorder = pool.begin().unwrap();
    // SAFETY: a standalone list that only binds a set.
    unsafe { recorder.execute_commands(vec![secondary]) }.unwrap();
    recorder.finish().unwrap()
}

/// Binds a set in a primary or a secondary list, changes the set around the
/// submission, and checks which buffers the host may map meanwhile.
fn check_buffers_written_around_a_submission(name: &'static str, in_secondary: bool) {
    let Some(test) = test_device_offering(name, &updating_request()) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let flags =
        Flags::UPDATE_AFTER_BIND | Flags::PARTIALLY_BOUND | Flags::UPDATE_UNUSED_WHILE_PENDING;
    let desc = SetLayoutDesc {
        bindings: vec![
            BindingDesc::new(0, vk::DescriptorType::STORAGE_BUFFER, 2, COMPUTE).with_flags(flags),
        ],
        backing: SetBacking::Pool,
    };
    let layout = SetLayoutCache::new(&test.device).get(&desc).unwrap();
    let descriptors = DescriptorAllocator::new(&test.device);
    let set = descriptors.allocate(&layout, "updated").unwrap();
    let layouts = core::slice::from_ref(&layout);
    let pipeline_layout = PipelineLayout::new(&test.device, "updated", layouts, &[]).unwrap();
    let [replaced, submitted, late] =
        ["replaced", "submitted", "late"].map(|name| storage(&fixture, name));

    write(&set, 0, &replaced);
    let mut pool = CommandPool::new(&fixture.timeline, "binds").unwrap();
    let mut secondary_pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let mut recorder = if in_secondary {
        secondary_pool.begin_secondary(&SecondaryUsage::Standalone)
    } else {
        pool.begin()
    }
    .unwrap();
    let point = vk::PipelineBindPoint::COMPUTE;
    recorder
        .bind_descriptor_sets(point, &pipeline_layout, 0, &[&set], &[])
        .unwrap();
    let mut list = recorder.finish().unwrap();
    if in_secondary {
        list = execute(&mut pool, list);
    }
    write(&set, 0, &submitted);
    let gate = Gate::new(&test);
    // SAFETY: the host opens the gate below.
    let submission = unsafe {
        fixture
            .timeline
            .submit(vec![list], &[gate.wait_info()], &[])
    }
    .unwrap();
    write(&set, 1, &late);
    let pending = [&replaced, &submitted, &late].map(|buffer| maps(buffer));
    // Opened before the checks, which would otherwise unwind into a wait for
    // the submission.
    gate.open();
    assert!(fixture.timeline.wait(submission, WAIT).unwrap());
    assert_eq!(
        pending,
        [true, false, true],
        "only the buffer the set named at submission is in use"
    );
    assert!(maps(&submitted));
    fixture.timeline.maintain(usize::MAX);
    drop((set, descriptors, layout, pipeline_layout, gate));
    drop((replaced, submitted, late, pool, secondary_pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_submission_holds_buffers_written_after_the_bind() {
    check_buffers_written_around_a_submission(
        "a_submission_holds_buffers_written_after_the_bind",
        false,
    );
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_submission_holds_buffers_written_after_a_secondary_binds() {
    check_buffers_written_around_a_submission(
        "a_submission_holds_buffers_written_after_a_secondary_binds",
        true,
    );
}
