//! How much of the device's sparse address space its sparse resources take up.
//! No Vulkan calls.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};

use super::rules::within;
use super::SparseError;
use crate::device::DeviceShared;

/// The address space that sparse resources take up now.
#[derive(Debug, Default)]
pub(crate) struct SparseSpace {
    /// What all resources take up.
    all: AtomicU64,
    /// What those take up that must fit in the smaller, standard space.
    standard: AtomicU64,
}

/// How large the address space is. Both are the same unless
/// `extendedSparseAddressSpace` makes it larger for some usages.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpaceLimits {
    pub all: u64,
    pub standard: u64,
}

impl SparseSpace {
    /// Takes up `size` more bytes for `what`, unless that is over `limits`. The
    /// standard space only holds what isn't `extended`.
    fn add(
        &self,
        what: &'static str,
        size: u64,
        extended: bool,
        limits: SpaceLimits,
    ) -> Result<(), SparseError> {
        add_within(&self.all, what, size, limits.all)?;
        if !extended {
            add_within(&self.standard, what, size, limits.standard).inspect_err(|_| {
                self.all.fetch_sub(size, Ordering::Release);
            })?;
        }
        Ok(())
    }

    /// Gives back what [`Self::add`] took up.
    fn remove(&self, size: u64, extended: bool) {
        if !extended {
            self.standard.fetch_sub(size, Ordering::Release);
        }
        self.all.fetch_sub(size, Ordering::Release);
    }
}

/// Adds `size` to `used` unless the sum is over `limit`.
fn add_within(
    used: &AtomicU64,
    what: &'static str,
    size: u64,
    limit: u64,
) -> Result<(), SparseError> {
    let sum = |used: u64| used.saturating_add(size);
    let added = used.try_update(Ordering::Acquire, Ordering::Relaxed, |used| {
        (sum(used) <= limit).then_some(sum(used))
    });
    match added {
        Ok(_) => Ok(()),
        Err(used) => within(what, sum(used), limit),
    }
}

/// Address space one resource takes up, given back when this drops.
#[derive(Debug)]
pub(crate) struct ReservedSpace {
    what: &'static str,
    size: u64,
    extended: bool,
    limits: SpaceLimits,
    device: Arc<DeviceShared>,
}

impl ReservedSpace {
    /// Takes up `size` bytes of `device`'s address space for `what`, whose usage
    /// may be one of those with an `extended` space.
    pub(super) fn new(
        device: &Arc<DeviceShared>,
        what: &'static str,
        size: u64,
        (extended, limits): (bool, SpaceLimits),
    ) -> Result<Self, SparseError> {
        device.sparse_space.add(what, size, extended, limits)?;
        Ok(Self {
            what,
            size,
            extended,
            limits,
            device: device.clone(),
        })
    }

    /// Takes up more, for `size` bytes in all.
    pub(super) fn grow_to(&mut self, size: u64) -> Result<(), SparseError> {
        let more = size.saturating_sub(self.size);
        let space = &self.device.sparse_space;
        space.add(self.what, more, self.extended, self.limits)?;
        self.size += more;
        Ok(())
    }
}

impl Drop for ReservedSpace {
    fn drop(&mut self) {
        self.device.sparse_space.remove(self.size, self.extended);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resources_share_the_address_space() {
        let space = SparseSpace::default();
        let limits = SpaceLimits {
            all: 100,
            standard: 60,
        };
        let over = |end, size| {
            Err(SparseError::OutOfRange {
                what: "a buffer",
                end,
                size,
            })
        };
        let add = |size, extended| space.add("a buffer", size, extended, limits);
        assert_eq!(add(61, false), over(61, 60));
        assert_eq!(add(40, false), Ok(()));
        assert_eq!(add(21, false), over(61, 60));
        assert_eq!(add(20, false), Ok(()));
        assert_eq!(add(41, true), over(101, 100));
        assert_eq!(add(40, true), Ok(()));
        assert_eq!(add(1, true), over(101, 100));
        assert_eq!(add(u64::MAX, true), over(u64::MAX, 100));
        // What is given back can be taken again, and refusals took nothing.
        space.remove(40, true);
        space.remove(60, false);
        assert_eq!(add(60, false), Ok(()));
        assert_eq!(add(40, true), Ok(()));
    }
}
