//! Tests for the rules on primitive assembly, multiview, dual-source
//! blending and depth bounds.

use ash::vk;

use super::graphics_check::{check_part_state, check_state, GraphicsLimits};
use super::graphics_check_tests::{limits, targets};
use super::test_modules::empty_stage;
use super::triangle_scene::TriangleScene;
use super::{
    Blend, BlendComponent, ColorTarget, GraphicsState, PipelineError, Primitive, ShaderStage,
    Tessellation, ALL_PARTS,
};
use crate::device::vulkan_1_1_properties;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::test_support::{test_device, test_device_offering};

type Parts = vk::GraphicsPipelineLibraryFlagsEXT;
type Stage = vk::ShaderStageFlags;
type Topology = vk::PrimitiveTopology;

const OUT_OF_BOUNDS: &str =
    "depth bounds are between 0 and 1 without VK_EXT_depth_range_unrestricted";

fn stages() -> [ShaderStage<'static>; 2] {
    [empty_stage(Stage::VERTEX), empty_stage(Stage::FRAGMENT)]
}

/// Checks `state` needs `feature`, which `enable` turns on.
fn assert_needs(
    state: &GraphicsState<'_>,
    base: &GraphicsLimits,
    feature: &'static str,
    enable: impl FnOnce(&mut GraphicsLimits),
) {
    assert_eq!(
        check_state(state, base),
        Err(PipelineError::FeatureNotEnabled(feature))
    );
    let mut enabled = base.clone();
    enable(&mut enabled);
    assert_eq!(check_state(state, &enabled), Ok(()), "{feature}");
}

#[test]
fn restarting_lists_needs_their_features() {
    let stages = stages();
    let assembled = |topology, restart| {
        let mut state = GraphicsState::new(&stages, targets());
        state.primitive = Primitive { topology, restart };
        state
    };
    let strip = assembled(Topology::TRIANGLE_STRIP, true);
    assert_eq!(check_state(&strip, &limits()), Ok(()));
    for topology in [
        Topology::POINT_LIST,
        Topology::LINE_LIST,
        Topology::TRIANGLE_LIST,
    ] {
        assert_needs(
            &assembled(topology, true),
            &limits(),
            "primitiveTopologyListRestart",
            |limits| limits.list_restart = true,
        );
    }
    assert_needs(
        &assembled(Topology::LINE_STRIP_WITH_ADJACENCY, false),
        &limits(),
        "geometryShader",
        |limits| limits.features.geometry_shader = vk::TRUE,
    );
    let restarted = assembled(Topology::TRIANGLE_LIST, true);
    let without_input = ALL_PARTS & !Parts::VERTEX_INPUT_INTERFACE;
    assert_eq!(
        check_part_state(&restarted, &limits(), without_input),
        Ok(())
    );
}

#[test]
fn vertex_input_libraries_assemble_beside_a_mesh_stage() {
    let mesh = [empty_stage(Stage::MESH_EXT)];
    let mut state = GraphicsState::new(&mesh, targets());
    state.primitive.restart = true;
    let mut meshes = limits();
    meshes.mesh_shader = true;
    assert_eq!(check_state(&state, &meshes), Ok(()), "no vertex input");
    assert_eq!(
        check_part_state(&state, &meshes, Parts::VERTEX_INPUT_INTERFACE),
        Err(PipelineError::FeatureNotEnabled(
            "primitiveTopologyListRestart"
        ))
    );
}

#[test]
fn vertex_input_libraries_of_patches_need_tessellation() {
    let stages = stages();
    let mut state = GraphicsState::new(&stages, targets());
    state.primitive.topology = Topology::PATCH_LIST;
    let vertex_input = Parts::VERTEX_INPUT_INTERFACE;
    assert_eq!(
        check_part_state(&state, &limits(), vertex_input),
        Err(PipelineError::FeatureNotEnabled("tessellationShader"))
    );
    let mut tessellating = limits();
    tessellating.features.tessellation_shader = vk::TRUE;
    assert_eq!(
        check_part_state(&state, &tessellating, vertex_input),
        Ok(())
    );
}

