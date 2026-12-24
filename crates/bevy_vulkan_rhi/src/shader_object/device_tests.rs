//! Device tests for shader objects: separate and linked shaders that draw,
//! shaders remade from their binaries, and the refusals.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;
use ash::vk::DynamicState as S;
use ash::vk::ShaderStageFlags as Stage;

use super::{ShaderBinary, ShaderObject, ShaderObjectCode, ShaderObjectDesc};
use crate::commands::{CommandError, CommandPool, CommandRecorder, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::triangle_scene::{
    area, pixel, submit_and_wait, viewport, TriangleScene, ATTRIBUTES, BINDINGS, INSIDE, SIZE,
};
use crate::pipeline::{spirv_words, PipelineError, VertexInput};
use crate::queue_selection::QueueRole;
use crate::test_fixture::assert_refused;
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

const VERTEX: &[u8] = include_bytes!("../test_shaders/triangle.vert.spv");
const FRAGMENT: &[u8] = include_bytes!("../test_shaders/triangle.frag.spv");

/// A device with `shaderObject` and none of the dynamic state extensions,
/// whose setters it brings along.
pub(super) fn shader_object_device(test_name: &'static str) -> Option<TestDevice> {
    shader_object_device_with(test_name, &[])
}

/// The same, with `more` extensions on too.
fn shader_object_device_with(
    test_name: &'static str,
    more: &[&'static CStr],
) -> Option<TestDevice> {
    let mut extensions = vec![ash::ext::shader_object::NAME];
    extensions.extend(more);
    support_for(test_name, &extensions, &["shaderObject"])?;
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    request
        .features
        .enable(|f: vk::PhysicalDeviceShaderObjectFeaturesEXT| f.shader_object(true));
    test_device_with(test_name, &request)
}

/// The triangle's two stages, from SPIR-V, the vertex stage followed by
/// the fragment stage.
fn descs<'a>(
    scene: &'a TriangleScene,
    vertex: &'a [u32],
    fragment: &'a [u32],
) -> [ShaderObjectDesc<'a>; 2] {
    [
        ShaderObjectDesc::new(
            "triangle.vert",
            Stage::VERTEX,
            ShaderObjectCode::Spirv(vertex),
            &scene.layout,
        )
        .followed_by(Stage::FRAGMENT),
        ShaderObjectDesc::new(
            "triangle.frag",
            Stage::FRAGMENT,
            ShaderObjectCode::Spirv(fragment),
            &scene.layout,
        ),
    ]
}

/// A shader from a test shader's SPIR-V or a binary the driver made.
fn make(desc: &ShaderObjectDesc<'_>) -> Result<Arc<ShaderObject>, VulkanError> {
    // SAFETY: the code comes from `glslc` or from the driver.
    unsafe { ShaderObject::new(desc) }
}

/// The same for shaders made together.
fn make_linked(descs: &[ShaderObjectDesc<'_>]) -> Result<Vec<Arc<ShaderObject>>, VulkanError> {
    // SAFETY: as for `make`.
    unsafe { ShaderObject::linked(descs) }
}

/// Sets every state the triangle's shaders read.
fn set_triangle_state(recorder: &mut CommandRecorder<'_>) -> Result<(), VulkanError> {
    recorder.set_viewports_with_count(&[viewport()])?;
    recorder.set_scissors_with_count(&[area()])?;
    recorder.set_rasterizer_discard_enable(false).unwrap();
    recorder.set_cull_mode(vk::CullModeFlags::NONE).unwrap();
    recorder
        .set_front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .unwrap();
    recorder.set_depth_test_enable(false).unwrap();
    recorder.set_depth_write_enable(false).unwrap();
    recorder.set_depth_bias_enable(false).unwrap();
    recorder.set_stencil_test_enable(false).unwrap();
    recorder
        .set_primitive_topology(vk::PrimitiveTopology::TRIANGLE_LIST)
        .unwrap();
    recorder.set_primitive_restart_enable(false).unwrap();
    recorder.set_polygon_mode(vk::PolygonMode::FILL)?;
    recorder.set_rasterization_samples(vk::SampleCountFlags::TYPE_1)?;
    recorder.set_sample_mask(vk::SampleCountFlags::TYPE_1, &[u32::MAX])?;
    recorder.set_alpha_to_coverage_enable(false)?;
    recorder.set_color_blend_enable(0, &[false])?;
    recorder.set_color_write_mask(0, &[vk::ColorComponentFlags::RGBA])?;
    recorder.set_vertex_input(&VertexInput {
        bindings: &BINDINGS,
        attributes: &ATTRIBUTES,
    })
}

/// Draws the triangle with `vertex` and `fragment` bound, and returns the
/// pixel at the target's center.
fn draw_center(
    test: &TestDevice,
    scene: &TriangleScene,
    vertex: &Arc<ShaderObject>,
    fragment: &Arc<ShaderObject>,
) -> [u8; 4] {
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "shader objects").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh, and every state the shaders read is set
    // before the draw.
    unsafe {
        scene.begin(&mut recorder);
        recorder
            .bind_shaders(&[
                (Stage::VERTEX, Some(vertex)),
                (Stage::FRAGMENT, Some(fragment)),
            ])
            .unwrap();
        set_triangle_state(&mut recorder).unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        recorder.draw(3, 1, 0, 0).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    pixel(&scene.pixels(), SIZE / 2, SIZE / 2)
}

fn words() -> (Vec<u32>, Vec<u32>) {
    (spirv_words(VERTEX).unwrap(), spirv_words(FRAGMENT).unwrap())
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_with_separate_and_linked_shader_objects() {
    let Some(test) = shader_object_device("draws_with_separate_and_linked_shader_objects") else {
        return;
    };
    let (vertex_words, fragment_words) = words();
    let separate_scene = TriangleScene::new(&test);
    let [vertex, fragment] = descs(&separate_scene, &vertex_words, &fragment_words);
    let vertex = make(&vertex).unwrap();
    let fragment = make(&fragment).unwrap();
    assert!(!vertex.is_linked());
    assert_eq!(
        draw_center(&test, &separate_scene, &vertex, &fragment),
        INSIDE
    );

    let linked_scene = TriangleScene::new(&test);
    let linked = make_linked(&descs(&linked_scene, &vertex_words, &fragment_words)).unwrap();
    assert_eq!(linked.len(), 2);
    assert!(linked.iter().all(|shader| shader.is_linked()));
    assert_eq!(linked[1].stage(), Stage::FRAGMENT);
    assert_eq!(
        draw_center(&test, &linked_scene, &linked[0], &linked[1]),
        INSIDE
    );
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn remakes_shaders_from_their_binaries() {
    let Some(test) = shader_object_device("remakes_shaders_from_their_binaries") else {
        return;
    };
    assert!(ShaderBinary::compatibility(&test.device).is_some());
    let (vertex_words, fragment_words) = words();
    let scene = TriangleScene::new(&test);
    let [vertex, fragment] = descs(&scene, &vertex_words, &fragment_words);
    let binaries = [
        make(&vertex).unwrap().binary().unwrap(),
        make(&fragment).unwrap().binary().unwrap(),
    ];
    assert!(binaries.iter().all(|binary| !binary.bytes().is_empty()));
    let copy = ShaderBinary::from_bytes(binaries[0].bytes());
    assert_eq!(copy.bytes(), binaries[0].bytes());
    let vertex = make(&ShaderObjectDesc {
        code: ShaderObjectCode::Binary(&copy),
        ..vertex
    })
    .unwrap();
    let fragment = make(&ShaderObjectDesc {
        code: ShaderObjectCode::Binary(&binaries[1]),
        ..fragment
    })
    .unwrap();
    assert_eq!(draw_center(&test, &scene, &vertex, &fragment), INSIDE);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_draws_missing_state_or_stages() {
    let Some(test) = shader_object_device("refuses_draws_missing_state_or_stages") else {
        return;
    };
    let (vertex_words, fragment_words) = words();
    let scene = TriangleScene::new(&test);
    let [vertex, fragment] = descs(&scene, &vertex_words, &fragment_words);
    let vertex = make(&vertex).unwrap();
    let fragment = make(&fragment).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh; nothing is drawn.
    unsafe {
        scene.begin(&mut recorder);
        recorder
            .bind_shaders(&[(Stage::VERTEX, Some(&vertex))])
            .unwrap();
        assert!(matches!(
            recorder.draw(3, 1, 0, 0),
            Err(VulkanError::Command(CommandError::Invalid(_)))
        ));
        recorder
            .bind_shaders(&[(Stage::FRAGMENT, Some(&fragment))])
            .unwrap();
        assert!(matches!(
            recorder.draw(3, 1, 0, 0),
            Err(VulkanError::Command(CommandError::DynamicStateUnset(
                S::VIEWPORT_WITH_COUNT
            )))
        ));
        set_triangle_state(&mut recorder).unwrap();
        recorder.set_color_blend_enable(0, &[false]).unwrap();
        // A pipeline bound in their place needs its own dynamic state, and
        // makes the rest static.
        let pipeline = scene.pipeline(&test, |_| {}).unwrap();
        recorder.bind_pipeline(&pipeline).unwrap();
        assert!(matches!(
            recorder.draw(3, 1, 0, 0),
            Err(VulkanError::Command(CommandError::DynamicStateUnset(
                S::VIEWPORT
            )))
        ));
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder.set_cull_mode(vk::CullModeFlags::NONE).unwrap();
        assert!(matches!(
            recorder.draw(3, 1, 0, 0),
            Err(VulkanError::Command(CommandError::DynamicStateStatic(
                S::CULL_MODE
            )))
        ));
        recorder.end_rendering();
    }
    recorder.finish().unwrap();
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_need_state_an_extension_adds() {
    let name = "draws_need_state_an_extension_adds";
    let added = [ash::ext::provoking_vertex::NAME];
    let Some(test) = shader_object_device_with(name, &added) else {
        return;
    };
    let (vertex_words, fragment_words) = words();
    let scene = TriangleScene::new(&test);
    let [vertex, fragment] = descs(&scene, &vertex_words, &fragment_words);
    let vertex = make(&vertex).unwrap();
    let fragment = make(&fragment).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "added state").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh, and every state the shaders read is set
    // before the draw that isn't refused.
    unsafe {
        scene.begin(&mut recorder);
        recorder
            .bind_shaders(&[
                (Stage::VERTEX, Some(&vertex)),
                (Stage::FRAGMENT, Some(&fragment)),
            ])
            .unwrap();
        set_triangle_state(&mut recorder).unwrap();
        assert_refused(
            recorder.draw(3, 1, 0, 0),
            CommandError::DynamicStateUnset(S::PROVOKING_VERTEX_MODE_EXT),
        );
        recorder
            .set_provoking_vertex_mode(vk::ProvokingVertexModeEXT::FIRST_VERTEX)
            .unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        recorder.draw(3, 1, 0, 0).unwrap();
        recorder.end_rendering();
    }
    recorder.set_logic_op(vk::LogicOp::COPY).unwrap();
    recorder.set_patch_control_points(3).unwrap();
    // Without its extension, the driver needn't have this setter.
    assert_refused(
        recorder.set_viewport_w_scaling_enable(false),
        CommandError::NeedsExtension("VK_NV_clip_space_w_scaling"),
    );
    recorder.finish().unwrap();
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_shaders_and_binds_that_break_the_rules() {
    let Some(test) = shader_object_device("refuses_shaders_and_binds_that_break_the_rules") else {
        return;
    };
    let (vertex_words, fragment_words) = words();
    let scene = TriangleScene::new(&test);
    let [vertex, fragment] = descs(&scene, &vertex_words, &fragment_words);
    let invalid = |result: Result<_, VulkanError>| {
        matches!(
            result,
            Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
        )
    };
    assert!(invalid(
        make(&fragment.followed_by(Stage::VERTEX)).map(drop)
    ));
    assert!(matches!(
        make(&vertex.followed_by(Stage::GEOMETRY)),
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
            "geometryShader"
        )))
    ));
    assert!(invalid(make_linked(&[vertex, vertex]).map(drop)));
    let followed_by_nothing = vertex.followed_by(Stage::empty());
    let unnamed = make_linked(&[followed_by_nothing, fragment]);
    assert!(invalid(unnamed.map(drop)));
    let vertex = make(&vertex).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "bind refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    assert!(invalid(
        recorder.bind_shaders(&[(Stage::FRAGMENT, Some(&vertex))])
    ));
    assert!(invalid(
        recorder.bind_shaders(&[(Stage::VERTEX, None), (Stage::VERTEX, None)])
    ));
    let nothing = recorder.bind_shaders(&[]);
    assert!(
        matches!(
            nothing,
            Err(VulkanError::Pipeline(PipelineError::Invalid(
                "bind at least one stage"
            )))
        ),
        "{nothing:?}"
    );
    assert!(matches!(
        recorder.bind_shaders(&[(Stage::TESSELLATION_CONTROL, None)]),
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
            "tessellationShader"
        )))
    ));
    recorder.finish().unwrap();
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_shader_objects_the_device_lacks() {
    let Some(test) = test_device("refuses_shader_objects_the_device_lacks") else {
        return;
    };
    let (vertex_words, fragment_words) = words();
    let scene = TriangleScene::new(&test);
    let [vertex, _] = descs(&scene, &vertex_words, &fragment_words);
    assert!(matches!(
        make(&vertex),
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
            "shaderObject"
        )))
    ));
    assert!(ShaderBinary::compatibility(&test.device).is_none());
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_that_discard_need_no_state_for_fragments() {
    let Some(test) = shader_object_device("draws_that_discard_need_no_state_for_fragments") else {
        return;
    };
    let (vertex_words, fragment_words) = words();
    let scene = TriangleScene::new(&test);
    let [vertex, _] = descs(&scene, &vertex_words, &fragment_words);
    let vertex = make(&vertex).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "discards").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh, and every state that a draw without
    // rasterization reads is set before it.
    unsafe {
        scene.begin(&mut recorder);
        recorder
            .bind_shaders(&[(Stage::VERTEX, Some(&vertex)), (Stage::FRAGMENT, None)])
            .unwrap();
        recorder.set_viewports_with_count(&[viewport()]).unwrap();
        recorder.set_scissors_with_count(&[area()]).unwrap();
        recorder
            .set_primitive_topology(vk::PrimitiveTopology::TRIANGLE_LIST)
            .unwrap();
        recorder.set_primitive_restart_enable(false).unwrap();
        recorder
            .set_vertex_input(&VertexInput {
                bindings: &BINDINGS,
                attributes: &ATTRIBUTES,
            })
            .unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        recorder.set_rasterizer_discard_enable(false).unwrap();
        assert!(matches!(
            recorder.draw(3, 1, 0, 0),
            Err(VulkanError::Command(CommandError::DynamicStateUnset(_)))
        ));
        recorder.set_rasterizer_discard_enable(true).unwrap();
        recorder.draw(3, 1, 0, 0).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    assert_ne!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), INSIDE);
    test.finish();
}
