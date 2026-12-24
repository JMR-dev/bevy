//! Ring allocation over a fixed-size buffer, free of Vulkan calls so it can be
//! unit tested.

use alloc::collections::VecDeque;

/// Why the ring can't place an allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RingError {
    /// The request is larger than the whole ring.
    #[error("{size} bytes don't fit in a {capacity}-byte staging ring")]
    TooLarge {
        /// Bytes requested.
        size: u64,
        /// The ring's size.
        capacity: u64,
    },
    /// Zero bytes were requested.
    #[error("staging allocations can't be empty")]
    Empty,
    /// An alignment of zero was requested.
    #[error("staging alignment can't be zero")]
    ZeroAlignment,
    /// Not enough space is free until older segments are reclaimed.
    #[error("the staging ring is full")]
    Full,
}

/// Places allocations one after another in a ring of `capacity` bytes, each
/// tagged so the owner can tell when it is free again. Positions grow without
/// wrapping; offsets are positions modulo the capacity.
#[derive(Debug)]
pub(crate) struct Ring<T> {
    capacity: u64,
    /// Where the next allocation may start.
    head: u64,
    /// Where the oldest live segment starts.
    tail: u64,
    /// Live segments, oldest first, by end position.
    segments: VecDeque<(u64, T)>,
}

impl<T> Ring<T> {
    pub(crate) fn new(capacity: u64) -> Self {
        Self {
            capacity,
            head: 0,
            tail: 0,
            segments: VecDeque::new(),
        }
    }

    /// Bytes held by live segments, padding included.
    pub(crate) fn in_use(&self) -> u64 {
        self.head - self.tail
    }

    /// Places `size` bytes at a multiple of `align`, which need not be a
    /// power of two, and returns their offset.
    pub(crate) fn allocate(&mut self, size: u64, align: u64, tag: T) -> Result<u64, RingError> {
        self.check(size, align)?;
        let used = self.head % self.capacity;
        // Starts over at offset 0, a multiple of any alignment, when no
        // multiple left in this lap has `size` bytes after it.
        let offset = used
            .checked_next_multiple_of(align)
            .filter(|offset| *offset <= self.capacity - size)
            .unwrap_or(self.capacity);
        let start = self.head - used + offset;
        let end = start + size;
        if end - self.tail > self.capacity {
            return Err(RingError::Full);
        }
        self.head = end;
        self.segments.push_back((end, tag));
        Ok(start % self.capacity)
    }

    /// Frees segments from the oldest on, stopping at the first that
    /// `is_free` says is still in use. Returns how many were freed.
    pub(crate) fn reclaim(&mut self, is_free: impl Fn(&T) -> bool) -> usize {
        let mut freed = 0;
        while let Some((end, _)) = self.segments.front().filter(|(_, tag)| is_free(tag)) {
            self.tail = *end;
            self.segments.pop_front();
            freed += 1;
        }
        if self.segments.is_empty() {
            self.head = 0;
            self.tail = 0;
        }
        freed
    }

    fn check(&self, size: u64, align: u64) -> Result<(), RingError> {
        if size == 0 {
            return Err(RingError::Empty);
        }
        if align == 0 {
            return Err(RingError::ZeroAlignment);
        }
        if size > self.capacity {
            return Err(RingError::TooLarge {
                size,
                capacity: self.capacity,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free(tag: &bool) -> bool {
        *tag
    }

    #[test]
    fn allocates_in_order_at_the_requested_alignment() {
        let mut ring = Ring::new(256);
        assert_eq!(ring.allocate(10, 4, false), Ok(0));
        assert_eq!(ring.allocate(10, 4, false), Ok(12));
        assert_eq!(ring.allocate(3, 3, false), Ok(24));
        assert_eq!(ring.allocate(1, 16, false), Ok(32));
        assert_eq!(ring.in_use(), 33);
    }

    #[test]
    fn rejects_requests_it_can_never_hold() {
        let mut ring: Ring<bool> = Ring::new(256);
        assert_eq!(
            ring.allocate(257, 4, false),
            Err(RingError::TooLarge {
                size: 257,
                capacity: 256
            })
        );
        assert_eq!(ring.allocate(0, 4, false), Err(RingError::Empty));
        assert_eq!(ring.allocate(4, 0, false), Err(RingError::ZeroAlignment));
    }

    #[test]
    fn places_any_alignment_only_at_the_start() {
        let mut ring = Ring::new(1000);
        assert_eq!(ring.allocate(100, u64::MAX, false), Ok(0));
        assert_eq!(ring.allocate(10, u64::MAX, false), Err(RingError::Full));
        assert_eq!(ring.allocate(10, u64::MAX - 1, false), Err(RingError::Full));
        assert_eq!(ring.allocate(50, 1, false), Ok(100));
        assert_eq!(ring.in_use(), 150);
    }

    #[test]
    fn is_full_until_segments_are_reclaimed() {
        let mut ring = Ring::new(100);
        assert_eq!(ring.allocate(60, 4, true), Ok(0));
        assert_eq!(ring.allocate(40, 4, true), Ok(60));
        assert_eq!(ring.allocate(4, 4, true), Err(RingError::Full));
        assert_eq!(ring.reclaim(free), 2);
        assert_eq!(ring.in_use(), 0);
        assert_eq!(ring.allocate(100, 4, true), Ok(0));
    }

    #[test]
    fn wraps_to_the_start_when_the_end_is_too_small() {
        let mut ring = Ring::new(100);
        assert_eq!(ring.allocate(70, 4, true), Ok(0));
        assert_eq!(ring.allocate(20, 4, false), Ok(72));
        assert_eq!(ring.reclaim(free), 1);
        // 8 bytes remain at the end, so this starts over at 0. Skipped bytes
        // and alignment padding count as used until their segment is reclaimed.
        assert_eq!(ring.allocate(30, 4, false), Ok(0));
        assert_eq!(ring.in_use(), 2 + 20 + 8 + 30);
        assert_eq!(ring.allocate(36, 4, false), Ok(32));
        assert_eq!(ring.in_use(), 98);
        assert_eq!(ring.allocate(3, 1, false), Err(RingError::Full));
    }

    #[test]
    fn reclaims_only_from_the_oldest_segment_onward() {
        let mut ring = Ring::new(100);
        ring.allocate(10, 1, false).unwrap();
        ring.allocate(10, 1, true).unwrap();
        assert_eq!(ring.reclaim(free), 0);
        assert_eq!(ring.in_use(), 20);
    }

    #[test]
    fn starts_over_once_everything_is_reclaimed() {
        let mut ring = Ring::new(100);
        ring.allocate(90, 1, true).unwrap();
        ring.reclaim(free);
        assert_eq!(ring.allocate(50, 1, true), Ok(0));
    }

    #[test]
    fn stays_consistent_over_many_laps() {
        let mut ring = Ring::new(1000);
        for lap in 0..500_u64 {
            let size = 1 + (lap * 37) % 300;
            let offset = ring.allocate(size, 4, true).or_else(|_| {
                ring.reclaim(free);
                ring.allocate(size, 4, true)
            });
            let offset = offset.unwrap();
            assert!(
                offset % 4 == 0 && offset + size <= 1000,
                "lap {lap}: {offset}+{size}"
            );
            assert!(ring.in_use() <= 1000);
        }
    }
}
