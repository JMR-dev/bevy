//! Transform feedback (`VK_EXT_transform_feedback`): capturing vertex
//! outputs into buffers, counting what was captured, drawing it again,
//! and per-stream queries. ash 0.38 has only its raw functions.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::ext::transform_feedback::DeviceFn;
use ash::vk;

use super::feedback_rules::{
    check_byte_count_draw, check_feedback_buffers, check_slots, check_stream, FeedbackLimits,
    FeedbackRange,
};
use super::indirect_rules::check_args;
use super::queue_rules::GRAPHICS;
use super::{CommandError, CommandRecorder};
use crate::buffer::Buffer;
use crate::device::extension_properties;
use crate::error::VulkanError;
use crate::query::{check_range, QueryError, QueryId, QueryKind, QueryPool};

/// A buffer range transform feedback captures into.
#[derive(Clone, Copy, Debug)]
pub struct FeedbackBuffer<'a> {
    /// The buffer, made with `TRANSFORM_FEEDBACK_BUFFER_EXT`.
    pub buffer: &'a Arc<Buffer>,
    /// Where capture starts; a multiple of 4.
    pub offset: u64,
    /// The bytes captured, or `None` for the rest of the buffer.
    pub size: Option<u64>,
}

/// A counter of bytes captured: a buffer made with
/// `TRANSFORM_FEEDBACK_COUNTER_BUFFER_EXT`, and the offset of its `u32`.
pub type FeedbackCounter<'a> = (&'a Arc<Buffer>, u64);

