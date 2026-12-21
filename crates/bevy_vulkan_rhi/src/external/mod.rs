//! Sharing memory, semaphores and fences with other APIs and processes
//! through file descriptors and dma-bufs, and importing host memory.

#[cfg(unix)]
mod buffer;
#[cfg(unix)]
mod fd;
#[cfg(unix)]
mod fence;
mod rules;
#[cfg(unix)]
mod semaphore;

#[cfg(all(test, unix))]
mod memory_tests;
#[cfg(test)]
mod rules_tests;
#[cfg(all(test, unix))]
mod sync_tests;

#[cfg(unix)]
pub use self::buffer::{host_import_alignment, ExportedMemory};
#[cfg(unix)]
pub use self::fd::ExternalFd;
#[cfg(unix)]
pub use self::fence::ExternalFence;
pub use self::rules::ExternalError;
#[cfg(unix)]
pub use self::semaphore::ExternalSemaphore;
