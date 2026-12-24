//! CUDA kernels in Vulkan command lists: modules built from PTX or cubin
//! data, their functions, and launches, through `VK_NV_cuda_kernel_launch`
//! (provisional) or NVIDIA's older `VK_NVX_binary_import`.

#[cfg(test)]
#[expect(unsafe_code, reason = "launches kernels that write test buffers")]
mod device_tests;
mod launch_rules;
#[cfg(test)]
mod launch_rules_tests;
#[expect(unsafe_code, reason = "builds and destroys CUDA modules and functions")]
mod nv;
#[expect(unsafe_code, reason = "builds and destroys CUDA modules and functions")]
mod nvx;

pub(crate) use self::launch_rules::{check_launch, LaunchLimits};
pub(crate) use self::nv::cuda_fns;
pub use self::nv::{CudaFunction, CudaModule};
pub(crate) use self::nvx::binary_import_fns;
pub use self::nvx::{CuFunction, CuModule};

/// How to launch a kernel: a grid of blocks of threads, each block with
/// its shared memory, and the kernel's parameters in order.
#[derive(Clone, Copy, Debug)]
pub struct KernelLaunch<'a> {
    /// Blocks in each dimension.
    pub grid: [u32; 3],
    /// Threads per block in each dimension.
    pub block: [u32; 3],
    /// Dynamic shared memory per block, in bytes.
    pub shared_memory_bytes: u32,
    /// Each parameter's bytes, as the kernel declares them.
    pub params: &'a [&'a [u8]],
}
