//! Device tests for multiview: one draw renders the triangle into both
//! layers of the target, each layer being one view.

use ash::vk;

use super::triangle_scene::{pixel, TriangleScene, INSIDE, SIZE};
use crate::device_request::DeviceRequest;
use crate::test_support::test_device_with;

#[test]
#[ignore = "needs a Vulkan device"]
fn one_draw_renders_every_view() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    draw_every_view("one_draw_renders_every_view", &request);
}

#[test]
#[ignore = "needs a Vulkan device"]
fn multiview_works_from_its_own_feature_struct() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceMultiviewFeatures| f.multiview(true));
    draw_every_view("multiview_works_from_its_own_feature_struct", &request);
}

/// Draws once into two views on the device `request` describes, and checks
/// both.
fn draw_every_view(test_name: &'static str, request: &DeviceRequest) {
    let Some(test) = test_device_with(test_name, request) else {
        return;
    };
    let scene = TriangleScene::with_views(&test, 2);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    scene.draw_with(&test, &pipeline, |_| {});
    let pixels = scene.pixels();
    let layer_bytes = (SIZE * SIZE * 4) as usize;
    for (view, layer) in pixels.chunks(layer_bytes).enumerate() {
        assert_eq!(pixel(layer, SIZE / 2, SIZE / 2), INSIDE, "view {view}");
        assert_eq!(pixel(layer, 0, 0), [0; 4], "view {view}");
    }
    drop((pipeline, scene));
    test.finish();
}
