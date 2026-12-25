//! Shared setup for device tests.

use alloc::sync::Arc;

use bevy_vulkan_rhi::error::VulkanError;
use bevy_vulkan_rhi::instance::InstanceShared;
use bevy_vulkan_rhi::surface::WindowSurface;
use bevy_vulkan_rhi::swapchain::SwapchainError;

/// A surface without a window, or `None` after a skip line when no driver
/// offers them. Any other failure fails the test.
#[expect(
    clippy::print_stdout,
    reason = "the device-test run script reads SKIP lines from test output"
)]
pub(crate) fn headless_surface(
    test_name: &str,
    instance: &Arc<InstanceShared>,
) -> Option<Arc<WindowSurface>> {
    match WindowSurface::headless(instance) {
        Ok(surface) => Some(Arc::new(surface)),
        Err(VulkanError::Swapchain(SwapchainError::NeedsExtension(extension))) => {
            println!("SKIP: {test_name}: no {extension}");
            None
        }
        Err(error) => panic!("{test_name}: {error}"),
    }
}
