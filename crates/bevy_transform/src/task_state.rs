//! What the tasks of the transform propagation share, for one thread or for several.
//!
//! If the feature `multi_threaded` of `bevy_tasks` is on, a [`TaskRunner`](bevy_tasks::TaskRunner)
//! has to be `Sync`, whatever the features of this crate are. Otherwise the plain types are faster.

use alloc::vec::Vec;
use core::cell::{Cell, RefCell, RefMut};
#[cfg(feature = "std")]
use core::sync::atomic::{self, Ordering};

bevy_tasks::cfg::multi_threaded! {
    if {
        pub use {bevy_utils::Parallel as ThreadLocals, AtomicChunk as Chunk};
    } else {
        // The alias is always off on the web, where a runner has to be `Sync` too if the feature
        // is on. Without threads, WebAssembly gets the plain instructions for atomics as well.
        #[cfg(all(target_family = "wasm", feature = "std"))]
        pub use {bevy_utils::Parallel as ThreadLocals, AtomicChunk as Chunk};
        #[cfg(not(all(target_family = "wasm", feature = "std")))]
        pub use {core::cell::RefCell as ThreadLocals, PlainChunk as Chunk};
    }
}

pub type PlainChunk = Cell<u64>;

/// The largest unsigned number that the target can change atomically.
#[cfg(feature = "std")]
pub type AtomicChunk = cfg_select! {
    target_has_atomic = "64" => atomic::AtomicU64,
    target_has_atomic = "32" => atomic::AtomicU32,
    target_has_atomic = "16" => atomic::AtomicU16,
    target_has_atomic = "8" => atomic::AtomicU8,
};

/// Bits that tasks set through a shared reference.
pub trait SharedBits {
    /// The number that holds the bits.
    type Bits;

    fn bits(&self) -> Self::Bits;

    /// Sets the bits of the mask, and returns all bits as they were before.
    fn set_bits(&self, mask: Self::Bits) -> Self::Bits;
}

impl SharedBits for PlainChunk {
    type Bits = u64;

    #[inline(always)]
    fn bits(&self) -> u64 {
        self.get()
    }

    #[inline(always)]
    fn set_bits(&self, mask: u64) -> u64 {
        self.replace(self.get() | mask)
    }
}

#[cfg(feature = "std")]
impl SharedBits for AtomicChunk {
    type Bits = cfg_select! {
        target_has_atomic = "64" => u64,
        target_has_atomic = "32" => u32,
        target_has_atomic = "16" => u16,
        target_has_atomic = "8" => u8,
    };

    #[inline(always)]
    fn bits(&self) -> Self::Bits {
        self.load(Ordering::Relaxed)
    }

    #[inline(always)]
    fn set_bits(&self, mask: Self::Bits) -> Self::Bits {
        self.fetch_or(mask, Ordering::Relaxed)
    }
}

/// A list for each thread that uses it.
pub trait ListPerThread<T: 'static> {
    /// The list of the current thread.
    fn current_mut(&self) -> RefMut<'_, Vec<T>>;

    /// Empties the lists of all threads, and keeps their memory.
    fn drain_all(&mut self) -> impl Iterator<Item = T>;
}

impl<T: 'static> ListPerThread<T> for RefCell<Vec<T>> {
    fn current_mut(&self) -> RefMut<'_, Vec<T>> {
        self.borrow_mut()
    }

    fn drain_all(&mut self) -> impl Iterator<Item = T> {
        self.get_mut().drain(..)
    }
}

#[cfg(feature = "std")]
impl<T: Send + 'static> ListPerThread<T> for bevy_utils::Parallel<Vec<T>> {
    fn current_mut(&self) -> RefMut<'_, Vec<T>> {
        self.borrow_local_mut()
    }

    fn drain_all(&mut self) -> impl Iterator<Item = T> {
        self.iter_mut().flat_map(|list| list.drain(..))
    }
}
