//! Device tests for tessellation: the triangle drawn as one patch, split
//! by pass-through tessellation shaders, covers the same pixels.

use ash::vk;

use super::stage::spirv_words;
use super::triangle_scene::{pixel, TriangleScene, INSIDE, SIZE, VERTEX};
use super::{Pipeline, ShaderModule, ShaderStage, Tessellation};
use crate::device_request::DeviceRequest;
use crate::test_support::test_device_with;

const CONTROL: &[u8] = include_bytes!("../test_shaders/passthrough.tesc.spv");
const EVALUATION: &[u8] = include_bytes!("../test_shaders/passthrough.tese.spv");

#[test]
#[ignore = "needs a Vulkan device"]
fn draws_the_triangle_as_a_tessellated_patch() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable_core(|f| f.tessellation_shader(true));
    let Some(test) = test_device_with("draws_the_triangle_as_a_tessellated_patch", &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let module =
        |name, bytes| ShaderModule::new(&test.device, name, &spirv_words(bytes).unwrap()).unwrap();
    let control = module("passthrough.tesc", CONTROL);
    let evaluation = module("passthrough.tese", EVALUATION);
    let extra = [
        ShaderStage::new(vk::ShaderStageFlags::TESSELLATION_CONTROL, &control),
        ShaderStage::new(vk::ShaderStageFlags::TESSELLATION_EVALUATION, &evaluation),
    ];
    let pipeline = scene
        .with_stages_desc(
            &test,
            VERTEX,
            &extra,
            |state| {
                state.primitive.topology = vk::PrimitiveTopology::PATCH_LIST;
                state.tessellation = Some(Tessellation::new(3));
            },
            Pipeline::graphics,
        )
        .unwrap();
    scene.draw_with(&test, &pipeline, |_| {});
    let pixels = scene.pixels();
    assert_eq!(pixel(&pixels, SIZE / 2, SIZE / 2), INSIDE);
    assert_eq!(pixel(&pixels, 0, 0), [0; 4]);
    drop((pipeline, control, evaluation, scene));
    test.finish();
}
