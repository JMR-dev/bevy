//! Device tests for sparse resources: pages of a resident buffer, blocks
//! of a resident image and a whole image bound opaquely are each bound,
//! written through the GPU and read back.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{
    sparse_image_format_properties, BlockBind, PageMemory, RangeBind, SparseBinds, SparseError,
    SparseImageShape, SparseUse,
};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandError, CommandPool, CommandRecorder, QueueTimeline, Submission};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryBlock, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::{skip, test_device_offering, TestDevice};

const WAIT: Duration = Duration::from_secs(10);
const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const RESIDENT: SparseUse = SparseUse {
    residency: true,
    aliased: false,
};

pub(super) fn sparse_device(
    name: &'static str,
    residency: impl FnOnce(vk::PhysicalDeviceFeatures) -> vk::PhysicalDeviceFeatures,
) -> Option<TestDevice> {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable_core(|f| residency(f.sparse_binding(true)));
    test_device_offering(name, &request)
}

fn host_buffer(allocator: &Arc<MemoryAllocator>, size: u64, memory: MemoryUsage) -> Arc<Buffer> {
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    let desc = BufferDesc {
        name: "host side",
        size,
        usage,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

/// Binds `binds` and returns the bind's submission.
pub(super) fn bind(
    timeline: &Arc<QueueTimeline>,
    binds: &SparseBinds<'_>,
) -> Result<Submission, VulkanError> {
    // SAFETY: the resources are unused so far, the blocks come from their
    // own resources' allocations, and there are no semaphores.
    unsafe { timeline.bind_sparse(binds, &[], &[]) }
}

/// Submits the list `record` fills once `after` finishes, and waits.
fn run_after(
    timeline: &Arc<QueueTimeline>,
    after: Submission,
    record: impl FnOnce(&mut CommandRecorder<'_>),
) {
    let mut pool = CommandPool::new(timeline, "sparse").unwrap();
    let mut recorder = pool.begin().unwrap();
    record(&mut recorder);
    let wait = vk::SemaphoreSubmitInfo::default()
        .semaphore(timeline.semaphore())
        .value(after.value())
        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS);
    // SAFETY: the wait is on this queue's own timeline.
    let submission =
        unsafe { timeline.submit(vec![recorder.finish().unwrap()], &[wait], &[]) }.unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());
}

fn pages(block: &Arc<MemoryBlock>, offset: u64) -> PageMemory<'_> {
    PageMemory { block, offset }
}

fn word_at(buffer: &Buffer, offset: u64) -> u32 {
    let mut bytes = [0_u8; 4];
    buffer.map().unwrap().read(offset, &mut bytes).unwrap();
    u32::from_le_bytes(bytes)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn binds_pages_of_a_resident_buffer() {
    let Some(test) = sparse_device("binds_pages_of_a_resident_buffer", |f| {
        f.sparse_residency_buffer(true)
    }) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let probe = Buffer::new_sparse(
        &test.device,
        "probe",
        (1, vk::BufferUsageFlags::TRANSFER_DST),
        RESIDENT,
    )
    .unwrap();
    let page = probe.sparse().unwrap().page_size();
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    let empty = Buffer::new_sparse(&test.device, "empty", (0, usage), RESIDENT);
    assert!(
        matches!(
            empty,
            Err(VulkanError::Sparse(SparseError::Invalid(
                "a buffer holds at least one byte"
            )))
        ),
        "{empty:?}"
    );
    let buffer = Buffer::new_sparse(&test.device, "sparse", (page * 4, usage), RESIDENT).unwrap();
    let sparse = buffer.sparse().unwrap();
    assert!(buffer.memory().is_none());
    let block = sparse.allocate(&allocator, "pages", 2).unwrap();
    refuses_bad_buffer_binds(&timeline, (&buffer, &block), &allocator, page);
    let ranges = [
        RangeBind::new(0, page, pages(&block, 0)),
        RangeBind::new(page * 2, page, pages(&block, page)),
    ];
    let bound = bind(
        &timeline,
        &SparseBinds {
            buffers: &[(&buffer, &ranges)],
            ..SparseBinds::default()
        },
    )
    .unwrap();
    let readback = host_buffer(&allocator, page * 2, MemoryUsage::Readback);
    run_after(&timeline, bound, |recorder| {
        let regions = [
            vk::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: page,
            },
            vk::BufferCopy {
                src_offset: page * 2,
                dst_offset: page,
                size: page,
            },
        ];
        // SAFETY: the bind finished before this list runs, and the
        // barriers order the fills, the copy and the host read.
        unsafe {
            recorder.fill_buffer(&buffer, 0, page, 0x1111_1111).unwrap();
            recorder
                .fill_buffer(&buffer, page * 2, page, 0x2222_2222)
                .unwrap();
            recorder
                .buffer_barrier(&buffer, &[Access::TransferWrite], &[Access::TransferRead])
                .unwrap();
            recorder.copy_buffer(&buffer, &readback, &regions).unwrap();
            recorder
                .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
                .unwrap();
        }
    });
    assert_eq!(word_at(&readback, 0), 0x1111_1111);
    assert_eq!(word_at(&readback, page * 2 - 4), 0x2222_2222);
    let unbind = [RangeBind::unbind(page * 2, page)];
    let unbound = bind(
        &timeline,
        &SparseBinds {
            buffers: &[(&buffer, &unbind)],
            ..SparseBinds::default()
        },
    )
    .unwrap();
    assert!(timeline.wait(unbound, WAIT).unwrap());
    drop((buffer, probe, block, readback, timeline, allocator));
    test.finish();
}

