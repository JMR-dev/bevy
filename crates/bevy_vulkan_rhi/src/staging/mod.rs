//! A bounded staging ring for uploads, and recording copies out of it.

#[expect(unsafe_code, reason = "records copies out of the staging ring")]
mod commands;
mod ring;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits uploads")]
mod tests;

use alloc::sync::Arc;
use core::time::Duration;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use ash::vk;

use self::ring::Ring;
pub use self::ring::RingError;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandError, QueueTimeline};
use crate::error::VulkanError;
use crate::memory::{HostAccess, Lifetime, MemoryAllocator, MemoryUsage};

/// Why staging space couldn't be had.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StagingError {
    /// The request can never fit, or the ring is full.
    #[error(transparent)]
    Ring(#[from] RingError),
    /// The ring is full and nothing submitted on its timeline holds the
    /// space: slices are still held, or recorded in lists not yet submitted.
    #[error("the staging ring is full and none of it is in flight")]
    NothingInFlight,
    /// The GPU didn't finish enough work in time to free the space.
    #[error("no staging space freed within {0:?}")]
    Timeout(Duration),
}

/// Marks a range of the ring as in use while any clone of it is alive.
#[derive(Debug)]
pub struct StagingSegment(());

/// Bytes written to the staging ring. Recording a copy from it retains the
/// segment, so the space is reused only after that submission finishes.
#[derive(Clone, Debug)]
pub struct StagingSlice {
    buffer: Arc<Buffer>,
    offset: u64,
    size: u64,
    segment: Arc<StagingSegment>,
}

impl StagingSlice {
    /// The ring's buffer.
    pub fn buffer(&self) -> &Arc<Buffer> {
        &self.buffer
    }

    /// Where the bytes start in the buffer.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// How many bytes were written.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The token that keeps the space in use.
    pub fn segment(&self) -> &Arc<StagingSegment> {
        &self.segment
    }
}

/// A host-visible buffer handed out in order, for copies submitted on one
/// timeline. When full it waits for that timeline's submissions, up to a
/// timeout.
#[derive(Debug)]
pub struct StagingRing {
    buffer: Arc<Buffer>,
    ring: Mutex<Ring<Arc<StagingSegment>>>,
    timeline: Arc<QueueTimeline>,
}

impl StagingRing {
    /// A ring of `size` bytes for copies submitted on `timeline`.
    pub fn new(
        allocator: &Arc<MemoryAllocator>,
        timeline: &Arc<QueueTimeline>,
        size: u64,
    ) -> Result<Self, VulkanError> {
        let refusal = CommandError::Invalid("the allocator and timeline are for different devices");
        allocator
            .device()
            .require_same(timeline.device(), refusal)?;
        let buffer = Buffer::new(
            allocator,
            &BufferDesc {
                name: "staging ring",
                size,
                usage: vk::BufferUsageFlags::TRANSFER_SRC,
                memory: MemoryUsage::Upload,
                lifetime: Lifetime::General,
                priority: None,
            },
        )?;
        Ok(Self {
            buffer,
            ring: Mutex::new(Ring::new(size)),
            timeline: timeline.clone(),
        })
    }

    /// Copies `data` into the ring at a multiple of `align`, waiting up to
    /// `timeout` for the GPU to free space when the ring is full. Other
    /// threads can write meanwhile, and may take the space first.
    pub fn write(
        &self,
        data: &[u8],
        align: u64,
        timeout: Duration,
    ) -> Result<StagingSlice, VulkanError> {
        // `None` is too far off to reach, so the write waits without limit.
        let deadline = Instant::now().checked_add(timeout);
        let mut expired = false;
        // The deadline bounds the passes, with one more try after it.
        loop {
            // Asked before trying: asked afterwards, it would miss space that
            // another thread's release freed in between.
            let in_flight = self.timeline.holds_resources();
            if let Some(slice) = self.try_write(data, align)? {
                return Ok(slice);
            }
            if !in_flight {
                return Err(StagingError::NothingInFlight.into());
            }
            if expired {
                return Err(StagingError::Timeout(timeout).into());
            }
            self.timeline.release_oldest(deadline)?;
            expired = deadline.is_some_and(|deadline| Instant::now() >= deadline);
        }
    }

    /// Copies `data` into the ring, or returns `None` when it is full.
    fn try_write(&self, data: &[u8], align: u64) -> Result<Option<StagingSlice>, VulkanError> {
        let size = data.len() as u64;
        let segment = Arc::new(StagingSegment(()));
        // Held through the copy, since only one mapping can exist at a time.
        let mut ring = self.lock_ring();
        ring.reclaim(|segment| Arc::strong_count(segment) == 1);
        let offset = match ring.allocate(size, align, segment.clone()) {
            Ok(offset) => offset,
            Err(RingError::Full) => return Ok(None),
            Err(error) => return Err(StagingError::from(error).into()),
        };
        let mut mapping = self.buffer.bound_memory()?.map(HostAccess::UnusedParts)?;
        mapping.write(offset, data)?;
        mapping.flush(offset, size)?;
        Ok(Some(StagingSlice {
            buffer: self.buffer.clone(),
            offset,
            size,
            segment,
        }))
    }

    /// Bytes not yet reclaimed, alignment and wrap padding included.
    pub fn in_use(&self) -> u64 {
        self.lock_ring().in_use()
    }

    fn lock_ring(&self) -> MutexGuard<'_, Ring<Arc<StagingSegment>>> {
        // The ring changes only by whole allocations and reclaims, so a
        // poisoned lock still holds consistent state.
        self.ring.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
