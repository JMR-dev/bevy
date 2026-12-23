//! Launching CUDA kernels from a command list, through
//! `VK_NV_cuda_kernel_launch` or `VK_NVX_binary_import`.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;

use ash::vk;

use super::queue_rules::SHADERS;
use super::{CommandError, CommandRecorder};
use crate::cuda::{
    binary_import_fns, check_launch, cuda_fns, CuFunction, CudaFunction, KernelLaunch, LaunchLimits,
};
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Launches `function` as `launch` says, outside rendering. The
    /// function is retained.
    ///
    /// # Safety
    ///
    /// `launch.params` match the kernel's parameters, every address they
    /// hold names live memory that outlasts the list, and barriers order
    /// the kernel's accesses, which run in the compute shader stage,
    /// against other work.
    pub unsafe fn launch_cuda_kernel(
        &mut self,
        function: &Arc<CudaFunction>,
        launch: &KernelLaunch<'_>,
    ) -> Result<(), VulkanError> {
        let device = self.device_shared();
        let fns = cuda_fns(device)?;
        self.check_kernel_launch(launch)?;
        self.require_own(function.device(), "the function is from another device")?;
        let params = param_pointers(launch);
        let info = vk::CudaLaunchInfoNV::default()
            .function(function.raw())
            .grid_dim_x(launch.grid[0])
            .grid_dim_y(launch.grid[1])
            .grid_dim_z(launch.grid[2])
            .block_dim_x(launch.block[0])
            .block_dim_y(launch.block[1])
            .block_dim_z(launch.block[2])
            .shared_mem_bytes(launch.shared_memory_bytes)
            .params(&params);
        // SAFETY: the extension is enabled, the launch checked, and the
        // parameter pointers outlive the call; the caller vouches for
        // what the kernel touches.
        unsafe { fns.cmd_cuda_launch_kernel(self.raw(), &info) };
        self.retain(function.clone());
        Ok(())
    }

    /// Launches `function` as `launch` says, outside rendering. The
    /// function is retained.
    ///
    /// # Safety
    ///
    /// As for [`Self::launch_cuda_kernel`].
    pub unsafe fn launch_cu_kernel(
        &mut self,
        function: &Arc<CuFunction>,
        launch: &KernelLaunch<'_>,
    ) -> Result<(), VulkanError> {
        let launch_kernel = binary_import_fns(self.device_shared())?.cmd_cu_launch_kernel_nvx;
        self.check_kernel_launch(launch)?;
        self.require_own(function.device(), "the function is from another device")?;
        let params = param_pointers(launch);
        let info = vk::CuLaunchInfoNVX::default()
            .function(function.raw())
            .grid_dim_x(launch.grid[0])
            .grid_dim_y(launch.grid[1])
            .grid_dim_z(launch.grid[2])
            .block_dim_x(launch.block[0])
            .block_dim_y(launch.block[1])
            .block_dim_z(launch.block[2])
            .shared_mem_bytes(launch.shared_memory_bytes)
            .params(&params);
        // SAFETY: as for `launch_cuda_kernel`.
        unsafe { launch_kernel(self.raw(), &info) };
        self.retain(function.clone());
        Ok(())
    }

    fn check_kernel_launch(&self, launch: &KernelLaunch<'_>) -> Result<(), CommandError> {
        self.require_queue(SHADERS)?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("kernel launches"));
        }
        check_launch(launch, &LaunchLimits::of(self.device_shared()))
    }
}

/// A pointer to each parameter's bytes, as Vulkan passes them on.
fn param_pointers(launch: &KernelLaunch<'_>) -> Vec<*const c_void> {
    launch
        .params
        .iter()
        .map(|param| param.as_ptr().cast::<c_void>())
        .collect()
}
