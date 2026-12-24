//! Device tests for writing sets in descriptor heaps, which read the heap's
//! bytes back rather than dispatching through them.

use alloc::sync::Arc;

use ash::vk;

use super::{DescriptorBufferSet, DescriptorHeap, HeapKind};
use crate::buffer::{Buffer, BufferDesc};
use crate::buffer_view::BufferView;
use crate::descriptor::{
    BindingDesc, BufferBinding, DescriptorError, DescriptorWrite, SetBacking, SetLayout,
    SetLayoutCache, SetLayoutDesc,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryError, MemoryUsage};
use crate::test_fixture::assert_refused;
use crate::test_support::{test_device_offering, TestDevice};

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;

/// A request for descriptor buffers and variable descriptor counts.
fn request() -> DeviceRequest {
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::descriptor_buffer::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| {
            f.buffer_device_address(true)
                .descriptor_binding_partially_bound(true)
                .descriptor_binding_variable_descriptor_count(true)
        });
    request
        .features
        .enable(|f: vk::PhysicalDeviceDescriptorBufferFeaturesEXT| f.descriptor_buffer(true));
    request
}

/// A device that meets [`request`], and an allocator on it.
fn device(test_name: &'static str) -> Option<(TestDevice, Arc<MemoryAllocator>)> {
    let test = test_device_offering(test_name, &request())?;
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    Some((test, allocator))
}

fn buffer(allocator: &Arc<MemoryAllocator>, usage: vk::BufferUsageFlags) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "data",
        size: 1024,
        usage,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

fn addressed_storage() -> vk::BufferUsageFlags {
    vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
}

fn heap_layout(test: &TestDevice, bindings: Vec<BindingDesc>) -> Arc<SetLayout> {
    SetLayoutCache::new(&test.device)
        .get(&SetLayoutDesc {
            bindings,
            backing: SetBacking::Buffer,
        })
        .unwrap()
}

fn resource_heap(allocator: &Arc<MemoryAllocator>) -> Arc<DescriptorHeap> {
    DescriptorHeap::new(allocator, "heap", HeapKind::Resources, 1 << 16).unwrap()
}

