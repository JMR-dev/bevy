//! Semaphores shared through file descriptors
//! (`VK_KHR_external_semaphore_fd`).

use alloc::sync::Arc;

use ash::vk;

use super::fd::{each_bit, ExternalFd};
use super::fd_rules::{check_export, check_exportable, check_payload_import, Payload};
use super::rules::{check_one, check_support, Direction, ExternalError, ExternalSupport};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A binary or timeline semaphore that can export or import its payload.
///
/// Work submitted with it must finish before it drops, as the submit
/// calls that take its handle require.
pub struct ExternalSemaphore {
    device: Arc<DeviceShared>,
    semaphore: vk::Semaphore,
    exportable: vk::ExternalSemaphoreHandleTypeFlags,
    timeline: bool,
}

impl ExternalSemaphore {
    /// A semaphore that can export the handle types in `exportable`, which
    /// the device must support together (none for one that only imports); a
    /// timeline semaphore starting at `timeline_initial` when it is set,
    /// otherwise a binary one.
    pub fn new(
        device: &Arc<DeviceShared>,
        exportable: vk::ExternalSemaphoreHandleTypeFlags,
        timeline_initial: Option<u64>,
    ) -> Result<Self, VulkanError> {
        let timeline = timeline_initial.is_some();
        for handle in each_bit(exportable.as_raw()) {
            let support = support(device, handle, timeline);
            check_export(&support, handle, exportable.as_raw())?;
        }
        let semaphore_type = if timeline {
            vk::SemaphoreType::TIMELINE
        } else {
            vk::SemaphoreType::BINARY
        };
        let mut type_info = vk::SemaphoreTypeCreateInfo::default()
            .semaphore_type(semaphore_type)
            .initial_value(timeline_initial.unwrap_or(0));
        let mut export = vk::ExportSemaphoreCreateInfo::default().handle_types(exportable);
        let mut info = vk::SemaphoreCreateInfo::default().push_next(&mut type_info);
        if !exportable.is_empty() {
            info = info.push_next(&mut export);
        }
        // SAFETY: the exported handle types were checked above.
        let semaphore =
            unsafe { device.raw().create_semaphore(&info, None) }.during("vkCreateSemaphore")?;
        Ok(Self {
            device: device.clone(),
            semaphore,
            exportable,
            timeline,
        })
    }

    /// The semaphore handle, to wait on or signal in submissions.
    pub fn raw(&self) -> vk::Semaphore {
        self.semaphore
    }

    /// Exports the payload as `handle`. A sync fd moves the signal out,
    /// leaving the semaphore unsignaled.
    ///
    /// # Safety
    /// - For a sync fd, the signal to export must be done, or submitted
    ///   along with every signal it depends on, and nothing else may wait on
    ///   it. Without one, the driver may block forever.
    /// - An imported payload can only be exported if the device can export
    ///   `handle` from the type it was imported as.
    pub unsafe fn export_fd(
        &self,
        handle: vk::ExternalSemaphoreHandleTypeFlags,
    ) -> Result<ExternalFd, VulkanError> {
        check_exportable(self.exportable.as_raw(), handle.as_raw())?;
        let info = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(self.semaphore)
            .handle_type(handle);
        // SAFETY: the semaphore was made to export `handle`, and the caller
        // vouches for its payload.
        let raw = unsafe { self.fns()?.get_semaphore_fd(&info) }.during("vkGetSemaphoreFdKHR")?;
        // SAFETY: the export just made this descriptor, or -1, for us alone.
        Ok(unsafe { ExternalFd::from_exported(raw) })
    }

    /// Replaces the payload with `fd`'s, until the next wait when
    /// `temporary`. Sync fds can only be imported temporarily.
    ///
    /// # Safety
    /// - `fd` must hold a payload of type `handle`. An opaque fd must come
    ///   from a semaphore of the same kind, binary or timeline, on the same
    ///   physical device and driver, and a timeline's isn't imported as
    ///   `temporary`.
    /// - Every submission that waits on or signals this semaphore must have
    ///   finished.
    /// - No other thread may use the semaphore during the call, through this
    ///   value or its handle.
    pub unsafe fn import_fd(
        &self,
        handle: vk::ExternalSemaphoreHandleTypeFlags,
        fd: ExternalFd,
        temporary: bool,
    ) -> Result<(), VulkanError> {
        let payload = if handle == vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD {
            Payload::SyncFd
        } else {
            Payload::Opaque
        };
        check_payload_import(payload, temporary, fd.is_signaled())?;
        check_one(handle.as_raw())?;
        let support = support(&self.device, handle.as_raw(), self.timeline);
        check_support(&support, handle.as_raw(), Direction::Import)?;
        let flags = if temporary {
            vk::SemaphoreImportFlags::TEMPORARY
        } else {
            vk::SemaphoreImportFlags::empty()
        };
        let info = vk::ImportSemaphoreFdInfoKHR::default()
            .semaphore(self.semaphore)
            .flags(flags)
            .handle_type(handle)
            .fd(fd.raw());
        // SAFETY: the driver can import `handle`, and the caller vouches for
        // `fd` and for no pending work or other use. A success takes the
        // descriptor.
        unsafe { self.fns()?.import_semaphore_fd(&info) }.during("vkImportSemaphoreFdKHR")?;
        fd.hand_over();
        Ok(())
    }

    fn fns(&self) -> Result<&ash::khr::external_semaphore_fd::Device, ExternalError> {
        self.device
            .extension_fns
            .external_semaphore_fd
            .as_ref()
            .ok_or(ExternalError::NeedsExtension(
                "VK_KHR_external_semaphore_fd",
            ))
    }
}

impl Drop for ExternalSemaphore {
    fn drop(&mut self) {
        // SAFETY: work using the semaphore finished, as `submit` requires.
        unsafe { self.device.raw().destroy_semaphore(self.semaphore, None) };
    }
}

/// What the device supports for semaphores of this kind and `handle`.
fn support(device: &DeviceShared, handle: u32, timeline: bool) -> ExternalSupport {
    let semaphore_type = if timeline {
        vk::SemaphoreType::TIMELINE
    } else {
        vk::SemaphoreType::BINARY
    };
    let mut type_info = vk::SemaphoreTypeCreateInfo::default().semaphore_type(semaphore_type);
    let info = vk::PhysicalDeviceExternalSemaphoreInfo::default()
        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::from_raw(handle))
        .push_next(&mut type_info);
    let mut properties = vk::ExternalSemaphoreProperties::default();
    // SAFETY: the physical device belongs to this instance.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_external_semaphore_properties(
                device.physical_device,
                &info,
                &mut properties,
            );
    }
    ExternalSupport::from_semaphore(&properties)
}
