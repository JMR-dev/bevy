//! Recording commands, and retaining every resource they use.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::marker::PhantomData;

use ash::vk;

use super::active_scope::ActiveScope;
use super::dynamic_tracker::DynamicTracker;
use super::labels::LabelDepth;
use super::pool::PoolShared;
use super::queue_rules::{BARRIERS, TRANSFERS};
use super::secondary::ListKind;
use super::shader_object_commands::BoundShaders;
use super::timeline::TimelineId;
use super::{CommandError, QueueTimeline, Submission};
use crate::barrier::{image_masks, memory_masks, Access, Contents};
use crate::buffer::Buffer;
use crate::descriptor::buffer::DescriptorHeap;
use crate::descriptor::DescriptorSet;
use crate::device::{barrier_source_stage, fill_ranges};
use crate::error::{VkResultExt, VulkanError};
use crate::query::ActiveQueries;
use crate::render_pass::{RenderPassError, SubpassProgress};
use crate::video::encode_scope::EncodeScope;
use crate::video::VideoSession;

/// Largest `vkCmdUpdateBuffer` payload the spec allows.
const MAX_UPDATE_SIZE: usize = 65536;

/// Records one command list. Commands whose correctness depends on barriers
/// are `unsafe`; the barriers themselves are derived by [`crate::barrier`].
#[derive(Debug)]
pub struct CommandRecorder<'pool> {
    raw: vk::CommandBuffer,
    pool: Arc<PoolShared>,
    pub(super) buffers: Vec<Arc<Buffer>>,
    /// The descriptor sets bound, whose buffers may change until the list
    /// is submitted.
    pub(super) sets: Vec<Arc<DescriptorSet>>,
    retained: Vec<Arc<dyn Any + Send + Sync>>,
    pub(super) labels: LabelDepth,
    pub(super) kind: ListKind,
    /// The flags of the rendering in progress, if any: begun in this list,
    /// or inherited, as [`ListKind::inherited_rendering`] says.
    pub(super) rendering: Option<vk::RenderingFlags>,
    /// The color attachments of the dynamic rendering this list began, while
    /// it is in progress.
    pub(super) dynamic_colors: Option<u32>,
    /// The subpass in progress, when rendering is a render pass.
    pub(super) subpass: Option<SubpassProgress>,
    /// The descriptor heaps bound now, in binding order.
    pub(super) descriptor_heaps: Vec<Arc<DescriptorHeap>>,
    /// The queries begun and not yet ended.
    pub(super) queries: ActiveQueries,
    /// How many times rendering has begun, naming the instance in progress.
    pub(super) rendering_count: u32,
    /// The dynamic state set, checked against the bound pipeline.
    pub(super) dynamic: DynamicTracker,
    /// The stages shader objects are bound to.
    pub(super) shaders: BoundShaders,
    /// The graphics stages of the bound graphics pipeline.
    pub(super) pipeline_stages: vk::ShaderStageFlags,
    /// Whether conditional rendering is active, and where it began.
    pub(super) conditional: ActiveScope,
    /// Whether transform feedback is active, and where it began.
    pub(super) feedback: ActiveScope,
    /// Whether a video coding scope is active.
    pub(super) video: ActiveScope,
    /// The session the active video coding scope codes with.
    pub(super) video_session: Option<Arc<VideoSession>>,
    /// The encode state of that scope.
    pub(super) video_encode: EncodeScope,
    /// Ties the recorder to the pool's `&mut` borrow.
    _pool: PhantomData<&'pool mut ()>,
}

/// A finished command list, ready to submit on its pool's timeline. It keeps
/// its resources alive until the submission finishes and is maintained.
#[derive(Debug)]
pub struct CommandList {
    raw: vk::CommandBuffer,
    pool: Arc<PoolShared>,
    pub(super) buffers: Vec<Arc<Buffer>>,
    pub(super) sets: Vec<Arc<DescriptorSet>>,
    pub(super) kind: ListKind,
    _retained: Vec<Arc<dyn Any + Send + Sync>>,
}

impl CommandList {
    pub(super) fn raw(&self) -> vk::CommandBuffer {
        self.raw
    }

    pub(super) fn timeline(&self) -> TimelineId {
        self.pool.timeline
    }

