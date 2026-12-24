//! Sharing memory, semaphores and fences with other APIs and processes
//! through file descriptors and dma-bufs, and importing host memory.

#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "imports memory into buffers and queries support"
)]
mod buffer;
#[cfg(unix)]
#[expect(unsafe_code, reason = "takes ownership of descriptors Vulkan exports")]
mod fd;
#[cfg(unix)]
#[expect(unsafe_code, reason = "creates, exports and imports fences")]
mod fence;
#[cfg(unix)]
#[expect(unsafe_code, reason = "imports dma-bufs as images")]
mod image;
#[cfg(unix)]
#[expect(unsafe_code, reason = "exports memory's file descriptors")]
mod memory_fd;
mod rules;
#[cfg(unix)]
#[expect(unsafe_code, reason = "creates, exports and imports semaphores")]
mod semaphore;
#[expect(unsafe_code, reason = "queries what memory a descriptor can import")]
mod support;

#[cfg(all(test, unix))]
#[expect(unsafe_code, reason = "imports dma-bufs and records copies of them")]
mod dma_buf_tests;
#[cfg(all(test, unix))]
#[expect(unsafe_code, reason = "imports memory and records copies of it")]
mod memory_tests;
#[cfg(test)]
mod rules_tests;
#[cfg(all(test, unix))]
#[expect(unsafe_code, reason = "submits work that shares semaphores and fences")]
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
