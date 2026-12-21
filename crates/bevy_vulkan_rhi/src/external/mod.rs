//! Sharing memory, semaphores and fences with other APIs and processes
//! through file descriptors and dma-bufs, and importing host memory.

#[cfg(unix)]
mod buffer;
#[cfg(unix)]
mod fd;
#[cfg(unix)]
mod fence;
#[cfg(unix)]
mod image;
#[cfg(unix)]
mod memory_fd;
mod rules;
#[cfg(unix)]
mod semaphore;
mod support;

#[cfg(all(test, unix))]
mod dma_buf_tests;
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
#[cfg(unix)]
pub use self::image::ExportedImage;
pub use self::rules::ExternalError;
pub(crate) use self::rules::{check_one, check_support, Direction, ExternalSupport};
#[cfg(unix)]
pub use self::semaphore::ExternalSemaphore;
pub(crate) use self::support::needs_extension_for;
