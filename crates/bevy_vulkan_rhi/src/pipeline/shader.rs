//! Shader modules made from SPIR-V.

use alloc::sync::Arc;

use ash::vk;

use super::stage::check_spirv;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A shader module. Pipelines don't need it after they are made.
#[derive(Debug)]
pub struct ShaderModule {
    raw: vk::ShaderModule,
    device: Arc<DeviceShared>,
}

impl ShaderModule {
    /// A module from SPIR-V `words`.
    ///
    /// # Safety
    ///
    /// `words` must be valid SPIR-V for the device, as a compiler or
    /// `spirv-val` leaves it. Only the header is checked, and drivers trust
    /// the rest: a malformed module can crash one or use up its memory.
    pub unsafe fn new(
        device: &Arc<DeviceShared>,
        name: &str,
        words: &[u32],
    ) -> Result<Arc<Self>, VulkanError> {
        check_spirv(words)?;
        let info = vk::ShaderModuleCreateInfo::default().code(words);
        // SAFETY: the caller vouches for the SPIR-V.
        let raw = unsafe { device.raw().create_shader_module(&info, None) }
            .during("vkCreateShaderModule")?;
        let module = Self {
            raw,
            device: device.clone(),
        };
        // SAFETY: the module was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(Arc::new(module))
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::ShaderModule {
        self.raw
    }

    /// The device it was made on.
    pub(super) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }
}

impl Drop for ShaderModule {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone; pipelines don't keep modules.
        unsafe { self.device.raw().destroy_shader_module(self.raw, None) };
    }
}