#[test]
fn restarting_patches_needs_its_feature() {
    let stages = [
        empty_stage(Stage::VERTEX),
        empty_stage(Stage::TESSELLATION_CONTROL),
        empty_stage(Stage::TESSELLATION_EVALUATION),
    ];
    let mut state = GraphicsState::new(&stages, targets());
    state.tessellation = Some(Tessellation::new(3));
    state.primitive = Primitive {
        topology: Topology::PATCH_LIST,
        restart: true,
    };
    let mut tessellating = limits();
    tessellating.features.tessellation_shader = vk::TRUE;
    tessellating.max_tessellation_patch_size = 32;
    assert_needs(
        &state,
        &tessellating,
        "primitiveTopologyPatchListRestart",
        |limits| limits.patch_list_restart = true,
    );
    state.primitive.restart = false;
    state.targets.view_mask = 1;
    tessellating.multiview = true;
    assert_needs(
        &state,
        &tessellating,
        "multiviewTessellationShader",
        |limits| limits.multiview_limits.tessellation = true,
    );
}

#[test]
fn multiview_stages_need_their_features() {
    let mut viewed = limits();
    viewed.multiview = true;
    viewed.features.geometry_shader = vk::TRUE;
    viewed.mesh_shader = true;
    let geometry = [empty_stage(Stage::VERTEX), empty_stage(Stage::GEOMETRY)];
    let mut state = GraphicsState::new(&geometry, targets());
    assert_eq!(check_state(&state, &viewed), Ok(()), "one view");
    state.targets.view_mask = 0b11;
    assert_needs(&state, &viewed, "multiviewGeometryShader", |limits| {
        limits.multiview_limits.geometry = true;
    });

    let mesh = [empty_stage(Stage::MESH_EXT)];
    let mut state = GraphicsState::new(&mesh, targets());
    state.targets.view_mask = 0b11;
    viewed.multiview_limits.max_mesh_views = 2;
    assert_needs(&state, &viewed, "multiviewMeshShader", |limits| {
        limits.multiview_limits.mesh = true;
    });
    viewed.multiview_limits.mesh = true;
    state.targets.view_mask = 0b100;
    assert_eq!(
        check_state(&state, &viewed),
        Err(PipelineError::Limit {
            what: "maxMeshMultiviewViewCount",
            value: 3,
            max: 2,
        })
    );
}

#[test]
fn view_masks_stay_under_the_view_limit() {
    let stages = stages();
    let mut viewed = limits();
    viewed.multiview = true;
    let mut state = GraphicsState::new(&stages, targets());
    state.targets.view_mask = 1 << 5;
    assert_eq!(check_state(&state, &viewed), Ok(()));
    for (view_mask, value) in [(1 << 6, 7), (1 << 31, 32)] {
        state.targets.view_mask = view_mask;
        assert_eq!(
            check_state(&state, &viewed),
            Err(PipelineError::Limit {
                what: "maxMultiviewViewCount",
                value,
                max: 6,
            })
        );
    }
}

#[test]
fn second_source_factors_need_dual_source_blending() {
    let stages = stages();
    let over = BlendComponent {
        src: vk::BlendFactor::ONE,
        dst: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        op: vk::BlendOp::ADD,
    };
    let dual = BlendComponent {
        dst: vk::BlendFactor::ONE_MINUS_SRC1_COLOR,
        ..over
    };
    for (color, alpha) in [(dual, over), (over, dual)] {
        let colors = [ColorTarget {
            blend: Some(Blend { color, alpha }),
            ..targets().colors[0]
        }];
        let mut state = GraphicsState::new(&stages, targets());
        state.targets.colors = &colors;
        assert_needs(&state, &limits(), "dualSrcBlend", |limits| {
            limits.features.dual_src_blend = vk::TRUE;
        });
    }
}

