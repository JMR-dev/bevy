//! A lock for calls on an object that some Vulkan commands need to
//! themselves.

use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Keeps the commands that need an object to themselves apart from every other
/// command that takes the object.
///
/// Hold a guard for one command only: a thread that takes a second one can
/// wait for itself.
#[derive(Default)]
pub(crate) struct CallLock(RwLock<()>);

impl CallLock {
    /// For a command that needs the object to itself: keeps all others out
    /// until the guard drops.
    pub(crate) fn exclusive(&self) -> RwLockWriteGuard<'_, ()> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// For any other command that takes the object: keeps out those that need
    /// it to themselves until the guard drops.
    pub(crate) fn shared(&self) -> RwLockReadGuard<'_, ()> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }
}
