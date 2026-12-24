//! Device tests for CUDA kernels launched from command lists, through
//! `VK_NV_cuda_kernel_launch` and `VK_NVX_binary_import`.

use alloc::vec::Vec;

use ash::vk;

use super::{CuFunction, CuModule, CudaFunction, CudaModule, KernelLaunch};
use crate::barrier::{Access, Shader};
use crate::commands::{CommandError, CommandRecorder};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::MemoryUsage;
use crate::test_fixture::{address, read, Fixture};
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

/// The fill kernel's PTX, which CUDA reads as a NUL-terminated string.
fn fill_ptx() -> Vec<u8> {
    let mut ptx = include_bytes!("../test_shaders/fill.ptx").to_vec();
    ptx.push(0);
    ptx
}

const THREADS: u32 = 16;
const VALUE: u32 = 0x5eed;

/// A device with `extension`, its `features` and buffer addresses, or
/// `None` when the GPU lacks them.
fn kernel_device(
    test_name: &'static str,
    extension: &'static core::ffi::CStr,
    cuda_features: bool,
) -> Option<TestDevice> {
    let features: &[&str] = if cuda_features {
        &["cudaKernelLaunchFeatures"]
    } else {
        &[]
    };
    support_for(test_name, &[extension], features)?;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    if cuda_features {
        request
            .features
            .enable(|f: vk::PhysicalDeviceCudaKernelLaunchFeaturesNV| {
                f.cuda_kernel_launch_features(true)
            });
    }
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
    test_device_with(test_name, &request)
}

/// Runs `launch` with the fill kernel's parameters for a fresh buffer, and
/// returns what the threads wrote.
fn fill_with(
    fixture: &Fixture,
    launch: impl FnOnce(&mut CommandRecorder<'_>, &KernelLaunch<'_>),
) -> Vec<u8> {
    let out = fixture.buffer(
        &[0; 64],
        vk::BufferUsageFlags::empty(),
        MemoryUsage::Readback,
    );
    let out_address = address(&out).to_le_bytes();
    let value = VALUE.to_le_bytes();
    let params: [&[u8]; 2] = [&out_address, &value];
    let kernel = KernelLaunch {
        grid: [1, 1, 1],
        block: [THREADS, 1, 1],
        shared_memory_bytes: 0,
        params: &params,
    };
    fixture.run(|recorder| {
        launch(recorder, &kernel);
        recorder
            .memory_barrier(
                &[Access::ShaderStorageWrite(Shader::Compute)],
                &[Access::HostRead],
            )
            .unwrap();
    });
    read(&out)
}

fn assert_filled(bytes: &[u8]) {
    let (chunks, rest) = bytes.as_chunks::<4>();
    assert!(rest.is_empty());
    let words: Vec<u32> = chunks
        .iter()
        .map(|word| u32::from_le_bytes(*word))
        .collect();
    assert_eq!(words, [VALUE; THREADS as usize]);
}

#[test]
#[ignore = "needs a Vulkan device"]
fn launches_a_cuda_kernel_from_ptx() {
    let extension = ash::nv::cuda_kernel_launch::NAME;
    let Some(test) = kernel_device("launches_a_cuda_kernel_from_ptx", extension, true) else {
        return;
    };
    // SAFETY: the PTX is this crate's own test kernel.
    let module = unsafe { CudaModule::new(&test.device, "fill", &fill_ptx()) }.unwrap();
    let cache = module.cache().unwrap();
    // SAFETY: the driver made the cache from that kernel.
    let cached = unsafe { CudaModule::new(&test.device, "cached fill", &cache) }.unwrap();
    let fixture = Fixture::new(&test);
    for module in [&module, &cached] {
        let function = CudaFunction::new(module, c"fill").unwrap();
        let written = fill_with(&fixture, |recorder, kernel| {
            // SAFETY: the kernel writes `THREADS` words to the buffer whose
            // address it is given, which outlives the wait.
            unsafe { recorder.launch_cuda_kernel(&function, kernel) }.unwrap();
        });
        assert_filled(&written);
    }
    drop((cached, module, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn launches_an_nvx_binary_import_kernel() {
    let extension = ash::nvx::binary_import::NAME;
    let Some(test) = kernel_device("launches_an_nvx_binary_import_kernel", extension, false) else {
        return;
    };
    // SAFETY: the PTX is this crate's own test kernel.
    let module = unsafe { CuModule::new(&test.device, "fill", &fill_ptx()) }.unwrap();
    let function = CuFunction::new(&module, c"fill").unwrap();
    let fixture = Fixture::new(&test);
    let written = fill_with(&fixture, |recorder, kernel| {
        // SAFETY: as for the CUDA launch above.
        unsafe { recorder.launch_cu_kernel(&function, kernel) }.unwrap();
    });
    assert_filled(&written);
    drop((function, module, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn kernels_need_their_extensions_and_terminated_ptx() {
    let Some(test) = test_device("kernels_need_their_extensions_and_terminated_ptx") else {
        return;
    };
    let needs = |result: Result<(), VulkanError>| {
        matches!(
            result,
            Err(VulkanError::Command(CommandError::NeedsExtension(_)))
        )
    };
    // SAFETY: the PTX is this crate's own test kernel.
    let cuda = unsafe { CudaModule::new(&test.device, "fill", &fill_ptx()) };
    assert!(needs(cuda.map(drop)));
    // SAFETY: as above.
    let cu = unsafe { CuModule::new(&test.device, "fill", &fill_ptx()) };
    assert!(needs(cu.map(drop)));
    test.finish();
    let extension = ash::nv::cuda_kernel_launch::NAME;
    let Some(test) = kernel_device("kernels_need_terminated_ptx", extension, true) else {
        return;
    };
    let unterminated = include_bytes!("../test_shaders/fill.ptx");
    // SAFETY: the missing terminator is refused before the driver reads it.
    let refused = unsafe { CudaModule::new(&test.device, "fill", unterminated) };
    assert!(matches!(
        refused,
        Err(VulkanError::Command(CommandError::Invalid(_)))
    ));
    test.finish();
}
