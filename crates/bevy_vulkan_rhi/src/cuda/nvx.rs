//! CUDA modules and functions through NVIDIA's older
//! `VK_NVX_binary_import`, whose calls ash offers only raw.

use alloc::sync::Arc;
use core::ffi::CStr;

use ash::vk;

use super::launch_rules::check_module_data;
use crate::commands::CommandError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// The extension's functions, if it is enabled.
pub(crate) fn binary_import_fns(
    device: &DeviceShared,
) -> Result<&ash::nvx::binary_import::DeviceFn, CommandError> {
    device
        .extension_fns
        .binary_import
        .as_ref()
        .map(ash::nvx::binary_import::Device::fp)
        .ok_or(CommandError::NeedsExtension("VK_NVX_binary_import"))
}

/// A CUDA module, built from PTX or a cubin.
#[derive(Debug)]
pub struct CuModule {
    raw: vk::CuModuleNVX,
    device: Arc<DeviceShared>,
}

impl CuModule {
    /// Builds a module from `data`: a cubin, or PTX text ending in a NUL
    /// byte.
    ///
    /// # Safety
    ///
    /// `data` must be a whole cubin or valid PTX, from a source trusted to
    /// run code on the GPU. The driver may trust its contents, and only its
    /// first and last bytes are checked.
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::{cuda::CuModule, device::DeviceShared};
    /// # fn build(device: &std::sync::Arc<DeviceShared>) {
    /// CuModule::new(device, "module", b"not PTX\0");
    /// # }
    /// ```
    pub unsafe fn new(
        device: &Arc<DeviceShared>,
        name: &str,
        data: &[u8],
    ) -> Result<Arc<Self>, VulkanError> {
        let fns = binary_import_fns(device)?;
        check_module_data(data)?;
        let info = vk::CuModuleCreateInfoNVX::default().data(data);
        let mut raw = vk::CuModuleNVX::null();
        // SAFETY: the extension is enabled, the caller vouches for `data`
        // and `raw` is a valid output.
        unsafe {
            (fns.create_cu_module_nvx)(device.raw().handle(), &info, core::ptr::null(), &mut raw)
        }
        .result()
        .during("vkCreateCuModuleNVX")?;
        let module = Arc::new(Self {
            raw,
            device: device.clone(),
        });
        // SAFETY: the module was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(module)
    }
}

impl Drop for CuModule {
    fn drop(&mut self) {
        if let Ok(fns) = binary_import_fns(&self.device) {
            let device = self.device.raw().handle();
            // SAFETY: the last `Arc` is gone, and functions retain their
            // module, so nothing uses it.
            unsafe { (fns.destroy_cu_module_nvx)(device, self.raw, core::ptr::null()) };
        }
    }
}

/// A kernel in a [`CuModule`], which it retains.
#[derive(Debug)]
pub struct CuFunction {
    raw: vk::CuFunctionNVX,
    module: Arc<CuModule>,
}

impl CuFunction {
    /// The kernel `name` in `module`.
    pub fn new(module: &Arc<CuModule>, name: &CStr) -> Result<Arc<Self>, VulkanError> {
        let device = &module.device;
        let fns = binary_import_fns(device)?;
        let info = vk::CuFunctionCreateInfoNVX::default()
            .module(module.raw)
            .name(name);
        let mut raw = vk::CuFunctionNVX::null();
        // SAFETY: the module is alive, `name` is a C string and `raw` is a
        // valid output.
        unsafe {
            (fns.create_cu_function_nvx)(device.raw().handle(), &info, core::ptr::null(), &mut raw)
        }
        .result()
        .during("vkCreateCuFunctionNVX")?;
        Ok(Arc::new(Self {
            raw,
            module: module.clone(),
        }))
    }

    pub(crate) fn raw(&self) -> vk::CuFunctionNVX {
        self.raw
    }

    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.module.device
    }
}

impl Drop for CuFunction {
    fn drop(&mut self) {
        if let Ok(fns) = binary_import_fns(&self.module.device) {
            let device = self.module.device.raw().handle();
            // SAFETY: the last `Arc` is gone; lists retain the functions
            // they launch.
            unsafe { (fns.destroy_cu_function_nvx)(device, self.raw, core::ptr::null()) };
        }
    }
}
