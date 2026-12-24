//! File descriptors handed out by exports and taken by imports.

use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};

use super::rules::ExternalError;

/// An exported handle, or what a sync fd export gives for a signal that has
/// already happened.
#[derive(Debug)]
pub enum ExternalFd {
    /// A file descriptor this side owns until an import takes it.
    Owned(OwnedFd),
    /// A sync fd of `-1`: the signal already happened. Imports accept it
    /// for sync fds only.
    Signaled,
}

impl ExternalFd {
    /// Takes ownership of `raw`, which an export just returned.
    ///
    /// # Safety
    /// `raw` is `-1` or an open descriptor nothing else owns.
    pub(crate) unsafe fn from_exported(raw: RawFd) -> Self {
        if raw == -1 {
            Self::Signaled
        } else {
            // SAFETY: the caller hands over sole ownership of an open fd.
            Self::Owned(unsafe { OwnedFd::from_raw_fd(raw) })
        }
    }

    /// The descriptor to pass to an import.
    pub(crate) fn raw(&self) -> RawFd {
        match self {
            Self::Owned(fd) => fd.as_raw_fd(),
            Self::Signaled => -1,
        }
    }

    pub(crate) fn is_signaled(&self) -> bool {
        matches!(self, Self::Signaled)
    }

    /// Gives up the descriptor after a successful import, which took it.
    /// A failed import leaves it owned here, so dropping closes it.
    pub(crate) fn hand_over(self) {
        if let Self::Owned(fd) = self {
            // The returned descriptor now belongs to the Vulkan object.
            let _taken: RawFd = fd.into_raw_fd();
        }
    }

    /// The owned descriptor, refusing the signaled stand-in.
    pub fn into_owned(self) -> Result<OwnedFd, ExternalError> {
        match self {
            Self::Owned(fd) => Ok(fd),
            Self::Signaled => Err(ExternalError::Unsupported("a signaled payload as a file")),
        }
    }
}

/// Each single-bit flag set in `flags`.
pub(crate) fn each_bit(flags: u32) -> impl Iterator<Item = u32> {
    (0..u32::BITS)
        .map(|bit| 1_u32 << bit)
        .filter(move |bit| flags & bit != 0)
}
