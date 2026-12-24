//! Fences shared through file descriptors (`VK_KHR_external_fence_fd`).

use alloc::sync::Arc;

use ash::vk;

use super::fd::{each_bit, ExternalFd};
use super::fd_rules::{check_export, check_exportable, check_payload_import, Payload};
use super::rules::{check_one, check_support, Direction, ExternalError, ExternalSupport};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A fence that can export or import its payload.
///
/// Work submitted with it must finish before it drops.
pub struct ExternalFence {
    device: Arc<DeviceShared>,
    fence: vk::Fence,
    exportable: vk::ExternalFenceHandleTypeFlags,
}

impl ExternalFence {
    /// A fence that can export the handle types in `exportable`, which the
    /// device must support together (none for one that only imports),
    /// starting `signaled` or not.
    pub fn new(
        device: &Arc<DeviceShared>,
        exportable: vk::ExternalFenceHandleTypeFlags,
        signaled: bool,
    ) -> Result<Self, VulkanError> {
        for handle in each_bit(exportable.as_raw()) {
            check_export(&support(device, handle), handle, exportable.as_raw())?;
        }
        let flags = if signaled {
            vk::FenceCreateFlags::SIGNALED
        } else {
            vk::FenceCreateFlags::empty()
        };
        let mut export = vk::ExportFenceCreateInfo::default().handle_types(exportable);
        let mut info = vk::FenceCreateInfo::default().flags(flags);
        if !exportable.is_empty() {
            info = info.push_next(&mut export);
        }
        // SAFETY: the exported handle types were checked above.
        let fence = unsafe { device.raw().create_fence(&info, None) }.during("vkCreateFence")?;
        Ok(Self {
            device: device.clone(),
            fence,
            exportable,
        })
    }

    /// The fence handle, to signal from a submission.
    pub fn raw(&self) -> vk::Fence {
        self.fence
    }

    /// Whether the fence is signaled.
    pub fn is_signaled(&self) -> Result<bool, VulkanError> {
        // SAFETY: the fence belongs to this device and lives until drop.
        let status = unsafe { self.device.raw().get_fence_status(self.fence) };
        self.device.noted(status, "vkGetFenceStatus")
    }

    /// Exports the payload as `handle`. A sync fd copies the signal and
    /// resets the fence.
    ///
    /// # Safety
    /// - For a sync fd, the fence must be signaled, or a submission that
    ///   signals it must have been made. Without one, the driver may block
    ///   forever.
    /// - An imported payload can only be exported if the device can export
    ///   `handle` from the type it was imported as.
    pub unsafe fn export_fd(
        &self,
        handle: vk::ExternalFenceHandleTypeFlags,
    ) -> Result<ExternalFd, VulkanError> {
        check_exportable(self.exportable.as_raw(), handle.as_raw())?;
        let info = vk::FenceGetFdInfoKHR::default()
            .fence(self.fence)
            .handle_type(handle);
        // SAFETY: the fence was made to export `handle`, and the caller
        // vouches for its payload.
        let raw = unsafe { self.fns()?.get_fence_fd(&info) }.during("vkGetFenceFdKHR")?;
        // SAFETY: the export just made this descriptor, or -1, for us alone.
        Ok(unsafe { ExternalFd::from_exported(raw) })
    }

    /// Replaces the payload with `fd`'s, until the next reset when
    /// `temporary`. Sync fds can only be imported temporarily.
    ///
    /// # Safety
    /// - `fd` must hold a payload of type `handle`; an opaque fd must come
    ///   from a fence on the same physical device and driver.
    /// - Every submission that signals this fence must have finished.
    /// - No other thread may use the fence during the call, through its
    ///   handle or this value, [`Self::is_signaled`] included.
    pub unsafe fn import_fd(
        &self,
        handle: vk::ExternalFenceHandleTypeFlags,
        fd: ExternalFd,
        temporary: bool,
    ) -> Result<(), VulkanError> {
        let payload = if handle == vk::ExternalFenceHandleTypeFlags::SYNC_FD {
            Payload::SyncFd
        } else {
            Payload::Opaque
        };
        check_payload_import(payload, temporary, fd.is_signaled())?;
        check_one(handle.as_raw())?;
        let support = support(&self.device, handle.as_raw());
        check_support(&support, handle.as_raw(), Direction::Import)?;
        let flags = if temporary {
            vk::FenceImportFlags::TEMPORARY
        } else {
            vk::FenceImportFlags::empty()
        };
        let info = vk::ImportFenceFdInfoKHR::default()
            .fence(self.fence)
            .flags(flags)
            .handle_type(handle)
            .fd(fd.raw());
        // SAFETY: the driver can import `handle`, and the caller vouches for
        // `fd` and for no pending work or other use. A success takes the
        // descriptor.
        unsafe { self.fns()?.import_fence_fd(&info) }.during("vkImportFenceFdKHR")?;
        fd.hand_over();
        Ok(())
    }

    fn fns(&self) -> Result<&ash::khr::external_fence_fd::Device, ExternalError> {
        self.device
            .extension_fns
            .external_fence_fd
            .as_ref()
            .ok_or(ExternalError::NeedsExtension("VK_KHR_external_fence_fd"))
    }
}

impl Drop for ExternalFence {
    fn drop(&mut self) {
        // SAFETY: work signaling the fence finished, as its owner must ensure.
        unsafe { self.device.raw().destroy_fence(self.fence, None) };
    }
}

/// What the device supports for fences and `handle`.
fn support(device: &DeviceShared, handle: u32) -> ExternalSupport {
    let info = vk::PhysicalDeviceExternalFenceInfo::default()
        .handle_type(vk::ExternalFenceHandleTypeFlags::from_raw(handle));
    let mut properties = vk::ExternalFenceProperties::default();
    // SAFETY: the physical device belongs to this instance.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_external_fence_properties(
                device.physical_device,
                &info,
                &mut properties,
            );
    }
    ExternalSupport::from_fence(&properties)
}