fn refuses_bad_buffer_binds(
    timeline: &Arc<QueueTimeline>,
    (buffer, block): (&Arc<Buffer>, &Arc<MemoryBlock>),
    allocator: &Arc<MemoryAllocator>,
    page: u64,
) {
    let plain = host_buffer(allocator, page, MemoryUsage::Upload);
    let whole = [RangeBind::new(0, page, pages(block, 0))];
    let cases: [(&Arc<Buffer>, RangeBind<'_>); 3] = [
        (&plain, whole[0]),
        (buffer, RangeBind::new(4, page, pages(block, 0))),
        (buffer, RangeBind::new(0, page, pages(block, page * 2))),
    ];
    for (target, range) in cases {
        let ranges = [range];
        let binds = SparseBinds {
            buffers: &[(target, &ranges)],
            ..SparseBinds::default()
        };
        assert!(matches!(
            bind(timeline, &binds),
            Err(VulkanError::Sparse(_))
        ));
    }
}

/// A sparse image of `blocks` blocks wide and one high, and its block.
pub(super) fn resident_image(
    allocator: &Arc<MemoryAllocator>,
    blocks: u32,
) -> (Arc<Image>, vk::Extent3D) {
    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    let probe = ImageDesc::new("probe", FORMAT, usage);
    let probe = Image::new_sparse(allocator, &probe, RESIDENT).unwrap();
    let requirements = probe.sparse().unwrap().image_requirements();
    let block = requirements[0].format_properties.image_granularity;
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: block.width * blocks,
            height: block.height,
            depth: 1,
        },
        ..ImageDesc::new("resident", FORMAT, usage)
    };
    (
        Image::new_sparse(allocator, &desc, RESIDENT).unwrap(),
        block,
    )
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sparse_formats_are_described_from_plain_values() {
    let name = "sparse_formats_are_described_from_plain_values";
    let Some(test) = sparse_device(name, |f| f.sparse_residency_image2_d(true)) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let shape = SparseImageShape {
        format: FORMAT,
        image_type: vk::ImageType::TYPE_2D,
        samples: vk::SampleCountFlags::TYPE_1,
        usage: vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST,
        tiling: vk::ImageTiling::OPTIMAL,
    };
    let blocks = |shape| sparse_image_format_properties(&test.device, &shape).unwrap();
    let (image, block) = resident_image(&allocator, 1);
    let described = blocks(shape);
    assert_eq!(described.len(), 1);
    assert_eq!(described[0].aspect_mask, vk::ImageAspectFlags::COLOR);
    assert_eq!(described[0].image_granularity, block);

    let two_counts = vk::SampleCountFlags::TYPE_1 | vk::SampleCountFlags::TYPE_4;
    let unsupported = [
        SparseImageShape {
            samples: vk::SampleCountFlags::empty(),
            ..shape
        },
        SparseImageShape {
            samples: two_counts,
            ..shape
        },
        SparseImageShape {
            usage: vk::ImageUsageFlags::empty(),
            ..shape
        },
        SparseImageShape {
            tiling: vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT,
            ..shape
        },
    ];
    for shape in unsupported {
        assert!(blocks(shape).is_empty(), "{shape:?}");
    }
    drop((image, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn binds_blocks_of_a_resident_image() {
    let Some(test) = sparse_device("binds_blocks_of_a_resident_image", |f| {
        f.sparse_residency_image2_d(true)
    }) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let (image, block) = resident_image(&allocator, 2);
    let sparse = image.sparse().unwrap();
    assert!(sparse
        .image_requirements()
        .iter()
        .all(|aspect| aspect.image_mip_tail_first_lod >= image.mip_levels()));
    let memory = sparse.allocate(&allocator, "block", 1).unwrap();
    let color = vk::ImageSubresource {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        mip_level: 0,
        array_layer: 0,
    };
    let at = |x: i32, mip_level: u32| BlockBind {
        subresource: vk::ImageSubresource { mip_level, ..color },
        offset: vk::Offset3D { x, y: 0, z: 0 },
        extent: block,
        memory: Some(pages(&memory, 0)),
    };
    for wrong in [at(1, 0), at(0, 1)] {
        let blocks = [wrong];
        let binds = SparseBinds {
            images: &[(&image, &blocks)],
            ..SparseBinds::default()
        };
        assert!(matches!(
            bind(&timeline, &binds),
            Err(VulkanError::Sparse(SparseError::Invalid(_)))
        ));
    }
    let blocks = [at(0, 0)];
    let bound = bind(
        &timeline,
        &SparseBinds {
            images: &[(&image, &blocks)],
            ..SparseBinds::default()
        },
    )
    .unwrap();
    let region = vk::Extent3D { depth: 1, ..block };
    round_trip(&allocator, &timeline, bound, (&image, region));
    drop((image, memory, timeline, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_a_sparse_buffer_larger_than_the_address_space() {
    let test_name = "refuses_a_sparse_buffer_larger_than_the_address_space";
    let Some(test) = sparse_device(test_name, |f| f) else {
        return;
    };
    let space = test.device.limits().sparse_address_space_size;
    let Some(too_big) = space.checked_add(1) else {
        test.finish();
        return skip(test_name, &"the address space has no end");
    };
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    let whole = SparseUse::default();
    let refused = Buffer::new_sparse(&test.device, "huge", (too_big, usage), whole);
    let expected = SparseError::OutOfRange {
        what: "a sparse buffer",
        end: too_big,
        size: space,
    };
    assert!(
        matches!(refused, Err(VulkanError::Sparse(error)) if error == expected),
        "{refused:?}"
    );
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sparse_resources_share_the_address_space() {
    let test_name = "sparse_resources_share_the_address_space";
    let Some(test) = sparse_device(test_name, |f| f) else {
        return;
    };
    let limits = test.device.limits();
    let space = limits.sparse_address_space_size;
    // A buffer can't have more than half of the space on some drivers.
    let size = (space / 2 + 1).min(test.device.max_buffer_size());
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    let make = || Buffer::new_sparse(&test.device, "large", (size, usage), SparseUse::default());
    let Ok(first) = make() else {
        test.finish();
        return skip(test_name, &"no sparse buffer has half of the address space");
    };
    let mut made = vec![first];
    let most = usize::try_from(space / size).unwrap().min(64);
    let refused = loop {
        match make() {
            Ok(buffer) if made.len() < most => made.push(buffer),
            last => break last,
        }
    };
    if most == 64 {
        test.finish();
        return skip(test_name, &"too many buffers fit in the address space");
    }
    assert!(
        matches!(
            refused,
            Err(VulkanError::Sparse(SparseError::OutOfRange {
                what: "a sparse buffer",
                ..
            }))
        ),
        "{refused:?}"
    );
    // Once one is gone, there is room for another.
    made.pop();
    drop(make().unwrap());
    drop(made);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn binds_nothing_for_an_empty_list_and_refuses_an_empty_aspect() {
    let test_name = "binds_nothing_for_an_empty_list_and_refuses_an_empty_aspect";
    let Some(test) = sparse_device(test_name, |f| f.sparse_residency_image2_d(true)) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let (image, block) = resident_image(&allocator, 1);
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    let whole = SparseUse::default();
    let buffer = Buffer::new_sparse(&test.device, "sparse", (1, usage), whole).unwrap();
    let no_aspect = [BlockBind {
        subresource: vk::ImageSubresource::default(),
        offset: vk::Offset3D::default(),
        extent: block,
        memory: None,
    }];
    let binds = SparseBinds {
        images: &[(&image, &no_aspect)],
        ..SparseBinds::default()
    };
    let refused = bind(&timeline, &binds);
    assert!(
        matches!(
            refused,
            Err(VulkanError::Sparse(SparseError::Invalid(
                "a block bind names no aspect"
            )))
        ),
        "{refused:?}"
    );
    let binds = SparseBinds {
        buffers: &[(&buffer, &[])],
        opaque: &[(&image, &[])],
        images: &[(&image, &[])],
    };
    let bound = bind(&timeline, &binds).unwrap();
    assert!(timeline.wait(bound, WAIT).unwrap());
    drop((image, buffer, timeline, allocator));
    test.finish();
}

/// The device has only `sparseBinding`, which the flags need more than.
#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_sparse_flags_in_the_image_description() {
    let Some(test) = sparse_device("refuses_sparse_flags_in_the_image_description", |f| f) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    for flags in [
        vk::ImageCreateFlags::SPARSE_BINDING,
        vk::ImageCreateFlags::SPARSE_RESIDENCY,
        vk::ImageCreateFlags::SPARSE_ALIASED,
    ] {
        let desc = ImageDesc {
            flags,
            ..ImageDesc::new("flagged", FORMAT, vk::ImageUsageFlags::TRANSFER_DST)
        };
        let refused = Image::new_sparse(&allocator, &desc, SparseUse::default());
        assert!(
            matches!(
                refused.as_ref().err(),
                Some(VulkanError::Sparse(SparseError::Invalid(
                    "an image's sparse flags come from its `SparseUse`"
                )))
            ),
            "{flags:?}: {:?}",
            refused.as_ref().err()
        );
    }
    drop(allocator);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn binds_a_whole_image_opaquely() {
    let Some(test) = sparse_device("binds_a_whole_image_opaquely", |f| f) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    let extent = vk::Extent3D {
        width: 64,
        height: 64,
        depth: 1,
    };
    let desc = ImageDesc {
        extent,
        ..ImageDesc::new("opaque", FORMAT, usage)
    };
    let image = Image::new_sparse(&allocator, &desc, SparseUse::default()).unwrap();
    let sparse = image.sparse().unwrap();
    let blocks = [BlockBind {
        subresource: vk::ImageSubresource {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            array_layer: 0,
        },
        offset: vk::Offset3D::default(),
        extent,
        memory: None,
    }];
    let binds = SparseBinds {
        images: &[(&image, &blocks)],
        ..SparseBinds::default()
    };
    assert!(matches!(
        bind(&timeline, &binds),
        Err(VulkanError::Sparse(_))
    ));
    let memory = sparse
        .allocate(
            &allocator,
            "whole",
            sparse.size().div_ceil(sparse.page_size()),
        )
        .unwrap();
    let ranges = [RangeBind::new(0, sparse.size(), pages(&memory, 0))];
    let bound = bind(
        &timeline,
        &SparseBinds {
            opaque: &[(&image, &ranges)],
            ..SparseBinds::default()
        },
    )
    .unwrap();
    round_trip(&allocator, &timeline, bound, (&image, extent));
    drop((image, memory, timeline, allocator));
    test.finish();
}

/// Uploads a pattern to `region` at the image's origin once `bound`
/// finishes, copies it back and checks it.
fn round_trip(
    allocator: &Arc<MemoryAllocator>,
    timeline: &Arc<QueueTimeline>,
    bound: Submission,
    (image, region): (&Arc<Image>, vk::Extent3D),
) {
    let size = u64::from(region.width * region.height * 4);
    let pattern: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
    let upload = host_buffer(allocator, size, MemoryUsage::Upload);
    upload.map().unwrap().write(0, &pattern).unwrap();
    let readback = host_buffer(allocator, size, MemoryUsage::Readback);
    let copy = vk::BufferImageCopy::default()
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1),
        )
        .image_extent(region);
    run_after(timeline, bound, |recorder| {
        let range = full_range(image);
        // SAFETY: the image is fresh, the bind finished before this list
        // runs, and the barriers order every step.
        unsafe {
            recorder
                .image_barrier_on(
                    image,
                    range,
                    &[],
                    &[Access::TransferWrite],
                    Contents::Discard,
                )
                .unwrap();
            recorder
                .copy_buffer_to_image(
                    &upload,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[copy],
                )
                .unwrap();
            recorder
                .image_barrier_on(
                    image,
                    range,
                    &[Access::TransferWrite],
                    &[Access::TransferRead],
                    Contents::Keep,
                )
                .unwrap();
            recorder
                .copy_image_to_buffer(
                    image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    &readback,
                    &[copy],
                )
                .unwrap();
            recorder
                .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
                .unwrap();
        }
    });
    let mut read = vec![0_u8; pattern.len()];
    readback.map().unwrap().read(0, &mut read).unwrap();
    assert!(read == pattern, "the image didn't round-trip");
}

#[test]
#[ignore = "needs a Vulkan device"]
fn binds_refuse_to_signal_the_timelines_own_semaphore() {
    let name = "binds_refuse_to_signal_the_timelines_own_semaphore";
    let Some(test) = sparse_device(name, |f| f) else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let own = vk::SemaphoreSubmitInfo::default()
        .semaphore(timeline.semaphore())
        .value(1);
    // SAFETY: refused before anything is bound.
    let refused = unsafe { timeline.bind_sparse(&SparseBinds::default(), &[], &[own]) };
    assert!(
        matches!(
            refused,
            Err(VulkanError::Command(CommandError::Invalid(
                "only a timeline itself signals its semaphore"
            )))
        ),
        "{refused:?}"
    );
    drop(timeline);
    test.finish();
}
