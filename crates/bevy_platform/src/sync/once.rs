//! Provides `Once`, `OnceState`, `OnceLock`

pub use implementation::{Once, OnceLock, OnceState};

#[cfg(feature = "std")]
use std::sync as implementation;

#[cfg(not(feature = "std"))]
mod implementation {
    use crate::sync::atomic::{AtomicBool, Ordering};
    use core::{
        fmt,
        panic::{RefUnwindSafe, UnwindSafe},
    };

    /// Fallback implementation of `OnceLock` from the standard library.
    pub struct OnceLock<T> {
        inner: spin::Once<T>,
        /// Locked while a value is computed. `spin::Once` can't do this, since a panic in its
        /// closure would poison it for good.
        initializing: spin::Mutex<()>,
    }

    impl<T> OnceLock<T> {
        /// Creates a new empty cell.
        ///
        /// See the standard library for further details.
        #[must_use]
        pub const fn new() -> Self {
            Self {
                inner: spin::Once::new(),
                initializing: spin::Mutex::new(()),
            }
        }

        /// Gets the reference to the underlying value.
        ///
        /// See the standard library for further details.
        pub fn get(&self) -> Option<&T> {
            self.inner.get()
        }

        /// Gets the mutable reference to the underlying value.
        ///
        /// See the standard library for further details.
        pub fn get_mut(&mut self) -> Option<&mut T> {
            self.inner.get_mut()
        }

        /// Sets the contents of this cell to `value`.
        ///
        /// See the standard library for further details.
        pub fn set(&self, value: T) -> Result<(), T> {
            let mut value = Some(value);

            self.get_or_init(|| value.take().unwrap());

            match value {
                Some(value) => Err(value),
                None => Ok(()),
            }
        }

        /// Gets the contents of the cell, initializing it with `f` if the cell
        /// was empty. If `f` panics, the cell stays empty.
        ///
        /// See the standard library for further details.
        pub fn get_or_init<F>(&self, f: F) -> &T
        where
            F: FnOnce() -> T,
        {
            // A panic in `f` drops the guard, so that the next caller can try again.
            let _guard = self.get().is_none().then(|| self.initializing.lock());

            // Asks again, since another thread may have been here before the lock was free.
            self.get().unwrap_or_else(|| {
                let value = f();
                self.inner.call_once(|| value)
            })
        }

        /// Consumes the `OnceLock`, returning the wrapped value. Returns
        /// `None` if the cell was empty.
        ///
        /// See the standard library for further details.
        pub fn into_inner(mut self) -> Option<T> {
            self.take()
        }

        /// Takes the value out of this `OnceLock`, moving it back to an uninitialized state.
        ///
        /// See the standard library for further details.
        pub fn take(&mut self) -> Option<T> {
            if self.inner.is_completed() {
                let mut inner = spin::Once::new();

                core::mem::swap(&mut self.inner, &mut inner);

                inner.try_into_inner()
            } else {
                None
            }
        }
    }

    impl<T: RefUnwindSafe + UnwindSafe> RefUnwindSafe for OnceLock<T> {}
    impl<T: UnwindSafe> UnwindSafe for OnceLock<T> {}

    impl<T> Default for OnceLock<T> {
        fn default() -> OnceLock<T> {
            OnceLock::new()
        }
    }

    impl<T: fmt::Debug> fmt::Debug for OnceLock<T> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            let mut d = f.debug_tuple("OnceLock");
            match self.get() {
                Some(v) => d.field(v),
                None => d.field(&format_args!("<uninit>")),
            };
            d.finish()
        }
    }

    impl<T: Clone> Clone for OnceLock<T> {
        fn clone(&self) -> OnceLock<T> {
            let cell = Self::new();
            if let Some(value) = self.get() {
                cell.set(value.clone()).ok().unwrap();
            }
            cell
        }
    }

    impl<T> From<T> for OnceLock<T> {
        fn from(value: T) -> Self {
            let cell = Self::new();
            cell.set(value).map(move |_| cell).ok().unwrap()
        }
    }

    impl<T: PartialEq> PartialEq for OnceLock<T> {
        fn eq(&self, other: &OnceLock<T>) -> bool {
            self.get() == other.get()
        }
    }

    impl<T: Eq> Eq for OnceLock<T> {}

    /// Fallback implementation of `Once` from the standard library.
    pub struct Once {
        inner: OnceLock<()>,
        /// Whether a closure ran before. While `inner` is empty, this means that it panicked. Only
        /// used by the thread that initializes `inner`.
        poisoned: AtomicBool,
    }

    impl Once {
        /// Creates a new `Once` value.
        ///
        /// See the standard library for further details.
        #[expect(clippy::new_without_default, reason = "matching std::sync::Once")]
        pub const fn new() -> Self {
            Self {
                inner: OnceLock::new(),
                poisoned: AtomicBool::new(false),
            }
        }

        /// Performs an initialization routine once and only once. The given closure
        /// will be executed if this is the first time `call_once` has been called,
        /// and otherwise the routine will *not* be invoked.
        ///
        /// # Panics
        ///
        /// Panics if the closure of an earlier call did, unless [`call_once_force`] succeeded since.
        ///
        /// [`call_once_force`]: Once::call_once_force
        ///
        /// See the standard library for further details.
        pub fn call_once<F: FnOnce()>(&self, f: F) {
            self.call_once_force(|state| {
                assert!(
                    !state.is_poisoned(),
                    "Once instance has previously been poisoned"
                );
                f();
            });
        }

        /// Performs the same function as [`call_once()`] except ignores poisoning.
        ///
        /// See the standard library for further details.
        pub fn call_once_force<F: FnOnce(&OnceState)>(&self, f: F) {
            self.inner.get_or_init(|| {
                // Set before `f` runs, since nothing here would after a panic. If `f` returns,
                // nobody asks again.
                let poisoned = self.poisoned.swap(true, Ordering::Relaxed);
                f(&OnceState { poisoned });
            });
        }

        /// Returns `true` if some [`call_once()`] call has completed
        /// successfully. Specifically, `is_completed` will return false in
        /// the following situations:
        ///   * [`call_once()`] was not called at all,
        ///   * [`call_once()`] was called, but has not yet completed,
        ///   * the [`Once`] instance is poisoned
        ///
        /// See the standard library for further details.
        pub fn is_completed(&self) -> bool {
            self.inner.get().is_some()
        }
    }

    impl RefUnwindSafe for Once {}
    impl UnwindSafe for Once {}

    impl fmt::Debug for Once {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("Once").finish_non_exhaustive()
        }
    }

    /// Fallback implementation of `OnceState` from the standard library.
    pub struct OnceState {
        poisoned: bool,
    }

    impl OnceState {
        /// Returns `true` if the associated [`Once`] was poisoned prior to the
        /// invocation of the closure passed to [`Once::call_once_force()`].
        ///
        /// See the standard library for further details.
        pub fn is_poisoned(&self) -> bool {
            self.poisoned
        }
    }

    impl fmt::Debug for OnceState {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("OnceState")
                .field("poisoned", &self.is_poisoned())
                .finish()
        }
    }
}
