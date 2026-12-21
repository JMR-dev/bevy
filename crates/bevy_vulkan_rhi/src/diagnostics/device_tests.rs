//! Device tests for diagnostics.

use ash::vk;

use super::{active_tools, DiagnosticsError, PrivateDataSlot};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::test_support::{test_device, test_device_with};

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn the_validation_layer_reports_itself_as_a_tool() {
    let Some(test) = test_device("the_validation_layer_reports_itself_as_a_tool") else {
        return;
    };
    assert!(test.validation_enabled());
    let tools = active_tools(&test.device).unwrap();
    assert!(
        tools
            .iter()
            .any(|tool| tool.purposes.contains(vk::ToolPurposeFlags::VALIDATION)),
        "{tools:?}"
    );
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn private_data_follows_the_handle() {
    let Some(test) = test_device("private_data_follows_the_handle") else {
        return;
    };
    assert!(matches!(
        PrivateDataSlot::new(&test.device),
        Err(VulkanError::Diagnostics(
            DiagnosticsError::FeatureNotEnabled(_)
        ))
    ));
    test.finish();

    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan13Features| f.private_data(true));
    let Some(test) = test_device_with("private_data_follows_the_handle", &request) else {
        return;
    };
    let (first, second) = (
        PrivateDataSlot::new(&test.device).unwrap(),
        PrivateDataSlot::new(&test.device).unwrap(),
    );
    let device = test.device.raw().handle();
    // SAFETY: the device handle is live for the whole test.
    unsafe {
        assert_eq!(first.get(device), 0);
        first.set(device, 41).unwrap();
        second.set(device, 7).unwrap();
        assert_eq!((first.get(device), second.get(device)), (41, 7));
    }
    drop((first, second));
    test.finish();
}
