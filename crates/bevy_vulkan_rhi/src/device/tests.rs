//! Tests of opening a device and of what it reports.

use ash::vk;

use super::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::queue_selection::QueueRole;
use crate::test_support::{
    another_instances_surface, probe_support, skip, test_device, test_device_offering,
    test_device_with,
};

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_to_open_for_another_instances_surface() {
    let test_name = "refuses_to_open_for_another_instances_surface";
    let Some(test) = test_device(test_name) else {
        return;
    };
    let Some(surface) = another_instances_surface(test_name) else {
        return test.finish();
    };
    let request = DeviceRequest::default();
    let opened = DeviceShared::new(&test.device.instance, &request, Some(&surface));
    assert_eq!(
        opened
            .map(|device| device.name.clone())
            .unwrap_err()
            .to_string(),
        "the surface is from another instance"
    );
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn opens_a_headless_device_without_validation_errors() {
    let Some(test) = test_device("opens_a_headless_device_without_validation_errors") else {
        return;
    };
    assert!(test.device.swapchain_fn().is_err());
    assert!(test.device.enabled_extensions().is_empty());
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_to_present_to_another_instances_surface() {
    let test_name = "refuses_to_present_to_another_instances_surface";
    let Some(test) = test_device(test_name) else {
        return;
    };
    let Some(surface) = another_instances_surface(test_name) else {
        return test.finish();
    };
    let refused = test.device.ensure_can_present_to(&surface);
    assert_eq!(
        refused.unwrap_err().to_string(),
        "the surface is from another instance"
    );
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn opens_a_queue_for_each_requested_role() {
    let request = DeviceRequest {
        queue_roles: vec![QueueRole::AsyncCompute, QueueRole::Transfer],
        ..DeviceRequest::default()
    };
    let Some(test) = test_device_with("opens_a_queue_for_each_requested_role", &request) else {
        return;
    };
    for role in [
        QueueRole::Graphics,
        QueueRole::AsyncCompute,
        QueueRole::Transfer,
    ] {
        assert!(test.device.queue(role).is_some(), "{role:?}");
    }
    assert!(test.device.queue(QueueRole::VideoDecode).is_none());
    assert!(test.device.wait_idle().is_ok());
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn opens_with_extensions_that_became_features() {
    let test_name = "opens_with_extensions_that_became_features";
    let Some(support) = probe_support(test_name) else {
        return;
    };
    let mut request = DeviceRequest::default();
    request.extensions.extend([
        ash::khr::draw_indirect_count::NAME,
        ash::khr::sampler_mirror_clamp_to_edge::NAME,
        ash::ext::descriptor_indexing::NAME,
        ash::ext::sampler_filter_minmax::NAME,
        ash::ext::shader_viewport_index_layer::NAME,
    ]);
    let offered = support.extension_names();
    request.extensions.retain(|name| offered.contains(name));
    let Some(test) = test_device_with(test_name, &request) else {
        return;
    };
    assert_eq!(test.device.enabled_extensions(), request.extensions);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn opens_with_features_that_need_others() {
    let mut request = DeviceRequest::default();
    request.extensions.push(ash::ext::robustness2::NAME);
    request
        .features
        .enable(|f: vk::PhysicalDeviceRobustness2FeaturesEXT| f.robust_buffer_access2(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| {
            f.multiview_geometry_shader(true).variable_pointers(true)
        });
    let test_name = "opens_with_features_that_need_others";
    let Some(test) = test_device_offering(test_name, &request) else {
        return;
    };
    for needed in [
        "robustBufferAccess",
        "multiview",
        "variablePointersStorageBuffer",
    ] {
        assert!(test.device.enabled_features().is_on(needed), "{needed}");
    }
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn opens_with_an_extension_whose_instance_dependency_is_core() {
    let mut request = DeviceRequest::default();
    request.extensions.push(ash::khr::external_fence::NAME);
    let test_name = "opens_with_an_extension_whose_instance_dependency_is_core";
    let Some(test) = test_device_offering(test_name, &request) else {
        return;
    };
    assert_eq!(test.device.enabled_extensions(), request.extensions);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
#[expect(unsafe_code, reason = "names a queue")]
fn names_a_queue_without_validation_errors() {
    let Some(test) = test_device("names_a_queue_without_validation_errors") else {
        return;
    };
    let queue = *test.device.graphics_queue().lock();
    let long_name = "graphics queue ".repeat(10);
    for name in ["graphics queue", long_name.as_str()] {
        // SAFETY: the queue belongs to this device.
        let named = unsafe { test.device.set_object_name(queue, name) };
        assert!(named.is_ok(), "{named:?}");
    }
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
#[expect(unsafe_code, reason = "makes an invalid buffer")]
fn reports_an_expected_validation_error() {
    const TEST: &str = "reports_an_expected_validation_error";
    let Some(mut test) = test_device(TEST) else {
        return;
    };
    if !test.validation_enabled() {
        skip(TEST, &"the validation layer is off");
        return test.finish();
    }
    let info = vk::BufferCreateInfo::default()
        .size(0)
        .usage(vk::BufferUsageFlags::TRANSFER_DST);
    // SAFETY: deliberately invalid; the layer's stateless check reports the size
    // and doesn't pass the call on to the driver.
    let created = unsafe { test.device.raw().create_buffer(&info, None) };
    if let Ok(buffer) = created {
        // SAFETY: the buffer was never used.
        unsafe { test.device.raw().destroy_buffer(buffer, None) };
    }
    test.expect_validation_error("VUID-VkBufferCreateInfo-size-00912");
    test.finish();
}