#[test]
fn depth_bounds_stay_in_the_unit_range() {
    let stages = stages();
    let mut bounded = limits();
    bounded.features.depth_bounds = vk::TRUE;
    let mut state = GraphicsState::new(&stages, targets());
    for bounds in [(0.0, 1.0), (0.25, 0.25)] {
        state.depth_stencil.depth_bounds = Some(bounds);
        assert_eq!(check_state(&state, &bounded), Ok(()));
    }
    for bounds in [(-1.0, 1.0), (0.0, 2.0), (f32::NAN, 1.0)] {
        state.depth_stencil.depth_bounds = Some(bounds);
        assert_eq!(
            check_state(&state, &bounded),
            Err(PipelineError::Invalid(OUT_OF_BOUNDS)),
            "{bounds:?}"
        );
    }
    let mut unrestricted = bounded.clone();
    unrestricted.unrestricted_depth = true;
    state.depth_stencil.depth_bounds = Some((-1.0, 2.0));
    assert_eq!(check_state(&state, &unrestricted), Ok(()));
    state.dynamic_states = &[vk::DynamicState::DEPTH_BOUNDS];
    assert_eq!(check_state(&state, &bounded), Ok(()));
}

#[test]
fn depth_bounds_are_in_order() {
    let stages = stages();
    let mut unrestricted = limits();
    unrestricted.features.depth_bounds = vk::TRUE;
    unrestricted.unrestricted_depth = true;
    let mut state = GraphicsState::new(&stages, targets());
    for bounds in [(0.75, 0.25), (2.0, 1.0), (f32::NAN, 1.0), (0.0, f32::NAN)] {
        state.depth_stencil.depth_bounds = Some(bounds);
        state.dynamic_states = &[];
        assert_eq!(
            check_state(&state, &unrestricted),
            Err(PipelineError::Invalid(
                "the lower depth bound is at most the upper one"
            )),
            "{bounds:?}"
        );
        state.dynamic_states = &[vk::DynamicState::DEPTH_BOUNDS];
        assert_eq!(check_state(&state, &unrestricted), Ok(()), "{bounds:?}");
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_refuse_list_restart_and_views_past_the_limit() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    let test_name = "pipelines_refuse_list_restart_and_views_past_the_limit";
    let Some(test) = test_device_offering(test_name, &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let restarted = scene.pipeline(&test, |state| state.primitive.restart = true);
    assert!(
        matches!(
            restarted,
            Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
                "primitiveTopologyListRestart"
            )))
        ),
        "{restarted:?}"
    );
    let max_views = vulkan_1_1_properties(&test.device).max_multiview_view_count;
    if let Some(past) = 1_u32.checked_shl(max_views) {
        let viewed = scene.pipeline(&test, |state| state.targets.view_mask = past);
        assert!(
            matches!(
                viewed,
                Err(VulkanError::Pipeline(PipelineError::Limit { max, .. })) if max == max_views
            ),
            "{viewed:?}"
        );
    }
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_restart_lists_with_the_feature() {
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::primitive_topology_list_restart::NAME],
        ..DeviceRequest::default()
    };
    request.features.enable(
        |f: vk::PhysicalDevicePrimitiveTopologyListRestartFeaturesEXT| {
            f.primitive_topology_list_restart(true)
        },
    );
    let test_name = "pipelines_restart_lists_with_the_feature";
    let Some(test) = test_device_offering(test_name, &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |state| state.primitive.restart = true);
    drop((pipeline.unwrap(), scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_refuse_depth_bounds_past_the_unit_range() {
    let test_name = "pipelines_refuse_depth_bounds_past_the_unit_range";
    let mut request = DeviceRequest::default();
    request.features.enable_core(|f| f.depth_bounds(true));
    let Some(test) = test_device_offering(test_name, &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let bounded = |bounds| {
        scene.pipeline(&test, |state| {
            state.depth_stencil.depth_bounds = Some(bounds);
        })
    };
    let refused = bounded((-1.0, 2.0));
    assert!(
        matches!(
            refused,
            Err(VulkanError::Pipeline(PipelineError::Invalid(OUT_OF_BOUNDS)))
        ),
        "{refused:?}"
    );
    drop((bounded((0.0, 1.0)).unwrap(), scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_refuse_adjacency_without_geometry_shaders() {
    let Some(test) = test_device("pipelines_refuse_adjacency_without_geometry_shaders") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let refused = scene.pipeline(&test, |state| {
        state.primitive.topology = Topology::LINE_LIST_WITH_ADJACENCY;
    });
    assert!(
        matches!(
            refused,
            Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
                "geometryShader"
            )))
        ),
        "{refused:?}"
    );
    drop(scene);
    test.finish();
}
