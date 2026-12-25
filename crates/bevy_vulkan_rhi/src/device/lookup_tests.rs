//! What an opened device answers about its extensions, their versions and
//! its features.

use crate::device_request::DeviceRequest;
use crate::test_support::test_device_with;

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn answers_for_what_it_was_opened_with() {
    // Every Vulkan 1.3 device has both of these, and the drivers here
    // list the extension too.
    let extension = ash::khr::external_fence::NAME;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request
        .features
        .enable_core(|f| f.robust_buffer_access(true));
    let Some(test) = test_device_with("answers_for_what_it_was_opened_with", &request) else {
        return;
    };
    let device = &test.device;
    assert_eq!(device.enabled_extensions(), [extension]);
    assert!(device.extension_version(extension) >= 1);
    assert_eq!(device.extension_version(ash::khr::swapchain::NAME), 0);

    let features = device.enabled_features();
    for asked in [
        "robustBufferAccess",
        "timelineSemaphore",
        "synchronization2",
    ] {
        assert!(features.is_on(asked), "{asked}");
    }
    assert!(device.support().features.is_on("robustImageAccess"));
    assert!(!features.is_on("robustImageAccess"), "offered, not asked");
    assert!(!features.is_on("VK_KHR_external_fence"));
    test.finish();
}
