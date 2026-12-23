//! CUDA modules and functions through `VK_NV_cuda_kernel_launch`.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;

use super::launch_rules::check_module_data;
use crate::commands::CommandError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// The extension's functions, if it is enabled.
pub(crate) fn cuda_fns(
    device: &DeviceShared,
) -> Result<&ash::nv::cuda_kernel_launch::Device, CommandError> {
    device
        .extension_fns
        .cuda_kernel_launch
        .as_ref()
        .ok_or(CommandError::NeedsExtension("VK_NV_cuda_kernel_launch"))
}

/// A CUDA module, built from PTX or a cubin.
#[derive(Debug)]
pub struct CudaModule {
    raw: vk::CudaModuleNV,
    device: Arc<DeviceShared>,
}

impl CudaModule {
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
    /// # use bevy_vulkan_rhi::{cuda::CudaModule, device::DeviceShared};
    /// # fn build(device: &std::sync::Arc<DeviceShared>) {
    /// CudaModule::new(device, "module", b"not PTX\0");
    /// # }
    /// ```
    pub unsafe fn new(
        device: &Arc<DeviceShared>,
        name: &str,
        data: &[u8],
    ) -> Result<Arc<Self>, VulkanError> {
        let fns = cuda_fns(device)?;
        check_module_data(data)?;
        let info = vk::CudaModuleCreateInfoNV::default().data(data);
        // SAFETY: the extension is enabled and the caller vouches for `data`.
        let raw = unsafe { fns.create_cuda_module(&info, None) }.during("vkCreateCudaModuleNV")?;
        let module = Arc::new(Self {
            raw,
            device: device.clone(),
        });
        // SAFETY: the module was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(module)
    }

    /// The compiled module, which a later [`Self::new`] can take in place
    /// of the PTX it came from.
    pub fn cache(&self) -> Result<Vec<u8>, VulkanError> {
        let fns = cuda_fns(&self.device)?;
        // SAFETY: the module is alive and belongs to this device.
        unsafe { fns.get_cuda_module_cache(self.raw) }.during("vkGetCudaModuleCacheNV")
    }
}

impl Drop for CudaModule {
    fn drop(&mut self) {
        if let Ok(fns) = cuda_fns(&self.device) {
            // SAFETY: the last `Arc` is gone, and functions retain their
            // module, so nothing uses it.
            unsafe { fns.destroy_cuda_module(self.raw, None) };
        }
    }
}

/// A kernel in a [`CudaModule`], which it retains.
#[derive(Debug)]
pub struct CudaFunction {
    raw: vk::CudaFunctionNV,
    module: Arc<CudaModule>,
}

impl CudaFunction {
    /// The kernel `name` in `module`.
    pub fn new(module: &Arc<CudaModule>, name: &CStr) -> Result<Arc<Self>, VulkanError> {
        let fns = cuda_fns(&module.device)?;
        let info = vk::CudaFunctionCreateInfoNV::default()
            .module(module.raw)
            .name(name);
        // SAFETY: the module is alive and `name` is a C string.
        let raw =
            unsafe { fns.create_cuda_function(&info, None) }.during("vkCreateCudaFunctionNV")?;
        Ok(Arc::new(Self {
            raw,
            module: module.clone(),
        }))
    }

    pub(crate) fn raw(&self) -> vk::CudaFunctionNV {
        self.raw
    }

    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.module.device
    }
}

impl Drop for CudaFunction {
    fn drop(&mut self) {
        if let Ok(fns) = cuda_fns(&self.module.device) {
            // SAFETY: the last `Arc` is gone; lists retain the functions
            // they launch.
            unsafe { fns.destroy_cuda_function(self.raw, None) };
        }
    }
}
