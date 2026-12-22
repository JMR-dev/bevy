//! A deferred operation, joined on scoped threads so that what the
//! deferred command points to outlives its work.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::rules::{creation_outcome, is_finished, join_step, join_threads, Creation, JoinStep};
use super::DeferredError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// One deferred operation; a command takes it in place of running at once.
#[derive(Debug)]
pub struct DeferredOperation {
    raw: vk::DeferredOperationKHR,
    device: Arc<DeviceShared>,
}

impl DeferredOperation {
    /// A new operation on `device`.
    pub fn new(device: &Arc<DeviceShared>) -> Result<Self, VulkanError> {
        let fns = functions(device)?;
        // SAFETY: the extension is enabled on this device.
        let raw = unsafe { fns.create_deferred_operation(None) }
            .during("vkCreateDeferredOperationKHR")?;
        Ok(Self {
            raw,
            device: device.clone(),
        })
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::DeferredOperationKHR {
        self.raw
    }

    /// How many threads can usefully join now; zero once no work is left.
    pub fn max_concurrency(&self) -> Result<u32, VulkanError> {
        let fns = functions(&self.device)?;
        // SAFETY: the operation belongs to this device.
        Ok(unsafe { fns.get_deferred_operation_max_concurrency(self.raw) })
    }

    /// Completes a deferrable command's `result`: when the command was
    /// deferred, joins its work on up to `threads` threads, the calling
    /// one included, and reports how the work ended.
    ///
    /// Call this while everything the command's parameters point to is
    /// alive: it returns only once the work is complete.
    pub(crate) fn complete<T>(
        &self,
        result: Result<T, (T, vk::Result)>,
        threads: usize,
    ) -> Result<T, (T, vk::Result)> {
        let (value, code) = match result {
            Ok(value) => return Ok(value),
            Err(failure) => failure,
        };
        match creation_outcome(code) {
            Creation::Complete => Ok(value),
            Creation::Failed(code) => Err((value, code)),
            Creation::Deferred => match self.join_all(threads) {
                Ok(()) => Ok(value),
                Err(code) => Err((value, code)),
            },
        }
    }

    /// Joins on up to `threads` threads until the work is complete, then
    /// reads its result.
    fn join_all(&self, threads: usize) -> Result<(), vk::Result> {
        let fns = functions(&self.device).map_err(|_| vk::Result::ERROR_EXTENSION_NOT_PRESENT)?;
        // SAFETY: the operation belongs to this device.
        let concurrency = unsafe { fns.get_deferred_operation_max_concurrency(self.raw) };
        let count = join_threads(concurrency, threads);
        std::thread::scope(|scope| {
            let helpers: Vec<_> = (1..count)
                .filter_map(|_| spawn_helper(scope, || self.join_until_done(fns)))
                .collect();
            if count > 0 {
                self.join_until_done(fns);
            }
            for helper in helpers {
                if helper.join().is_err() {
                    tracing::error!("a thread joining a deferred operation panicked");
                }
            }
        });
        // SAFETY: every join has returned, so the operation is complete.
        unsafe { fns.get_deferred_operation_result(self.raw) }
    }

    /// Joins on this thread until it has no more work. A failed join is
    /// logged and tried again while the operation is unfinished: its own
    /// result says how the work ended.
    fn join_until_done(&self, fns: &ash::khr::deferred_host_operations::Device) {
        // Unbounded by design: the command's parameters must outlive its
        // work, so this can't give up early. The driver ends it by
        // finishing; an idle thread only waits on the threads still
        // working, and work left by a failed join needs another to run.
        let mut warned = false;
        loop {
            // SAFETY: the operation belongs to this device and its command
            // was deferred, so joining it is allowed from any thread.
            match join_step(unsafe { fns.deferred_operation_join(self.raw) }) {
                JoinStep::Complete | JoinStep::ThreadDone => return,
                JoinStep::Idle => {}
                JoinStep::Failed(code) => {
                    if !warned {
                        tracing::warn!("joining a deferred operation failed, retrying: {code}");
                        warned = true;
                    }
                    // SAFETY: the operation belongs to this device.
                    if is_finished(unsafe { fns.get_deferred_operation_result(self.raw) }) {
                        return;
                    }
                }
            }
            std::thread::yield_now();
        }
    }
}

impl Drop for DeferredOperation {
    fn drop(&mut self) {
        let Ok(fns) = functions(&self.device) else {
            unreachable!("the operation was made through these functions");
        };
        // SAFETY: `complete` returns only once the work is complete, so
        // nothing uses the operation now.
        unsafe { fns.destroy_deferred_operation(self.raw, None) };
    }
}

/// Starts a helper thread, or logs why it couldn't; the calling thread
/// joins either way, so the work still completes.
fn spawn_helper<'scope, 'env, F>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    join: F,
) -> Option<std::thread::ScopedJoinHandle<'scope, ()>>
where
    F: FnOnce() + Send + 'scope,
{
    match std::thread::Builder::new()
        .name("vulkan deferred join".into())
        .spawn_scoped(scope, join)
    {
        Ok(handle) => Some(handle),
        Err(error) => {
            tracing::warn!("joining a deferred operation on fewer threads: {error}");
            None
        }
    }
}

/// The extension's functions, if it's enabled.
fn functions(
    device: &DeviceShared,
) -> Result<&ash::khr::deferred_host_operations::Device, DeferredError> {
    device
        .extension_fns
        .deferred_host_operations
        .as_ref()
        .ok_or(DeferredError::NotEnabled)
}
