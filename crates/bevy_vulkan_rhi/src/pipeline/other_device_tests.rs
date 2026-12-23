//! A device test that graphics pipelines refuse shaders made on another
//! device; `device/same_device_tests.rs` covers the other parts.

use super::triangle_scene::TriangleScene;
use super::PipelineError;
use crate::error::VulkanError;
use crate::pipeline::test_pipelines;
use crate::test_support::test_device_pair;

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn graphics_pipelines_refuse_modules_of_another_device() {
    let name = "graphics_pipelines_refuse_modules_of_another_device";
    let Some((test, other)) = test_device_pair(name) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let refused = scene.with_desc(&other, |_| {}, test_pipelines::graphics);
    assert!(
        matches!(
            refused,
            Err(VulkanError::Pipeline(PipelineError::Invalid(
                "the shader module is from another device"
            )))
        ),
        "{refused:?}"
    );
    drop((refused, scene));
    test.finish();
    other.finish();
}
