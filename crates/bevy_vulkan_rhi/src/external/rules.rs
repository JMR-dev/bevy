//! Checks for sharing memory, semaphores and fences through external
//! handles, and for importing host memory. No Vulkan calls.

use ash::vk;
use thiserror::Error;

/// A refused external handle operation.
#[derive(Debug, Error)]
pub enum ExternalError {
    /// The handle type or operation isn't supported.
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
    /// The call needs an extension that isn't enabled.
    #[error("this needs {0}")]
    NeedsExtension(&'static str),
    /// Host memory must start and end on this alignment.
    #[error("host memory must be aligned to {alignment} bytes, size included")]
    Misaligned {
        /// `minImportedHostPointerAlignment`.
        alignment: u64,
    },
}

/// Whether a handle is made or taken in.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Direction {
    Export,
    Import,
}

/// What the device supports for one handle type, read from the memory,
/// semaphore or fence properties.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExternalSupport {
    pub(crate) compatible: u32,
    pub(crate) exportable: bool,
    pub(crate) importable: bool,
}

impl ExternalSupport {
    pub(crate) fn from_memory(properties: &vk::ExternalMemoryProperties) -> Self {
        let features = properties.external_memory_features;
        Self {
            compatible: properties.compatible_handle_types.as_raw(),
            exportable: features.contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE),
            importable: features.contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE),
        }
    }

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

/// Checks that `handle` is one handle type the device can `direction`.
pub(crate) fn check_support(
    support: &ExternalSupport,
    handle: u32,
    direction: Direction,
) -> Result<(), ExternalError> {
    let (allowed, what) = match direction {
        Direction::Export => (support.exportable, "export"),
        Direction::Import => (support.importable, "import"),
    };
    check_one(handle)?;
    let checks = [
        (support.compatible & handle == handle, "handle type"),
        (allowed, what),
    ];
    match checks.into_iter().find(|(fits, _)| !fits) {
        Some((_, what)) => Err(ExternalError::Unsupported(what)),
        None => Ok(()),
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

/// Checks that `handle` names exactly one handle type, as support queries
/// and imports require.
pub(crate) fn check_one(handle: u32) -> Result<(), ExternalError> {
    if handle.is_power_of_two() {
        Ok(())
    } else {
        Err(ExternalError::Unsupported("one handle type"))
    }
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

/// Checks a host allocation at `address` of `size` bytes can be imported.
pub(crate) fn check_host_import(
    address: usize,
    size: u64,
    alignment: u64,
) -> Result<(), ExternalError> {
    let aligned = |value: u64| alignment != 0 && value.is_multiple_of(alignment);
    if size > 0 && aligned(address as u64) && aligned(size) {
        Ok(())
    } else {
        Err(ExternalError::Misaligned { alignment })
    }
}