    /// Marks every buffer the list uses, and those its descriptor sets
    /// name now, as used by `submission`, which was just made. A write to
    /// a set from here on may only touch descriptors the submission
    /// doesn't use, so it adds no buffer to mark.
    pub(super) fn mark_in_flight(&mut self, timeline: &Arc<QueueTimeline>, submission: Submission) {
        for set in &self.sets {
            self.buffers.extend(set.buffers());
        }
        for buffer in &self.buffers {
            buffer.mark_in_flight(timeline, submission);
        }
    }
}

impl<'pool> CommandRecorder<'pool> {
    pub(super) fn new(raw: vk::CommandBuffer, pool: &Arc<PoolShared>, kind: ListKind) -> Self {
        Self {
            raw,
            pool: pool.clone(),
            buffers: Vec::new(),
            sets: Vec::new(),
            retained: Vec::new(),
            labels: LabelDepth::default(),
            kind,
            rendering: kind.inherited_rendering(),
            dynamic_colors: None,
            subpass: None,
            descriptor_heaps: Vec::new(),
            queries: ActiveQueries::default(),
            rendering_count: 0,
            dynamic: DynamicTracker::default(),
            shaders: BoundShaders::default(),
            pipeline_stages: vk::ShaderStageFlags::empty(),
            conditional: ActiveScope::new("conditional rendering"),
            feedback: ActiveScope::new("transform feedback"),
            video: ActiveScope::new("video coding"),
            video_session: None,
            video_encode: EncodeScope::default(),
            _pool: PhantomData,
        }
    }

    /// The command buffer, for commands this crate doesn't wrap yet. Retain
    /// what they use with [`Self::retain`].
    pub fn raw(&self) -> vk::CommandBuffer {
        self.raw
    }

    /// Keeps `resource` alive until the list's submission finishes.
    pub fn retain(&mut self, resource: Arc<dyn Any + Send + Sync>) {
        self.retained.push(resource);
    }

    /// Ends recording. Refused while labels, queries, rendering or another
    /// scope this list began are still open.
    pub fn finish(mut self) -> Result<CommandList, VulkanError> {
        let open = self.labels.count();
        if open > 0 {
            return Err(CommandError::LabelsOpen(open).into());
        }
        self.queries.check_finished()?;
        self.conditional.check_finished()?;
        self.feedback.check_finished()?;
        self.video.check_finished()?;
        if self.subpass.is_some() {
            return Err(RenderPassError::Invalid("the render pass hasn't ended").into());
        }
        if self.rendering.is_some() && !self.inherits_rendering() {
            return Err(CommandError::StillActive("rendering").into());
        }
        // SAFETY: the buffer is recording, on this thread.
        unsafe { self.device().end_command_buffer(self.raw) }.during("vkEndCommandBuffer")?;
        self.buffers.sort_by_key(Arc::as_ptr);
        self.buffers.dedup_by(|a, b| Arc::ptr_eq(a, b));
        self.sets.sort_by_key(Arc::as_ptr);
        self.sets.dedup_by(|a, b| Arc::ptr_eq(a, b));
        Ok(CommandList {
            raw: self.raw,
            pool: self.pool,
            buffers: self.buffers,
            sets: self.sets,
            _retained: self.retained,
            kind: self.kind,
        })
    }

