//! Recording query resets, scopes, timestamps and result copies.
//!
//! These are `unsafe` for the same reason events are: a query's state spans
//! lists. Within one list the recorder checks ranges, rendering scope and
//! begin and end pairing; across lists the caller keeps Vulkan's rules.

use alloc::sync::Arc;

use ash::vk;

use super::queue_rules::{BARRIERS, OPTICAL_FLOW, QUERIES, SHADERS};
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::buffer::Buffer;
use crate::error::VulkanError;
use crate::query::{check_range, query_features, QueryError, QueryId, QueryKind, QueryPool};

impl CommandRecorder<'_> {
    /// Resets `count` queries from `first`, none of them active, outside
    /// rendering and video coding.
    ///
    /// # Safety
    /// No other pending or recording list may use the queries.
    pub unsafe fn reset_queries(
        &mut self,
        pool: &Arc<QueryPool>,
        first: u32,
        count: u32,
    ) -> Result<(), VulkanError> {
        self.require_queue(QUERIES | OPTICAL_FLOW)?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("query resets").into());
        }
        if self.video.is_active() {
            return Err(CommandError::Invalid("queries reset outside video coding").into());
        }
        self.require_own_pool(pool)?;
        check_range(first, count, pool.size())?;
        if self.queries.any_in(pool.raw(), first, count) {
            return Err(QueryError::Invalid("a query being reset is still active").into());
        }
        // SAFETY: the range is in the pool and inactive, rendering isn't
        // active, and the caller vouches no other list uses the queries.
        unsafe {
            self.device()
                .cmd_reset_query_pool(self.raw(), pool.raw(), first, count);
        }
        self.retain(pool.clone());
        Ok(())
    }

    /// Begins occlusion, pipeline statistics, mesh primitive or encode
    /// feedback query `query`. `precise` counts samples exactly rather
    /// than reporting only zero or not. Encode feedback queries begin in
    /// a scope coding their profile, with a session made without inline
    /// queries; the rest outside video coding. Multiview rendering uses a
    /// query for each view, from `query`, and the pool must have them all.
    ///
    /// # Safety
    /// The query was reset since its last use, and no other list uses it
    /// until this list's submission finishes. In multiview rendering, so
    /// were the queries after it, one for each further view, and this list
    /// uses them for nothing else.
    pub unsafe fn begin_query(
        &mut self,
        pool: &Arc<QueryPool>,
        query: u32,
        precise: bool,
    ) -> Result<(), VulkanError> {
        let flags = scope_flags(pool, precise)?;
        self.check_video_query(pool.kind())?;
        self.require_query_queue(pool.kind())?;
        self.require_own_pool(pool)?;
        check_range(query, self.queries_used(), pool.size())?;
        let id = QueryId {
            pool: pool.raw(),
            query,
            stream: 0,
        };
        self.queries.begin(
            id,
            self.queries_used(),
            pool.kind().raw(),
            self.rendering_scope(),
        )?;
        // SAFETY: the query is in the pool and not active in this list; the
        // caller vouches for its state across lists.
        unsafe {
            self.device()
                .cmd_begin_query(self.raw(), pool.raw(), query, flags);
        }
        self.retain(pool.clone());
        Ok(())
    }

    /// Ends query `query`, begun in this list in the same rendering
    /// instance, or outside rendering when it began there.
    ///
    /// # Safety
    /// As for [`Self::begin_query`].
    pub unsafe fn end_query(
        &mut self,
        pool: &Arc<QueryPool>,
        query: u32,
    ) -> Result<(), VulkanError> {
        let id = QueryId {
            pool: pool.raw(),
            query,
            stream: 0,
        };
        self.queries.end(id, self.rendering_scope())?;
        // SAFETY: the query is active in this list, in this scope.
        unsafe { self.device().cmd_end_query(self.raw(), pool.raw(), query) };
        Ok(())
    }

    /// Writes the device clock to timestamp query `query` once every
    /// command before it has finished `stage`. Multiview rendering uses a
    /// query for each view, as in [`Self::begin_query`].
    ///
    /// # Safety
    /// As for [`Self::begin_query`].
    pub unsafe fn write_timestamp(
        &mut self,
        pool: &Arc<QueryPool>,
        query: u32,
        stage: vk::PipelineStageFlags2,
    ) -> Result<(), VulkanError> {
        self.require_queue(BARRIERS)?;
        if pool.kind() != QueryKind::Timestamp {
            return Err(QueryError::Invalid("timestamps are written to timestamp pools").into());
        }
        if self.pool_timestamps().is_none() {
            return Err(QueryError::NoTimestamps.into());
        }
        if stage.as_raw().count_ones() != 1 {
            return Err(QueryError::Invalid("a timestamp names exactly one stage").into());
        }
        self.require_pipeline_stages(stage)?;
        self.require_own_pool(pool)?;
        check_range(query, self.queries_used(), pool.size())?;
        // SAFETY: the family has timestamps, the query is in the pool and
        // the caller vouches for its state across lists.
        unsafe {
            self.device()
                .cmd_write_timestamp2(self.raw(), stage, pool.raw(), query);
        }
        self.retain(pool.clone());
        Ok(())
    }

    /// Copies `count` queries from `first`, none of them active, into
    /// `buffer` at `offset`, laid out as [`QueryPool::results`] reads them:
    /// each query's 64-bit values, then its availability. With `wait`, the copy waits for every result.
    /// Recorded outside rendering and video coding. Refuses video queries,
    /// which report a status in place of availability: read those with
    /// [`QueryPool::results`].
    ///
    /// # Safety
    /// Barriers order the copy, a transfer write, against other accesses
    /// to the range, and the queries were reset before they were used.
    pub unsafe fn copy_query_results(
        &mut self,
        pool: &Arc<QueryPool>,
        (first, count): (u32, u32),
        (buffer, offset): (&Arc<Buffer>, vk::DeviceSize),
        wait: bool,
    ) -> Result<(), VulkanError> {
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("query result copies").into());
        }
        if self.video.is_active() {
            return Err(
                CommandError::Invalid("query results are copied outside video coding").into(),
            );
        }
        self.require_queue(SHADERS)?;
        if pool.kind().reports_status() {
            return Err(QueryError::Invalid("statuses are read on the host, not copied").into());
        }
        self.require_own_pool(pool)?;
        check_range(first, count, pool.size())?;
        if self.queries.any_in(pool.raw(), first, count) {
            return Err(QueryError::Invalid("a query being copied is still active").into());
        }
        self.require_usage(
            buffer,
            vk::BufferUsageFlags::TRANSFER_DST,
            "query result copies",
        )?;
        let stride = ((pool.kind().values() + 1) * size_of::<u64>()) as vk::DeviceSize;
        check_destination(buffer, offset, stride * vk::DeviceSize::from(count))?;
        let mut flags = vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY;
        if wait {
            flags |= vk::QueryResultFlags::WAIT;
        }
        // SAFETY: the range is in both the pool and the buffer, the buffer
        // takes transfer writes, and the caller orders the write.
        unsafe {
            self.device().cmd_copy_query_pool_results(
                self.raw(),
                pool.raw(),
                first,
                count,
                buffer.raw(),
                offset,
                stride,
                flags,
            );
        }
        self.track_buffer(buffer);
        self.retain(pool.clone());
        Ok(())
    }

    /// How many queries one that begins or is written here uses: one for
    /// each view in multiview rendering.
    pub(super) fn queries_used(&self) -> u32 {
        self.rendered_views().max(1)
    }

    pub(super) fn rendering_scope(&self) -> Option<u32> {
        self.rendering.map(|_| self.rendering_count)
    }
}