impl CommandRecorder<'_> {
    /// Binds `buffers` to transform feedback slots from `first`, while
    /// transform feedback isn't active. Needs `transformFeedback`.
    pub fn bind_transform_feedback_buffers(
        &mut self,
        first: u32,
        buffers: &[FeedbackBuffer<'_>],
    ) -> Result<(), VulkanError> {
        let (fns, limits) = self.feedback()?;
        if self.feedback.is_active() {
            return Err(CommandError::AlreadyActive("transform feedback").into());
        }
        let ranges: Vec<_> = buffers
            .iter()
            .map(|bound| FeedbackRange {
                offset: bound.offset,
                size: bound.size,
                buffer_size: bound.buffer.size(),
            })
            .collect();
        check_feedback_buffers(first, &ranges, &limits)?;
        for bound in buffers {
            self.require_usage(
                bound.buffer,
                vk::BufferUsageFlags::TRANSFORM_FEEDBACK_BUFFER_EXT,
                "TRANSFORM_FEEDBACK_BUFFER_EXT",
            )?;
        }
        let raw: Vec<_> = buffers.iter().map(|bound| bound.buffer.raw()).collect();
        let offsets: Vec<_> = buffers.iter().map(|bound| bound.offset).collect();
        let sizes: Vec<_> = buffers
            .iter()
            .map(|bound| bound.size.unwrap_or(vk::WHOLE_SIZE))
            .collect();
        let bind = fns.cmd_bind_transform_feedback_buffers_ext;
        // SAFETY: the feature is on, transform feedback isn't active, and
        // the slots, usages and ranges were checked; the arrays outlive the
        // call and have one entry per buffer.
        unsafe {
            bind(
                self.raw(),
                first,
                len_u32(buffers.len()),
                raw.as_ptr(),
                offsets.as_ptr(),
                sizes.as_ptr(),
            );
        }
        for (slot, bound) in (first..).zip(buffers) {
            self.track_buffer(bound.buffer);
            self.feedback_slots.insert(slot);
        }
        Ok(())
    }

    /// Begins capturing the bound pipeline's transform feedback outputs
    /// into the bound buffers, inside rendering without multiview. A
    /// counter given for a slot, none past the buffers bound, resumes
    /// capture where it says; `None` starts at the buffer's offset.
    ///
    /// # Safety
    ///
    /// The bound pipeline's, or shader objects', last stage before
    /// rasterization was compiled with the `Xfb` execution mode. The bound
    /// buffers' captured ranges are ordered against other
    /// accesses as [`crate::barrier::Access::TransformFeedbackWrite`], and
    /// the counters given were written by an earlier end and ordered as
    /// [`crate::barrier::Access::TransformFeedbackCounterRead`].
    pub unsafe fn begin_transform_feedback(
        &mut self,
        first_counter: u32,
        counters: &[Option<FeedbackCounter<'_>>],
    ) -> Result<(), VulkanError> {
        if self.rendering.is_none() {
            return Err(CommandError::OutsideRendering("transform feedback").into());
        }
        let (fns, limits) = self.feedback()?;
        let begin = fns.cmd_begin_transform_feedback_ext;
        self.check_counters(first_counter, counters, &limits)?;
        self.check_feedback_state(first_counter, counters.len())?;
        self.feedback.begin(self.rendering_scope())?;
        let (raw, offsets) = raw_counters(counters);
        // SAFETY: inside rendering, with transform feedback not active
        // before and the counters and bound state checked; the caller
        // vouches for ordering and the pipeline's execution mode.
        unsafe {
            begin(
                self.raw(),
                first_counter,
                len_u32(counters.len()),
                raw.as_ptr(),
                offsets.as_ptr(),
            );
        }
        self.track_counters(counters);
        Ok(())
    }

    /// Ends capture, in the rendering instance it began in, writing the
    /// bytes captured into each counter given.
    ///
    /// # Safety
    ///
    /// The counters' values are ordered against other accesses as
    /// [`crate::barrier::Access::TransformFeedbackCounterWrite`].
    pub unsafe fn end_transform_feedback(
        &mut self,
        first_counter: u32,
        counters: &[Option<FeedbackCounter<'_>>],
    ) -> Result<(), VulkanError> {
        let (fns, limits) = self.feedback()?;
        let end = fns.cmd_end_transform_feedback_ext;
        self.check_counters(first_counter, counters, &limits)?;
        self.feedback.end(self.rendering_scope())?;
        let (raw, offsets) = raw_counters(counters);
        // SAFETY: capture is active and began in this rendering instance;
        // the counters were checked and the caller vouches for ordering.
        unsafe {
            end(
                self.raw(),
                first_counter,
                len_u32(counters.len()),
                raw.as_ptr(),
                offsets.as_ptr(),
            );
        }
        self.track_counters(counters);
        Ok(())
    }

    /// Draws the vertices a counter says were captured, `vertex_stride`
    /// bytes each, less `counter_offset` bytes. The counter's buffer also
    /// needs `INDIRECT_BUFFER`, and the device `transformFeedbackDraw`.
    ///
    /// # Safety
    ///
    /// As for [`Self::draw`], with the counter written and ordered before
    /// the draw as [`crate::barrier::Access::TransformFeedbackCounterRead`].
    pub unsafe fn draw_indirect_byte_count(
        &mut self,
        (instance_count, first_instance): (u32, u32),
        (counter, counter_buffer_offset): FeedbackCounter<'_>,
        counter_offset: u32,
        vertex_stride: u32,
    ) -> Result<(), VulkanError> {
        self.require_rendering()?;
        let (fns, limits) = self.feedback()?;
        check_byte_count_draw(vertex_stride, counter_offset, &limits)?;
        self.require_usage(
            counter,
            vk::BufferUsageFlags::INDIRECT_BUFFER,
            "INDIRECT_BUFFER",
        )?;
        check_args(counter_buffer_offset, 4, counter.size())?;
        let draw = fns.cmd_draw_indirect_byte_count_ext;
        // SAFETY: inside rendering with the draw checked; the caller
        // vouches for the counter's value and the bound state.
        unsafe {
            draw(
                self.raw(),
                instance_count,
                first_instance,
                counter.raw(),
                counter_buffer_offset,
                counter_offset,
                vertex_stride,
            );
        }
        self.track_buffer(counter);
        Ok(())
    }

    /// Begins transform feedback stream query `query`, counting vertex
    /// stream `stream`.
    ///
    /// # Safety
    ///
    /// As for [`Self::begin_query`].
    pub unsafe fn begin_stream_query(
        &mut self,
        pool: &Arc<QueryPool>,
        query: u32,
        stream: u32,
    ) -> Result<(), VulkanError> {
        let begin = self
            .check_stream_query(pool, query, stream)?
            .cmd_begin_query_indexed_ext;
        let id = QueryId {
            pool: pool.raw(),
            query,
            stream,
        };
        self.queries
            .begin(id, pool.kind().raw(), self.rendering_scope())?;
        // SAFETY: the query is in the pool and not active in this list, and
        // the stream exists; the caller vouches for its state across lists.
        unsafe {
            begin(
                self.raw(),
                pool.raw(),
                query,
                vk::QueryControlFlags::empty(),
                stream,
            );
        }
        self.retain(pool.clone());
        Ok(())
    }

    /// Ends a stream query begun with [`Self::begin_stream_query`] on the
    /// same `stream`.
    ///
    /// # Safety
    ///
    /// As for [`Self::begin_query`].
    pub unsafe fn end_stream_query(
        &mut self,
        pool: &Arc<QueryPool>,
        query: u32,
        stream: u32,
    ) -> Result<(), VulkanError> {
        let end = self
            .check_stream_query(pool, query, stream)?
            .cmd_end_query_indexed_ext;
        let id = QueryId {
            pool: pool.raw(),
            query,
            stream,
        };
        self.queries.end(id, self.rendering_scope())?;
        // SAFETY: the query is active in this list, in this scope.
        unsafe { end(self.raw(), pool.raw(), query, stream) };
        Ok(())
    }

    fn check_stream_query(
        &self,
        pool: &QueryPool,
        query: u32,
        stream: u32,
    ) -> Result<&DeviceFn, VulkanError> {
        let (fns, limits) = self.feedback()?;
        if pool.kind() != QueryKind::TransformFeedbackStream {
            return Err(QueryError::Invalid("stream queries count transform feedback").into());
        }
        self.require_own_pool(pool)?;
        check_range(query, 1, pool.size())?;
        check_stream(stream, &limits)?;
        Ok(fns)
    }

    /// The functions and limits; needs `transformFeedback`.
    fn feedback(&self) -> Result<(&DeviceFn, FeedbackLimits), CommandError> {
        self.require_queue(GRAPHICS)?;
        self.require_feature("transformFeedback")?;
        let device = self.device_shared();
        let missing = || CommandError::NeedsExtension("VK_EXT_transform_feedback");
        let fns = device
            .extension_fns
            .transform_feedback
            .as_ref()
            .map(ash::ext::transform_feedback::Device::fp)
            .ok_or_else(missing)?;
        let properties = extension_properties::<vk::PhysicalDeviceTransformFeedbackPropertiesEXT>(
            device,
            ash::ext::transform_feedback::NAME,
        )
        .ok_or_else(missing)?;
        let limits = FeedbackLimits {
            max_buffers: properties.max_transform_feedback_buffers,
            max_buffer_size: properties.max_transform_feedback_buffer_size,
            max_data_stride: properties.max_transform_feedback_buffer_data_stride,
            max_streams: properties.max_transform_feedback_streams,
            draw: properties.transform_feedback_draw == vk::TRUE,
        };
        Ok((fns, limits))
    }

    /// Checks what is bound, and the rendering in progress, let transform
    /// feedback begin with `counters` counters from slot `first`.
    fn check_feedback_state(&self, first: u32, counters: usize) -> Result<(), CommandError> {
        let subpass_views = self.subpass.is_some_and(|subpass| subpass.is_multiview());
        let rendering_views = self.begun.is_some_and(|begun| begun.view_mask != 0);
        if subpass_views || rendering_views {
            return Err(CommandError::InsideRendering(
                "transform feedback with multiview",
            ));
        }
        let shader_objects = self
            .device_shared()
            .enabled_features()
            .is_on("shaderObject");
        if self.pipeline_stages.is_empty() && !shader_objects {
            return Err(CommandError::Invalid(
                "transform feedback needs a bound graphics pipeline",
            ));
        }
        if first as usize + counters > self.feedback_slots.len() {
            return Err(CommandError::Invalid(
                "transform feedback counters reach past the buffers bound",
            ));
        }
        Ok(())
    }

    /// Checks counters from slot `first` fit the slots, and each given one
    /// takes counter use and holds its `u32`.
    fn check_counters(
        &self,
        first: u32,
        counters: &[Option<FeedbackCounter<'_>>],
        limits: &FeedbackLimits,
    ) -> Result<(), VulkanError> {
        check_slots(first, counters.len(), limits)?;
        for (buffer, offset) in counters.iter().flatten() {
            self.require_usage(
                buffer,
                vk::BufferUsageFlags::TRANSFORM_FEEDBACK_COUNTER_BUFFER_EXT,
                "TRANSFORM_FEEDBACK_COUNTER_BUFFER_EXT",
            )?;
            check_args(*offset, 4, buffer.size())?;
        }
        Ok(())
    }

    fn track_counters(&mut self, counters: &[Option<FeedbackCounter<'_>>]) {
        for (buffer, _) in counters.iter().flatten() {
            self.track_buffer(buffer);
        }
    }
}

/// The counters' raw buffers, null where none is given, and offsets.
fn raw_counters(counters: &[Option<FeedbackCounter<'_>>]) -> (Vec<vk::Buffer>, Vec<u64>) {
    counters
        .iter()
        .map(|counter| {
            counter.map_or((vk::Buffer::null(), 0), |(buffer, offset)| {
                (buffer.raw(), offset)
            })
        })
        .unzip()
}

fn len_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}