    /// Orders all memory accesses in `before` against those in `after`.
    pub fn memory_barrier(
        &mut self,
        before: &[Access],
        after: &[Access],
    ) -> Result<(), VulkanError> {
        self.require_queue(BARRIERS)?;
        let Some(masks) = memory_masks(before, after).map_err(CommandError::from)? else {
            return Ok(());
        };
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(self.source_stage(masks.src_stage))
            .src_access_mask(masks.src_access)
            .dst_stage_mask(masks.dst_stage)
            .dst_access_mask(masks.dst_access)];
        let dependency = vk::DependencyInfo::default().memory_barriers(&barrier);
        // SAFETY: a barrier only orders work; the buffer is recording.
        unsafe { self.device().cmd_pipeline_barrier2(self.raw, &dependency) };
        Ok(())
    }

    /// Orders accesses to all of `buffer` in `before` against those in `after`.
    pub fn buffer_barrier(
        &mut self,
        buffer: &Arc<Buffer>,
        before: &[Access],
        after: &[Access],
    ) -> Result<(), VulkanError> {
        self.require_queue(BARRIERS)?;
        self.require_own_buffer(buffer)?;
        let Some(masks) = memory_masks(before, after).map_err(CommandError::from)? else {
            return Ok(());
        };
        let barrier = [vk::BufferMemoryBarrier2::default()
            .src_stage_mask(self.source_stage(masks.src_stage))
            .src_access_mask(masks.src_access)
            .dst_stage_mask(masks.dst_stage)
            .dst_access_mask(masks.dst_access)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .buffer(buffer.raw())
            .size(vk::WHOLE_SIZE)];
        let dependency = vk::DependencyInfo::default().buffer_memory_barriers(&barrier);
        // SAFETY: the buffer is retained below, so it outlives the list.
        unsafe { self.device().cmd_pipeline_barrier2(self.raw, &dependency) };
        self.buffers.push(buffer.clone());
        Ok(())
    }

    /// Orders accesses to `range` of `image`, changing its layout as needed.
    /// The first barrier on a swapchain's image after its acquire has
    /// [`Access::Acquired`] as `before`, even when the contents are
    /// discarded.
    ///
    /// # Safety
    /// `image` must belong to this device and outlive the list's submission,
    /// and its current layout must be the one `before` implies.
    pub unsafe fn image_barrier(
        &mut self,
        image: vk::Image,
        range: vk::ImageSubresourceRange,
        before: &[Access],
        after: &[Access],
        contents: Contents,
    ) -> Result<(), VulkanError> {
        self.require_queue(BARRIERS)?;
        let Some(masks) = image_masks(before, after, contents).map_err(CommandError::from)? else {
            return Ok(());
        };
        let barrier = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(self.source_stage(masks.masks.src_stage))
            .src_access_mask(masks.masks.src_access)
            .dst_stage_mask(masks.masks.dst_stage)
            .dst_access_mask(masks.masks.dst_access)
            .old_layout(masks.old_layout)
            .new_layout(masks.new_layout)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range)];
        let dependency = vk::DependencyInfo::default().image_memory_barriers(&barrier);
        // SAFETY: the caller vouches for the image and its layout.
        unsafe { self.device().cmd_pipeline_barrier2(self.raw, &dependency) };
        Ok(())
    }

    /// Copies `regions` from `src` to `dst`.
    ///
    /// # Safety
    /// Barriers must order the copy against other accesses to both buffers,
    /// and regions within one buffer must not overlap.
    pub unsafe fn copy_buffer(
        &mut self,
        src: &Arc<Buffer>,
        dst: &Arc<Buffer>,
        regions: &[vk::BufferCopy],
    ) -> Result<(), VulkanError> {
        self.require_queue(TRANSFERS)?;
        require_usage(src, vk::BufferUsageFlags::TRANSFER_SRC, "TRANSFER_SRC")?;
        require_usage(dst, vk::BufferUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        for region in regions {
            check_range(src, region.src_offset, region.size)?;
            check_range(dst, region.dst_offset, region.size)?;
        }
        // SAFETY: usages and ranges were checked; the caller orders the copy.
        unsafe {
            self.device()
                .cmd_copy_buffer(self.raw, src.raw(), dst.raw(), regions);
        };
        self.buffers.extend([src.clone(), dst.clone()]);
        Ok(())
    }

    /// Fills `size` bytes of `dst` at `offset` with the 32-bit `data`.
    ///
    /// # Safety
    /// Barriers must order the fill against other accesses to `dst`.
    pub unsafe fn fill_buffer(
        &mut self,
        dst: &Arc<Buffer>,
        offset: u64,
        size: u64,
        data: u32,
    ) -> Result<(), VulkanError> {
        self.require_queue(TRANSFERS)?;
        require_usage(dst, vk::BufferUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        if !offset.is_multiple_of(4) || !size.is_multiple_of(4) {
            return Err(
                CommandError::Misaligned("fill offset and size must be multiples of 4").into(),
            );
        }
        check_range(dst, offset, size)?;
        let workarounds = self.pool.device.workarounds();
        for (offset, size) in fill_ranges(workarounds, offset, size).into_iter().flatten() {
            // SAFETY: as checked above; the caller orders the fill.
            unsafe {
                self.device()
                    .cmd_fill_buffer(self.raw, dst.raw(), offset, size, data);
            };
        }
        self.buffers.push(dst.clone());
        Ok(())
    }

    /// Writes `data`, at most 65536 bytes, into `dst` at `offset`.
    ///
    /// # Safety
    /// Barriers must order the update against other accesses to `dst`.
    pub unsafe fn update_buffer(
        &mut self,
        dst: &Arc<Buffer>,
        offset: u64,
        data: &[u8],
    ) -> Result<(), VulkanError> {
        self.require_queue(TRANSFERS)?;
        require_usage(dst, vk::BufferUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        if !offset.is_multiple_of(4)
            || !data.len().is_multiple_of(4)
            || data.len() > MAX_UPDATE_SIZE
        {
            return Err(CommandError::Misaligned(
                "update offset and size must be multiples of 4, and size at most 65536",
            )
            .into());
        }
        check_range(dst, offset, data.len() as u64)?;
        // SAFETY: as checked above; the data is copied into the command buffer.
        unsafe {
            self.device()
                .cmd_update_buffer(self.raw, dst.raw(), offset, data);
        };
        self.buffers.push(dst.clone());
        Ok(())
    }

    /// Begins dynamic rendering.
    ///
    /// # Safety
    /// The list's queue family must support graphics. Rendering must not
    /// already be in progress, whether this list began it or inherited it.
    /// The attachments must belong to this device, be in the layouts named,
    /// and outlive the list's submission; barriers must order their
    /// accesses.
    pub unsafe fn begin_rendering(&mut self, info: &vk::RenderingInfo<'_>) {
        // SAFETY: the caller vouches for the attachments.
        unsafe { self.device().cmd_begin_rendering(self.raw, info) };
        self.rendering = Some(info.flags);
        self.dynamic_colors = Some(info.color_attachment_count);
        self.rendering_count = self.rendering_count.wrapping_add(1);
    }

    /// Ends dynamic rendering. Does nothing in a list that inherited its
    /// rendering, which only the primary list ends.
    ///
    /// # Safety
    /// Unless inherited, rendering must have begun in this list with
    /// [`Self::begin_rendering`], and queries and transform feedback begun
    /// inside it must have ended.
    pub unsafe fn end_rendering(&mut self) {
        if self.inherits_rendering() {
            return;
        }
        // SAFETY: the caller guarantees rendering is active.
        unsafe { self.device().cmd_end_rendering(self.raw) };
        self.rendering = None;
        self.dynamic_colors = None;
    }

    fn inherits_rendering(&self) -> bool {
        self.kind.inherited_rendering().is_some()
    }

    pub(super) fn pool_timestamps(&self) -> Option<crate::query::TimestampClock> {
        self.pool.timestamps
    }

    pub(super) fn family(&self) -> u32 {
        self.pool.family
    }

    pub(super) fn queue_flags(&self) -> vk::QueueFlags {
        self.pool.queue_flags
    }

    pub(super) fn timeline(&self) -> TimelineId {
        self.pool.timeline
    }

    /// Refuses a buffer from a device other than the list's.
    pub(super) fn require_own_buffer(&self, buffer: &Buffer) -> Result<(), CommandError> {
        let refusal = CommandError::Invalid("the buffer is from another device");
        self.device_shared().require_same(buffer.device(), refusal)
    }

    pub(super) fn track_buffer(&mut self, buffer: &Arc<Buffer>) {
        self.buffers.push(buffer.clone());
    }

    pub(super) fn device(&self) -> &ash::Device {
        self.pool.device.raw()
    }

    pub(super) fn device_shared(&self) -> &crate::device::DeviceShared {
        &self.pool.device
    }

    pub(super) fn source_stage(&self, stage: vk::PipelineStageFlags2) -> vk::PipelineStageFlags2 {
        barrier_source_stage(self.pool.device.workarounds(), stage)
    }
}

pub(super) fn require_usage(
    buffer: &Buffer,
    usage: vk::BufferUsageFlags,
    name: &'static str,
) -> Result<(), VulkanError> {
    if buffer.usage().contains(usage) {
        Ok(())
    } else {
        Err(CommandError::MissingUsage(name).into())
    }
}

pub(super) fn check_range(buffer: &Buffer, offset: u64, size: u64) -> Result<(), VulkanError> {
    let buffer_size = buffer.size();
    if offset
        .checked_add(size)
        .is_some_and(|end| end <= buffer_size)
    {
        Ok(())
    } else {
        Err(CommandError::OutOfRange {
            offset,
            size,
            buffer_size,
        }
        .into())
    }
}