/// The begin flags for a query in `pool`, refusing kinds that don't begin.
fn scope_flags(pool: &QueryPool, precise: bool) -> Result<vk::QueryControlFlags, QueryError> {
    match pool.kind() {
        QueryKind::Occlusion if precise => {
            if !query_features(pool.device()).precise_occlusion {
                return Err(QueryError::FeatureNotEnabled("occlusionQueryPrecise"));
            }
            Ok(vk::QueryControlFlags::PRECISE)
        }
        QueryKind::Occlusion
        | QueryKind::PipelineStatistics(_)
        | QueryKind::MeshPrimitivesGenerated
        | QueryKind::VideoEncodeFeedback { .. }
        | QueryKind::ResultStatusOnly { .. }
            if !precise =>
        {
            Ok(vk::QueryControlFlags::empty())
        }
        QueryKind::PipelineStatistics(_)
        | QueryKind::MeshPrimitivesGenerated
        | QueryKind::VideoEncodeFeedback { .. }
        | QueryKind::ResultStatusOnly { .. } => {
            Err(QueryError::Invalid("only occlusion queries are precise"))
        }
        _ => Err(QueryError::Invalid(
            "only occlusion, pipeline statistics, mesh primitive and video queries begin here; stream queries begin with begin_stream_query",
        )),
    }
}

/// Checks `size` bytes at `offset` fit in `buffer`, 8-byte aligned.
fn check_destination(
    buffer: &Buffer,
    offset: vk::DeviceSize,
    size: vk::DeviceSize,
) -> Result<(), QueryError> {
    if !offset.is_multiple_of(8) {
        return Err(QueryError::Invalid(
            "64-bit results are copied to 8-byte aligned offsets",
        ));
    }
    match offset.checked_add(size) {
        Some(end) if end <= buffer.size() => Ok(()),
        _ => Err(QueryError::Invalid("the results run past the buffer's end")),
    }
}
