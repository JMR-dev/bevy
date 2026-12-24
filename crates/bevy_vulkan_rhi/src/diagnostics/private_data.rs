//! Private data slots: a `u64` the application attaches to any Vulkan
//! object of the device, read back from the handle alone.

use alloc::sync::Arc;

use ash::vk::{self, Handle};

use super::DiagnosticsError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// One slot: each object of the device holds one value in it, zero until
/// set.
#[derive(Debug)]
pub struct PrivateDataSlot {
    raw: vk::PrivateDataSlot,
    device: Arc<DeviceShared>,
}

impl PrivateDataSlot {
    /// A new slot. Needs the `privateData` feature.
    pub fn new(device: &Arc<DeviceShared>) -> Result<Arc<Self>, VulkanError> {
        let enabled = device
            .enabled_features()
            .get::<vk::PhysicalDeviceVulkan13Features>()
            .is_some_and(|features| features.private_data == vk::TRUE);
        if !enabled {
            return Err(DiagnosticsError::FeatureNotEnabled("privateData").into());
        }
        let info = vk::PrivateDataSlotCreateInfo::default();
        // SAFETY: the feature is on.
        let raw = unsafe { device.raw().create_private_data_slot(&info, None) }
            .during("vkCreatePrivateDataSlot")?;
        Ok(Arc::new(Self {
            raw,
            device: device.clone(),
        }))
    }

    /// Stores `data` for `object`.
    ///
    /// # Safety
    /// `object` is a live handle of this slot's device, or the device.
    pub unsafe fn set<T: Handle>(&self, object: T, data: u64) -> Result<(), VulkanError> {
        // SAFETY: the caller vouches for the object.
        unsafe { self.device.raw().set_private_data(object, self.raw, data) }
            .during("vkSetPrivateData")
    }

    /// The value stored for `object`, or zero.
    ///
    /// # Safety
    /// As for [`Self::set`].
    pub unsafe fn get<T: Handle>(&self, object: T) -> u64 {
        // SAFETY: the caller vouches for the object.
        unsafe { self.device.raw().get_private_data(object, self.raw) }
    }
}

impl Drop for PrivateDataSlot {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone; nothing reads the slot.
        unsafe { self.device.raw().destroy_private_data_slot(self.raw, None) };
    }
}
