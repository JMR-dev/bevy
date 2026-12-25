//! Tests of what an opened device has, asked by capability.

use crate::capabilities::capability::{Capability, Feature};
use crate::device_request::DeviceRequest;
use crate::test_support::test_device_with;

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn has_the_features_and_extensions_it_was_opened_with() {
    // Every Vulkan 1.3 device has both features, and the drivers here list
    // the extension.
    let extension = ash::khr::external_fence::NAME;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request
        .features
        .enable_core(|f| f.robust_buffer_access(true));
    let test_name = "has_the_features_and_extensions_it_was_opened_with";
    let Some(test) = test_device_with(test_name, &request) else {
        return;
    };
    let device = &test.device;
    assert!(device.has(Feature::ROBUST_BUFFER_ACCESS));
    assert!(device.has(Feature::new("timelineSemaphore")));
    let image_access = Feature::new("robustImageAccess");
    assert!(!device.has(image_access), "not asked for");
    assert!(device.has(Capability::Extension(extension)));
    let swapchain = Capability::Extension(ash::khr::swapchain::NAME);
    assert!(!device.has(swapchain), "not asked for");
    assert!(device.maintenance5().is_none());
    test.finish();
}
