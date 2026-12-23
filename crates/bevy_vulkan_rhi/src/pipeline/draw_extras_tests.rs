//! Device tests for draws whose arguments come from buffers, several
//! draws in one call, conditional rendering, and indirect dispatches.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::compute_tests::{scale_layout, scale_set, storage, COMPUTE, SCALE, VALUES};
use super::triangle_scene::{pixel, TriangleScene, INSIDE, SIZE};
use super::{ComputePipelineDesc, ShaderStage};
use crate::barrier::{Access, Shader};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, CommandRecorder, IndexType, IndirectDraws, QueueTimeline};
use crate::descriptor::DescriptorAllocator;
use crate::device_request::DeviceRequest;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::queue_selection::QueueRole;
use crate::test_support::{support_for, test_device_with, TestDevice};

const BLANK: [u8; 4] = [0; 4];

/// A device with every draw extra this file tests.
pub(super) fn draw_extras_device(test_name: &'static str) -> Option<TestDevice> {
    let extensions = [
        ash::ext::multi_draw::NAME,
        ash::ext::conditional_rendering::NAME,
    ];
    let features = [
        "multiDraw",
        "conditionalRendering",
        "multiDrawIndirect",
        "drawIndirectCount",
    ];
    support_for(test_name, &extensions, &features)?;
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    request
        .features
        .enable_core(|f| f.multi_draw_indirect(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.draw_indirect_count(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceMultiDrawFeaturesEXT| f.multi_draw(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceConditionalRenderingFeaturesEXT| {
            f.conditional_rendering(true)
        });
    test_device_with(test_name, &request)
}

/// A host-written buffer holding `words`.
pub(super) fn words_buffer(
    test: &TestDevice,
    name: &str,
    usage: vk::BufferUsageFlags,
    words: &[u32],
) -> Arc<Buffer> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let desc = BufferDesc {
        name,
        size: bytes.len() as u64,
        usage,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&allocator, &desc).unwrap();
    buffer.map().unwrap().write(0, &bytes).unwrap();
    buffer
}

/// The pixel at the center of a fresh triangle target after `record`
/// draws into it with the triangle pipeline bound.
fn center_after(
    test: &TestDevice,
    record: impl FnOnce(&TriangleScene, &mut CommandRecorder<'_>),
) -> [u8; 4] {
    let scene = TriangleScene::new(test);
    let pipeline = scene.pipeline(test, |_| {}).unwrap();
    scene.record_with(test, &pipeline, |recorder| record(&scene, recorder));
    pixel(&scene.pixels(), SIZE / 2, SIZE / 2)
}

fn bind_indices(scene: &TriangleScene, recorder: &mut CommandRecorder<'_>) {
    recorder
        .bind_index_buffer(&scene.indices, 0, None, IndexType::U16)
        .unwrap();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_from_indirect_arguments_and_counts() {
    let Some(test) = draw_extras_device("draws_from_indirect_arguments_and_counts") else {
        return;
    };
    let indirect = vk::BufferUsageFlags::INDIRECT_BUFFER;
    // A draw command, then an indexed one, each of the whole triangle.
    let args = words_buffer(&test, "args", indirect, &[3, 1, 0, 0, 3, 1, 0, 0, 0]);
    let counts = words_buffer(&test, "counts", indirect, &[1, 0]);
    let draws = |offset, count, stride| IndirectDraws {
        offset,
        count,
        stride,
    };
    // In every case below, the arguments were written before submission
    // and name the triangle's vertices or indices.
    let two = center_after(&test, |_, r| {
        // SAFETY: as above; the second command reads as an unindexed draw
        // of the triangle too.
        unsafe { r.draw_indirect(&args, draws(0, 2, 16)) }.unwrap();
    });
    assert_eq!(two, INSIDE, "indirect");
    let indexed = center_after(&test, |s, r| {
        bind_indices(s, r);
        // SAFETY: as above.
        unsafe { r.draw_indexed_indirect(&args, IndirectDraws::one(16)) }.unwrap();
    });
    assert_eq!(indexed, INSIDE, "indexed indirect");
    for (count_offset, expected) in [(0, INSIDE), (4, BLANK)] {
        let counted = center_after(&test, |_, r| {
            // SAFETY: as above, with the count written too.
            unsafe { r.draw_indirect_count(&args, draws(0, 1, 16), &counts, count_offset) }
                .unwrap();
        });
        assert_eq!(counted, expected, "counted from offset {count_offset}");
    }
    let indexed_counted = center_after(&test, |s, r| {
        bind_indices(s, r);
        // SAFETY: as above, with the count written too.
        unsafe { r.draw_indexed_indirect_count(&args, draws(16, 1, 20), &counts, 0) }.unwrap();
    });
    assert_eq!(indexed_counted, INSIDE, "indexed counted");
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_several_ranges_in_one_call() {
    let Some(test) = draw_extras_device("draws_several_ranges_in_one_call") else {
        return;
    };
    let unindexed = center_after(&test, |_, r| {
        let ranges = [vk::MultiDrawInfoEXT {
            first_vertex: 0,
            vertex_count: 3,
        }];
        // SAFETY: the range names the triangle's vertices.
        unsafe { r.draw_multi(&ranges, 1, 0) }.unwrap();
    });
    assert_eq!(unindexed, INSIDE);
    for vertex_offset in [None, Some(0)] {
        let indexed = center_after(&test, |s, r| {
            bind_indices(s, r);
            let ranges = [vk::MultiDrawIndexedInfoEXT {
                first_index: 0,
                index_count: 3,
                vertex_offset: 0,
            }];
            // SAFETY: the range names the triangle's indices.
            unsafe { r.draw_multi_indexed(&ranges, (1, 0), vertex_offset) }.unwrap();
        });
        assert_eq!(indexed, INSIDE, "vertex offset {vertex_offset:?}");
    }
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_only_when_the_condition_holds() {
    let Some(test) = draw_extras_device("draws_only_when_the_condition_holds") else {
        return;
    };
    let usage = vk::BufferUsageFlags::CONDITIONAL_RENDERING_EXT;
    let predicates = words_buffer(&test, "predicates", usage, &[0, 1]);
    let cases = [
        (0, false, BLANK),
        (4, false, INSIDE),
        (0, true, INSIDE),
        (4, true, BLANK),
    ];
    for (offset, inverted, expected) in cases {
        let center = center_after(&test, |_, r| {
            // SAFETY: the predicate was written before submission, and the
            // draw reads only the triangle.
            unsafe {
                r.begin_conditional_rendering(&predicates, offset, inverted)
                    .unwrap();
                r.draw(3, 1, 0, 0).unwrap();
            }
            r.end_conditional_rendering().unwrap();
        });
        assert_eq!(center, expected, "offset {offset}, inverted {inverted}");
    }
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn dispatches_from_indirect_arguments() {
    let Some(test) = draw_extras_device("dispatches_from_indirect_arguments") else {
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
    let module = test_module(&test.device, "scale", SCALE);
    let stage = ShaderStage::new(COMPUTE, &module);
    let pipeline =
        test_pipelines::compute(&ComputePipelineDesc::new("scale", &layout, stage)).unwrap();
    let args = words_buffer(
        &test,
        "dispatch",
        vk::BufferUsageFlags::INDIRECT_BUFFER,
        &[VALUES / 64, 1, 1],
    );

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "indirect dispatch").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder.bind_pipeline(&pipeline).unwrap();
    recorder
        .bind_descriptor_sets(vk::PipelineBindPoint::COMPUTE, &layout, 0, &[&set], &[])
        .unwrap();
    recorder
        .push_constants(&layout, COMPUTE, 0, &2_u32.to_ne_bytes())
        .unwrap();
    // SAFETY: the arguments and input were written before submission, and
    // the barrier orders the dispatch's writes before the host reads.
    unsafe { recorder.dispatch_indirect(&args, 0) }.unwrap();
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
        // The scale shader's constant defaults to 0.
        assert_eq!(
            u32::from_ne_bytes(*value),
            index as u32 * 2,
            "value {index}"
        );
    }
    test.finish();
}
