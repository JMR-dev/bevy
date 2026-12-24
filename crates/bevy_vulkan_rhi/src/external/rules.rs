//! Checks for external handles and for importing host memory. No Vulkan
//! calls.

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

/// Checks that `handle` names exactly one handle type, as support queries
/// and imports require.
pub(crate) fn check_one(handle: u32) -> Result<(), ExternalError> {
    if handle.is_power_of_two() {
        Ok(())
    } else {
        Err(ExternalError::Unsupported("one handle type"))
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
