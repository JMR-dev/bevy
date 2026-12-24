//! Checks that only sharing through file descriptors needs. No Vulkan calls.

use ash::vk;

use super::rules::{check_one, check_support, Direction, ExternalError, ExternalSupport};

impl ExternalSupport {
    pub(crate) fn from_semaphore(properties: &vk::ExternalSemaphoreProperties<'_>) -> Self {
        let features = properties.external_semaphore_features;
        Self {
            compatible: properties.compatible_handle_types.as_raw(),
            exportable: features.contains(vk::ExternalSemaphoreFeatureFlags::EXPORTABLE),
            importable: features.contains(vk::ExternalSemaphoreFeatureFlags::IMPORTABLE),
        }
    }

    pub(crate) fn from_fence(properties: &vk::ExternalFenceProperties<'_>) -> Self {
        let features = properties.external_fence_features;
        Self {
            compatible: properties.compatible_handle_types.as_raw(),
            exportable: features.contains(vk::ExternalFenceFeatureFlags::EXPORTABLE),
            importable: features.contains(vk::ExternalFenceFeatureFlags::IMPORTABLE),
        }
    }
}

/// Checks that the device can export `handle`, one of the `together`
/// types an object is to be exportable as, and that it goes with the rest.
pub(crate) fn check_export(
    support: &ExternalSupport,
    handle: u32,
    together: u32,
) -> Result<(), ExternalError> {
    check_support(support, handle, Direction::Export)?;
    if support.compatible & together == together {
        Ok(())
    } else {
        Err(ExternalError::Unsupported("handle types together"))
    }
}

/// How an imported semaphore or fence payload behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Payload {
    /// The object's whole state, shared.
    Opaque,
    /// One signal, copied; `-1` stands for one already signaled.
    SyncFd,
}

/// Checks that `handle` is one of the types an object was `made` to export.
pub(crate) fn check_exportable(made: u32, handle: u32) -> Result<(), ExternalError> {
    check_one(handle)?;
    if made & handle == handle {
        Ok(())
    } else {
        Err(ExternalError::Unsupported(
            "a handle type the object was made to export",
        ))
    }
}

/// Checks an import of `payload`, `temporary` or permanent, possibly the
/// already-`signaled` stand-in.
pub(crate) fn check_payload_import(
    payload: Payload,
    temporary: bool,
    signaled: bool,
) -> Result<(), ExternalError> {
    match payload {
        Payload::SyncFd if !temporary => {
            Err(ExternalError::Unsupported("a permanent sync fd import"))
        }
        Payload::Opaque if signaled => Err(ExternalError::Unsupported(
            "a signaled payload for an opaque fd",
        )),
        Payload::SyncFd | Payload::Opaque => Ok(()),
    }
}

/// Checks that imported memory of `available` bytes holds the `needed` ones.
pub(crate) fn check_import_size(available: u64, needed: u64) -> Result<(), ExternalError> {
    if available >= needed {
        Ok(())
    } else {
        Err(ExternalError::Unsupported(
            "imported memory smaller than the resource needs",
        ))
    }
}
