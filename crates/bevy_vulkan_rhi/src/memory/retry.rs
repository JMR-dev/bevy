//! One retry after an out-of-memory failure, once finished work has
//! released what it held.

use ash::vk;

use super::MemoryError;
use crate::error::VulkanError;

/// Whether `error` reports exhausted device or host memory.
pub(super) fn is_out_of_memory(error: &VulkanError) -> bool {
    match error {
        VulkanError::Memory(MemoryError::Allocator(
            gpu_allocator::AllocationError::OutOfMemory,
        )) => true,
        VulkanError::Call { result, .. } => matches!(
            *result,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY | vk::Result::ERROR_OUT_OF_HOST_MEMORY
        ),
        _ => false,
    }
}

/// Runs `attempt`; when it runs out of memory, runs `release` and tries once
/// more, whatever that released: another thread may have freed memory since.
/// `release` returns `false` when the attempt can't be repeated.
pub(super) fn retry_after_release<T>(
    mut attempt: impl FnMut() -> Result<T, VulkanError>,
    release: impl FnOnce() -> bool,
) -> Result<T, VulkanError> {
    match attempt() {
        Err(error) if is_out_of_memory(&error) => {
            if release() {
                attempt()
            } else {
                Err(error)
            }
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use super::*;

    fn out_of_memory() -> VulkanError {
        VulkanError::Call {
            call: "vkAllocateMemory",
            result: vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        }
    }

    #[test]
    fn recognizes_out_of_memory_errors() {
        assert!(is_out_of_memory(&out_of_memory()));
        let allocator = MemoryError::Allocator(gpu_allocator::AllocationError::OutOfMemory);
        assert!(is_out_of_memory(&VulkanError::Memory(allocator)));
        let other = VulkanError::Call {
            call: "vkAllocateMemory",
            result: vk::Result::ERROR_DEVICE_LOST,
        };
        assert!(!is_out_of_memory(&other));
        assert!(!is_out_of_memory(&VulkanError::Memory(
            MemoryError::NotHostVisible
        )));
    }

    #[test]
    fn retries_once_after_a_release() {
        let attempts = Cell::new(0);
        let released = Cell::new(0);
        let result = retry_after_release(
            || {
                attempts.set(attempts.get() + 1);
                if attempts.get() == 1 {
                    Err(out_of_memory())
                } else {
                    Ok(7)
                }
            },
            || {
                released.set(attempts.get());
                true
            },
        );
        assert_eq!(result.unwrap(), 7);
        assert_eq!(attempts.get(), 2);
        assert_eq!(released.get(), 1, "released between the attempts");
    }

    #[test]
    fn gives_up_when_the_retry_fails() {
        let attempts = Cell::new(0);
        let result: Result<(), _> = retry_after_release(
            || {
                attempts.set(attempts.get() + 1);
                Err(out_of_memory())
            },
            || true,
        );
        assert!(is_out_of_memory(&result.unwrap_err()));
        assert_eq!(attempts.get(), 2);
    }

    #[test]
    fn an_attempt_that_cannot_be_repeated_is_not_retried() {
        let attempts = Cell::new(0);
        let result: Result<(), _> = retry_after_release(
            || {
                attempts.set(attempts.get() + 1);
                Err(out_of_memory())
            },
            || false,
        );
        assert!(is_out_of_memory(&result.unwrap_err()));
        assert_eq!(attempts.get(), 1);
    }

    #[test]
    fn other_errors_are_not_retried() {
        let released = Cell::new(false);
        let result: Result<(), _> = retry_after_release(
            || Err(VulkanError::Memory(MemoryError::NotHostVisible)),
            || {
                released.set(true);
                true
            },
        );
        assert!(result.is_err());
        assert!(!released.get());
    }
}
