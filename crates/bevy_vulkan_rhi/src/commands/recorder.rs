//! Recording commands, and retaining every resource they use.

use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::marker::PhantomData;

use ash::vk;

use super::active_scope::ActiveScope;
use super::dynamic_tracker::DynamicTracker;
use super::labels::LabelDepth;
use super::pool::PoolShared;
use super::queue_rules::{GRAPHICS, TRANSFERS};
use super::secondary::ListKind;
use super::shader_object_commands::BoundShaders;
use super::structure_writes::StructureWrite;
use super::timeline::TimelineId;
use super::transfer_rules::check_regions;
use super::{CommandError, Completion, Submission};
use crate::buffer::Buffer;
use crate::capabilities::capability::Feature;
use crate::descriptor::buffer::DescriptorHeap;
use crate::descriptor::DescriptorSet;
use crate::device::{barrier_source_stage, fill_ranges};
use crate::error::{VkResultExt, VulkanError};
use crate::memory::MemoryError;
use crate::query::ActiveQueries;
use crate::render_pass::{RenderPassError, SubpassProgress};
use crate::video::encode_scope::EncodeScope;
use crate::video::VideoSession;

/// Largest `vkCmdUpdateBuffer` payload the spec allows.
const MAX_UPDATE_SIZE: usize = 65536;

/// Dynamic rendering a list began.
#[derive(Clone, Copy, Debug)]
pub(super) struct BegunRendering {
    /// How many color attachments it has.
    pub(super) colors: u32,
    /// The views it renders, as a bit mask; 0 without multiview.
    pub(super) view_mask: u32,
}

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
    /// The writes of acceleration structures, in order.
    pub(super) structure_writes: Vec<StructureWrite>,
    retained: Vec<Arc<dyn Any + Send + Sync>>,
    pub(super) labels: LabelDepth,
    pub(super) kind: ListKind,
    /// The flags of the rendering in progress, if any: begun in this list,
    /// or inherited, as [`ListKind::inherited_rendering`] says.
    pub(super) rendering: Option<vk::RenderingFlags>,
    /// The dynamic rendering in progress, when this list began it.
    pub(super) begun: Option<BegunRendering>,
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
    /// The transform feedback slots with buffers bound.
    pub(super) feedback_slots: BTreeSet<u32>,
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
    /// The writes of acceleration structures, in order, those of executed
    /// lists included. They stay here, and so keep alive what the list
    /// writes and replaces itself.
    pub(super) structure_writes: Vec<StructureWrite>,
    _retained: Vec<Arc<dyn Any + Send + Sync>>,
}

impl CommandList {
    pub(super) fn raw(&self) -> vk::CommandBuffer {
        self.raw
    }

    pub(super) fn timeline(&self) -> TimelineId {
        self.pool.timeline
    }

    /// Claims every buffer the list uses, and those its descriptor sets
    /// name now, for `submission`, which is about to be made. A write to
    /// a set from here on may only touch descriptors the submission
    /// doesn't use, so it adds no buffer to claim. When one is refused,
    /// [`Self::release_claims`] takes the others back.
    pub(super) fn claim_buffers(
        &mut self,
        completion: &Arc<Completion>,
        submission: Submission,
    ) -> Result<(), MemoryError> {
        for set in &self.sets {
            self.buffers.extend(set.buffers());
        }
        self.buffers
            .iter()
            .try_for_each(|buffer| buffer.claim_for_gpu(completion, submission))
    }

    /// Takes back the claims for `submission`, which wasn't made.
    pub(super) fn release_claims(&self, submission: Submission) {
        for buffer in &self.buffers {
            buffer.release_claim(submission);
        }
    }

    /// Marks the buffers claimed for `submission`, which was just made, as
    /// used by it.
    pub(super) fn mark_in_flight(&self, completion: &Arc<Completion>, submission: Submission) {
        for buffer in &self.buffers {
            buffer.mark_in_flight(completion, submission);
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
            structure_writes: Vec::new(),
            retained: Vec::new(),
            labels: LabelDepth::default(),
            kind,
            rendering: kind.inherited_rendering(),
            begun: None,
            subpass: None,
            descriptor_heaps: Vec::new(),
            queries: ActiveQueries::default(),
            rendering_count: 0,
            dynamic: DynamicTracker::default(),
            shaders: BoundShaders::default(),
            pipeline_stages: vk::ShaderStageFlags::empty(),
            conditional: ActiveScope::new("conditional rendering"),
            feedback: ActiveScope::new("transform feedback"),
            feedback_slots: BTreeSet::new(),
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
            structure_writes: self.structure_writes,
            _retained: self.retained,
            kind: self.kind,
        })
    }

    /// Copies `regions`, at least one, from `src` to `dst`. Transfers
    /// record outside rendering and video coding.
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
        self.require_transfer(TRANSFERS)?;
        self.require_usage(src, vk::BufferUsageFlags::TRANSFER_SRC, "TRANSFER_SRC")?;
        self.require_usage(dst, vk::BufferUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        check_regions(regions)?;
        for region in regions {
            if region.size == 0 {
                return Err(CommandError::Invalid("a copied region has at least one byte").into());
            }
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
        self.require_transfer(TRANSFERS)?;
        self.require_usage(dst, vk::BufferUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        if size == 0 {
            return Err(CommandError::Invalid("a fill writes at least 4 bytes").into());
        }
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
        self.require_transfer(TRANSFERS)?;
        self.require_usage(dst, vk::BufferUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        if data.is_empty() {
            return Err(CommandError::Invalid("an update writes at least 4 bytes").into());
        }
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

    /// Begins dynamic rendering. Refused inside rendering or a video coding
    /// scope.
    ///
    /// # Safety
    /// `info` must follow Vulkan's rules, whatever is chained to it included:
    /// its render area isn't empty and stays inside every attachment, which has
    /// the layers or views rendered, and its features are on. The attachments
    /// must belong to this device, be in the layouts named, and outlive the
    /// list's submission; barriers must order their accesses.
    pub unsafe fn begin_rendering(
        &mut self,
        info: &vk::RenderingInfo<'_>,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        self.outside_video_coding()?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("renderings").into());
        }
        let nests = self.kind != ListKind::Primary
            && info
                .flags
                .contains(vk::RenderingFlags::CONTENTS_SECONDARY_COMMAND_BUFFERS);
        if nests && !self.device_shared().has(Feature::NESTED_COMMAND_BUFFER) {
            return Err(
                CommandError::FeatureNotEnabled(Feature::NESTED_COMMAND_BUFFER.name()).into(),
            );
        }
        // SAFETY: outside rendering and video coding, on a graphics queue; the
        // caller vouches for the attachments.
        unsafe { self.device().cmd_begin_rendering(self.raw, info) };
        self.rendering = Some(info.flags);
        self.begun = Some(BegunRendering {
            colors: info.color_attachment_count,
            view_mask: info.view_mask,
        });
        self.rendering_count = self.rendering_count.wrapping_add(1);
        Ok(())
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
        self.begun = None;
    }

    /// How many views the rendering in progress renders; 0 without
    /// multiview, which lists that inherit their rendering never have.
    pub(super) fn rendered_views(&self) -> u32 {
        let subpass = self.subpass.as_ref().map(SubpassProgress::views);
        let begun = self.begun.map(|begun| begun.view_mask.count_ones());
        subpass.or(begun).unwrap_or(0)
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
