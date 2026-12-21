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
    let Some(test) = test_device_with("one_draw_renders_every_view", &request) else {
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
