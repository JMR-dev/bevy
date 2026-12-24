//! Device tests for the cooperative matrix shapes devices offer.

use ash::vk;

use super::{cooperative_matrix_shapes, nv_cooperative_matrix_shapes, MatrixShape};
use crate::device_request::DeviceRequest;
use crate::test_support::{support_for, test_device, test_device_with};

/// Checks every shape has sizes and a scope.
fn assert_described(shapes: &[MatrixShape]) {
    assert!(!shapes.is_empty());
    for shape in shapes {
        assert!(shape.m > 0 && shape.n > 0 && shape.k > 0, "{shape:?}");
        assert_ne!(shape.scope, vk::ScopeKHR::from_raw(0), "{shape:?}");
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn lists_the_khr_cooperative_matrix_shapes() {
    const TEST: &str = "lists_the_khr_cooperative_matrix_shapes";
    let extension = ash::khr::cooperative_matrix::NAME;
    if support_for(TEST, &[extension], &["cooperativeMatrix"]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request
        .features
        .enable(|f: vk::PhysicalDeviceCooperativeMatrixFeaturesKHR| f.cooperative_matrix(true));
    let Some(test) = test_device_with(TEST, &request) else {
        return;
    };
    let shapes = cooperative_matrix_shapes(&test.device).unwrap().unwrap();
    assert_described(&shapes);
    assert!(shapes
        .iter()
        .any(|shape| shape.a == vk::ComponentTypeKHR::FLOAT16));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn lists_the_nv_cooperative_matrix_shapes() {
    const TEST: &str = "lists_the_nv_cooperative_matrix_shapes";
    let extension = ash::nv::cooperative_matrix::NAME;
    if support_for(TEST, &[extension], &["cooperativeMatrix"]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request
        .features
        .enable(|f: vk::PhysicalDeviceCooperativeMatrixFeaturesNV| f.cooperative_matrix(true));
    let Some(test) = test_device_with(TEST, &request) else {
        return;
    };
    let shapes = nv_cooperative_matrix_shapes(&test.device).unwrap().unwrap();
    assert_described(&shapes);
    assert!(shapes.iter().all(|shape| !shape.saturating_accumulation));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn cooperative_matrices_need_their_extensions() {
    let Some(test) = test_device("cooperative_matrices_need_their_extensions") else {
        return;
    };
    assert!(cooperative_matrix_shapes(&test.device).unwrap().is_none());
    assert!(nv_cooperative_matrix_shapes(&test.device)
        .unwrap()
        .is_none());
    test.finish();
}
