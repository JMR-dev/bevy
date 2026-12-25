//! What an opened device answers about its extensions, their versions and
//! its features.

use core::ffi::CStr;

use crate::device_request::DeviceRequest;
use crate::test_support::test_device_with;

/// The extension that [`request`] asks for.
pub(super) const ASKED_EXTENSION: &CStr = ash::khr::external_fence::NAME;

/// A request for an extension and a core feature that a default request
/// leaves out. Every Vulkan 1.3 device has the feature, and the drivers
/// here list the extension.
pub(super) fn request() -> DeviceRequest {
    let mut request = DeviceRequest::default();
    request.extensions.push(ASKED_EXTENSION);
    request
        .features
        .enable_core(|f| f.robust_buffer_access(true));
    request
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn answers_for_what_it_was_opened_with() {
    let Some(test) = test_device_with("answers_for_what_it_was_opened_with", &request()) else {
        return;
    };
    let device = &test.device;
    assert_eq!(device.enabled_extensions(), [ASKED_EXTENSION]);
    assert!(device.extension_version(ASKED_EXTENSION) >= 1);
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
