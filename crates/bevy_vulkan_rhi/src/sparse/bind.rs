//! Binding memory to sparse resources on a queue: each bind is checked,
//! the memory it binds is kept by its resource, and the queue's timeline
//! keeps the resources until the bind finishes.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;

use ash::vk;

use super::rules::{blocks_in, check_block, check_memory, check_metadata, check_range, mip_extent};
use super::{BlockBind, PageMemory, RangeBind, SparseBinds, SparseError, SparseMemory};
use crate::commands::{QueueTimeline, Submission};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::image::Image;

/// The raw binds, in the order the bind info names their resources.
#[derive(Default)]
struct Built {
    buffers: Vec<(vk::Buffer, Vec<vk::SparseMemoryBind>)>,
    opaque: Vec<(vk::Image, Vec<vk::SparseMemoryBind>)>,
    images: Vec<(vk::Image, Vec<vk::SparseImageMemoryBind>)>,
    retained: Vec<Arc<dyn Any + Send + Sync>>,
}

impl QueueTimeline {
    /// Binds or unbinds memory for sparse resources, signaling the returned
    /// submission and `signals` when done. The bind waits for every earlier
    /// submission on this timeline, and the next one waits for the bind, so
    /// that the timeline's values are signaled in order.
    ///
    /// A resource keeps every block ever bound to it until the resource is
    /// destroyed, so unbinding a block doesn't free its memory. To page data
    /// in and out without using ever more memory, bind the same blocks again
    /// instead of allocating new ones.
    ///
    /// # Safety
    ///
    /// - Order binds against other work explicitly: `waits` must cover
    ///   earlier work on the ranges bound, and later work using them must
    ///   wait for the returned submission.
    /// - No earlier submission on this timeline may wait for `signals`, nor
    ///   `waits` for a later one: neither would ever finish.
    /// - Each block must come from [`SparseMemory::allocate`] on a resource
    ///   with the same memory requirements as the one it binds to.
    /// - A resource made without residency must be bound whole before use.
    /// - The semaphores must be valid, and binary ones signaled or pending.
    /// - No other [`QueueTimeline`]'s semaphore may be signaled: only that
    ///   timeline signals it, and frees resources by its value. This one's
    ///   is refused.
    /// - Until the returned submission finishes, every semaphore in `waits`
    ///   and `signals` must stay alive, and nothing may be imported into it.
    pub unsafe fn bind_sparse(
        &self,
        binds: &SparseBinds<'_>,
        waits: &[vk::SemaphoreSubmitInfo<'_>],
        signals: &[vk::SemaphoreSubmitInfo<'_>],
    ) -> Result<Submission, VulkanError> {
        if !can_bind_sparse(self.device(), self.queue().slot().family) {
            return Err(SparseError::Invalid("the queue can't bind sparse memory").into());
        }
        self.check_signals(signals)?;
        check_devices(self.device(), binds)?;
        let built = build(binds)?;
        let Built {
            buffers,
            opaque,
            images,
            retained,
        } = built;
        let buffer_infos: Vec<_> = buffers
            .iter()
            .map(|(raw, binds)| {
                vk::SparseBufferMemoryBindInfo::default()
                    .buffer(*raw)
                    .binds(binds)
            })
            .collect();
        let opaque_infos: Vec<_> = opaque
            .iter()
            .map(|(raw, binds)| {
                vk::SparseImageOpaqueMemoryBindInfo::default()
                    .image(*raw)
                    .binds(binds)
            })
            .collect();
        let image_infos: Vec<_> = images
            .iter()
            .map(|(raw, binds)| {
                vk::SparseImageMemoryBindInfo::default()
                    .image(*raw)
                    .binds(binds)
            })
            .collect();
        let infos = (&buffer_infos[..], &opaque_infos[..], &image_infos[..]);
        self.submit_operation(retained, |queue, submission| {
            // SAFETY: the binds were checked against their resources, and
            // the caller vouches for ordering, memory and semaphores.
            unsafe { queue_bind(self, queue, infos, (waits, signals, submission)) }
        })
    }
}

/// Issues `vkQueueBindSparse`, signaling `submission` on the timeline
/// besides the caller's `signals`. Vulkan has a bind's signal wait only for
/// the bind itself, so the bind waits for the timeline's previous value.
///
/// # Safety
///
/// As for [`QueueTimeline::bind_sparse`], with `queue` locked.
unsafe fn queue_bind(
    timeline: &QueueTimeline,
    queue: vk::Queue,
    (buffers, opaque, images): (
        &[vk::SparseBufferMemoryBindInfo<'_>],
        &[vk::SparseImageOpaqueMemoryBindInfo<'_>],
        &[vk::SparseImageMemoryBindInfo<'_>],
    ),
    (waits, signals, submission): (
        &[vk::SemaphoreSubmitInfo<'_>],
        &[vk::SemaphoreSubmitInfo<'_>],
        Submission,
    ),
) -> Result<(), VulkanError> {
    let mut wait_semaphores: Vec<_> = waits.iter().map(|wait| wait.semaphore).collect();
    let mut wait_values: Vec<_> = waits.iter().map(|wait| wait.value).collect();
    wait_semaphores.push(timeline.semaphore());
    wait_values.push(submission.value() - 1);
    let mut signal_semaphores: Vec<_> = signals.iter().map(|signal| signal.semaphore).collect();
    let mut signal_values: Vec<_> = signals.iter().map(|signal| signal.value).collect();
    signal_semaphores.push(timeline.semaphore());
    signal_values.push(submission.value());
    let mut values = vk::TimelineSemaphoreSubmitInfo::default()
        .wait_semaphore_values(&wait_values)
        .signal_semaphore_values(&signal_values);
    let info = vk::BindSparseInfo::default()
        .wait_semaphores(&wait_semaphores)
        .buffer_binds(buffers)
        .image_opaque_binds(opaque)
        .image_binds(images)
        .signal_semaphores(&signal_semaphores)
        .push_next(&mut values);
    // SAFETY: the caller holds the queue's lock and vouches for the rest.
    unsafe {
        timeline
            .device()
            .raw()
            .queue_bind_sparse(queue, &[info], vk::Fence::null())
    }
    .during("vkQueueBindSparse")
}

/// Whether queues of `family` can bind sparse memory.
fn can_bind_sparse(device: &DeviceShared, family: u32) -> bool {
    device
        .queue_family_flags(family)
        .contains(vk::QueueFlags::SPARSE_BINDING)
}

/// Refuses resources and memory from a device other than the queue's.
fn check_devices(device: &DeviceShared, binds: &SparseBinds<'_>) -> Result<(), SparseError> {
    let require =
        |object: &DeviceShared, refusal| device.require_same(object, SparseError::Invalid(refusal));
    for (buffer, _) in binds.buffers {
        require(buffer.device(), "the buffer is from another device")?;
    }
    let opaque = binds.opaque.iter().map(|(image, _)| image);
    let images = binds.images.iter().map(|(image, _)| image);
    for image in opaque.chain(images) {
        require(image.device(), "the image is from another device")?;
    }
    let buffer_ranges = binds.buffers.iter().flat_map(|(_, ranges)| *ranges);
    let image_ranges = binds.opaque.iter().flat_map(|(_, ranges)| *ranges);
    let blocks = binds.images.iter().flat_map(|(_, blocks)| *blocks);
    let memory = buffer_ranges
        .chain(image_ranges)
        .map(|range| range.memory)
        .chain(blocks.map(|block| block.memory));
    for pages in memory.flatten() {
        require(pages.block.device(), "the memory is from another device")?;
    }
    Ok(())
}

/// Checks every bind and turns it into Vulkan's form; each resource keeps
/// the memory bound to it, and the result retains the resources. Leaves out
/// resources with nothing to bind, since Vulkan refuses an empty list.
fn build(binds: &SparseBinds<'_>) -> Result<Built, VulkanError> {
    let mut built = Built::default();
    for &(buffer, ranges) in binds.buffers {
        let sparse = buffer
            .sparse()
            .ok_or(SparseError::Invalid("the buffer isn't sparse"))?;
        if ranges.iter().any(|range| range.metadata) {
            return Err(SparseError::Invalid("a buffer has no metadata").into());
        }
        let raw = ranges_to_raw(sparse, ranges)?;
        if !raw.is_empty() {
            built.buffers.push((buffer.raw(), raw));
            built.retained.push(buffer.clone());
        }
    }
    for &(image, ranges) in binds.opaque {
        let sparse = image_sparse(image)?;
        for range in ranges.iter().filter(|range| range.metadata) {
            let bytes = (range.offset, range.size);
            check_metadata(sparse.image_requirements(), image.array_layers(), bytes)?;
        }
        let raw = ranges_to_raw(sparse, ranges)?;
        if !raw.is_empty() {
            built.opaque.push((image.raw(), raw));
            built.retained.push(image.clone());
        }
    }
    for &(image, blocks) in binds.images {
        let sparse = image_sparse(image)?;
        let raw = blocks
            .iter()
            .map(|block| block_to_raw(image, sparse, block))
            .collect::<Result<Vec<_>, _>>()?;
        if !raw.is_empty() {
            built.images.push((image.raw(), raw));
            built.retained.push(image.clone());
        }
    }
    Ok(built)
}

fn image_sparse(image: &Image) -> Result<&SparseMemory, SparseError> {
    image
        .sparse()
        .ok_or(SparseError::Invalid("the image isn't sparse"))
}

/// Checks byte-range binds and keeps their memory.
fn ranges_to_raw(
    sparse: &SparseMemory,
    ranges: &[RangeBind<'_>],
) -> Result<Vec<vk::SparseMemoryBind>, SparseError> {
    let page = sparse.page_size();
    ranges
        .iter()
        .map(|range| {
            check_range(sparse.size(), page, range.offset, range.size)?;
            let (memory, memory_offset) = page_memory(sparse, range.memory, range.size)?;
            let flags = if range.metadata {
                vk::SparseMemoryBindFlags::METADATA
            } else {
                vk::SparseMemoryBindFlags::empty()
            };
            Ok(vk::SparseMemoryBind {
                resource_offset: range.offset,
                size: range.size,
                memory,
                memory_offset,
                flags,
            })
        })
        .collect()
}

/// Checks a block bind of `image`, whose memory is `sparse`, and keeps the
/// memory it binds.
fn block_to_raw(
    image: &Image,
    sparse: &SparseMemory,
    block: &BlockBind<'_>,
) -> Result<vk::SparseImageMemoryBind, SparseError> {
    let granularity = block_granularity(image, sparse, block.subresource)?;
    let mip = mip_extent(image.extent(), block.subresource.mip_level);
    check_block(granularity, mip, block.offset, block.extent)?;
    let size = blocks_in(block.extent, granularity).saturating_mul(sparse.page_size());
    let (memory, memory_offset) = page_memory(sparse, block.memory, size)?;
    Ok(vk::SparseImageMemoryBind {
        subresource: block.subresource,
        offset: block.offset,
        extent: block.extent,
        memory,
        memory_offset,
        flags: vk::SparseMemoryBindFlags::empty(),
    })
}

/// The block shape of `subresource`, which must be in the image and
/// outside its aspect's mip tail.
fn block_granularity(
    image: &Image,
    sparse: &SparseMemory,
    subresource: vk::ImageSubresource,
) -> Result<vk::Extent3D, SparseError> {
    if subresource.aspect_mask.is_empty() {
        return Err(SparseError::Invalid("a block bind names no aspect"));
    }
    let aspect = sparse
        .image_requirements()
        .iter()
        .find(|requirements| {
            requirements
                .format_properties
                .aspect_mask
                .contains(subresource.aspect_mask)
        })
        .ok_or(SparseError::Invalid(
            "the image binds no blocks for that aspect",
        ))?;
    if subresource.mip_level >= image.mip_levels()
        || subresource.array_layer >= image.array_layers()
    {
        return Err(SparseError::Invalid(
            "a block bind's subresource isn't in the image",
        ));
    }
    if subresource.mip_level >= aspect.image_mip_tail_first_lod {
        return Err(SparseError::Invalid(
            "the mip tail binds opaquely, not by block",
        ));
    }
    Ok(aspect.format_properties.image_granularity)
}

/// The raw memory and offset `size` bytes of `memory` bind, or none to
/// unbind; the resource keeps the block.
fn page_memory(
    sparse: &SparseMemory,
    memory: Option<PageMemory<'_>>,
    size: u64,
) -> Result<(vk::DeviceMemory, u64), SparseError> {
    let Some(memory) = memory else {
        return Ok((vk::DeviceMemory::null(), 0));
    };
    let block = memory.block;
    check_memory(block.size(), sparse.page_size(), memory.offset, size)?;
    sparse.keep(block);
    Ok((block.memory(), block.offset() + memory.offset))
}