/// The bytes `set` holds in its heap.
fn slot_bytes(set: &DescriptorBufferSet) -> Vec<u8> {
    let size = set.layout().buffer_layout().unwrap().size;
    let mut bytes = vec![0_u8; usize::try_from(size).unwrap()];
    let heap = set.heap().buffer();
    heap.map().unwrap().read(set.offset(), &mut bytes).unwrap();
    bytes
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn heap_writes_stay_inside_a_variable_count_binding() {
    let Some((test, allocator)) = device("heap_writes_stay_inside_a_variable_count_binding") else {
        return;
    };
    let data = buffer(&allocator, addressed_storage());
    let flags = vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT
        | vk::DescriptorBindingFlags::PARTIALLY_BOUND;
    let binding =
        BindingDesc::new(0, vk::DescriptorType::STORAGE_BUFFER, 2, COMPUTE).with_flags(flags);
    let layout = heap_layout(&test, vec![binding]);
    let heap = resource_heap(&allocator);
    let first = heap.allocate(&layout).unwrap();
    let second = heap.allocate(&layout).unwrap();
    let whole = [BufferBinding::whole(&data); 8];
    // SAFETY: both sets are new, so nothing reads them.
    let past_end = unsafe {
        first.write(&[DescriptorWrite::Buffers {
            binding: 0,
            first_element: 2,
            buffers: &whole,
        }])
    };
    let neighbor = slot_bytes(&second);
    assert!(
        matches!(
            past_end,
            Err(VulkanError::Descriptor(DescriptorError::Invalid(
                "the write must be non-empty and inside its binding"
            )))
        ),
        "{past_end:?}"
    );
    assert!(neighbor.iter().all(|byte| *byte == 0), "{neighbor:?}");
    drop((first, second, heap, layout, data, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn heap_writes_refuse_another_devices_buffer() {
    let Some((test, allocator)) = device("heap_writes_refuse_another_devices_buffer") else {
        return;
    };
    let another = test.another_device_with(&request());
    let foreign = MemoryAllocator::new(&another, AllocatorConfig::default()).unwrap();
    let theirs = buffer(&foreign, addressed_storage());
    let binding = BindingDesc::new(0, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE);
    let layout = heap_layout(&test, vec![binding]);
    let heap = resource_heap(&allocator);
    let set = heap.allocate(&layout).unwrap();
    // SAFETY: the set is new, so nothing reads it.
    let written = unsafe {
        set.write(&[DescriptorWrite::Buffers {
            binding: 0,
            first_element: 0,
            buffers: &[BufferBinding::whole(&theirs)],
        }])
    };
    let refusal = DescriptorError::Invalid("the buffer is from another device");
    assert_refused(written, refusal);
    drop((set, heap, layout, allocator, theirs, foreign, another));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn heap_texel_views_of_the_rest_of_a_buffer_end_with_it() {
    let Some((test, allocator)) = device("heap_texel_views_of_the_rest_of_a_buffer_end_with_it")
    else {
        return;
    };
    let usage =
        vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let data = buffer(&allocator, usage);
    let offset = test.device.limits().min_texel_buffer_offset_alignment;
    let rest = data.size() - offset;
    let view = |range| BufferView::new(&data, "view", vk::Format::R32_UINT, offset, range).unwrap();
    let (whole, explicit) = (view(vk::WHOLE_SIZE), view(rest));
    assert_eq!(whole.offset_and_range(), (offset, rest));

    let binding = BindingDesc::new(0, vk::DescriptorType::UNIFORM_TEXEL_BUFFER, 1, COMPUTE);
    let layout = heap_layout(&test, vec![binding]);
    let heap = resource_heap(&allocator);
    let written = [&whole, &explicit].map(|view| {
        let set = heap.allocate(&layout).unwrap();
        // SAFETY: the set is new, so nothing reads it.
        unsafe {
            set.write(&[DescriptorWrite::TexelBuffers {
                binding: 0,
                first_element: 0,
                views: &[view],
            }])
        }
        .unwrap();
        slot_bytes(&set)
    });
    assert_eq!(written[0], written[1]);
    drop((heap, layout, whole, explicit, data, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refused_heap_writes_change_nothing() {
    let Some((test, allocator)) = device("refused_heap_writes_change_nothing") else {
        return;
    };
    let old = buffer(&allocator, addressed_storage());
    let new = buffer(&allocator, addressed_storage());
    let unaddressed = buffer(&allocator, vk::BufferUsageFlags::STORAGE_BUFFER);
    let storage =
        |binding| BindingDesc::new(binding, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE);
    let layout = heap_layout(&test, vec![storage(0), storage(1)]);
    let heap = resource_heap(&allocator);
    let set = heap.allocate(&layout).unwrap();
    let write = |first: &Arc<Buffer>, second: &Arc<Buffer>| {
        let buffers = [
            [BufferBinding::whole(first)],
            [BufferBinding::whole(second)],
        ];
        // SAFETY: nothing is submitted, so nothing reads the set.
        unsafe {
            set.write(&[
                DescriptorWrite::Buffers {
                    binding: 0,
                    first_element: 0,
                    buffers: &buffers[0],
                },
                DescriptorWrite::Buffers {
                    binding: 1,
                    first_element: 0,
                    buffers: &buffers[1],
                },
            ])
        }
    };
    write(&old, &old).unwrap();
    let before = slot_bytes(&set);
    let refused = write(&new, &unaddressed);
    assert!(
        matches!(
            refused,
            Err(VulkanError::Memory(MemoryError::MissingUsage(
                "SHADER_DEVICE_ADDRESS"
            )))
        ),
        "{refused:?}"
    );
    assert_eq!(slot_bytes(&set), before, "the heap still names `old` alone");
    assert_eq!(Arc::strong_count(&old), 3, "the set still holds it twice");
    assert_eq!(Arc::strong_count(&new), 1);
    drop((set, heap, layout, old, new, unaddressed, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refused_heap_allocations_keep_no_slot() {
    let Some((test, allocator)) = device("refused_heap_allocations_keep_no_slot") else {
        return;
    };
    let binding = BindingDesc::new(0, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE);
    let layout = heap_layout(&test, vec![binding]);
    let heap = resource_heap(&allocator);
    let mapping = heap.buffer().map().unwrap();
    let refused = heap.allocate(&layout);
    assert!(
        matches!(
            refused,
            Err(VulkanError::Memory(MemoryError::AlreadyMapped))
        ),
        "{refused:?}"
    );
    drop(mapping);
    assert_eq!(heap.allocate(&layout).unwrap().offset(), 0);
    drop((heap, layout, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn threads_share_a_heap() {
    const THREADS: usize = 4;
    const SETS: usize = 50;
    let Some((test, allocator)) = device("threads_share_a_heap") else {
        return;
    };
    let data = buffer(&allocator, addressed_storage());
    let binding = BindingDesc::new(0, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE);
    let layout = heap_layout(&test, vec![binding]);
    let heap = resource_heap(&allocator);
    let allocate_and_write = || -> Result<u64, VulkanError> {
        let set = heap.allocate(&layout)?;
        // SAFETY: the set is new, so nothing reads it.
        unsafe {
            set.write(&[DescriptorWrite::Buffers {
                binding: 0,
                first_element: 0,
                buffers: &[BufferBinding::whole(&data)],
            }])
        }?;
        Ok(set.offset())
    };
    let mut offsets: Vec<u64> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS)
            .map(|_| {
                scope.spawn(|| {
                    (0..SETS)
                        .map(|_| allocate_and_write())
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap().unwrap())
            .collect()
    });
    offsets.sort_unstable();
    offsets.dedup();
    assert_eq!(offsets.len(), THREADS * SETS, "each set has its own slot");
    drop((heap, layout, data, allocator));
    test.finish();
}
