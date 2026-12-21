//! Device tests for extended dynamic state 3, line stipple and depth bias
//! control: pipelines that leave that state to recording, the setters,
//! and their refusals.

use alloc::sync::Arc;
use core::ffi::CStr;
use core::time::Duration;

use ash::vk;
use ash::vk::DynamicState as S;

use super::triangle_scene::{area, pixel, viewport, TriangleScene, SIZE};
use super::{Pipeline, PipelineError};
use crate::capabilities::query::DeviceSupport;
use crate::commands::{CommandError, CommandList, CommandPool, DepthBias2, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::queue_selection::QueueRole;
use crate::test_support::{probe_support, skip, test_device, test_device_with, TestDevice};

type Eds3Features = vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT<'static>;

/// The rasterization and blend states the first test leaves dynamic.
const RASTER_STATES: [S; 15] = [
    S::TESSELLATION_DOMAIN_ORIGIN_EXT,
    S::DEPTH_CLAMP_ENABLE_EXT,
    S::POLYGON_MODE_EXT,
    S::RASTERIZATION_SAMPLES_EXT,
    S::SAMPLE_MASK_EXT,
    S::ALPHA_TO_COVERAGE_ENABLE_EXT,
    S::ALPHA_TO_ONE_ENABLE_EXT,
    S::LOGIC_OP_ENABLE_EXT,
    S::COLOR_BLEND_ENABLE_EXT,
    S::COLOR_BLEND_EQUATION_EXT,
    S::COLOR_WRITE_MASK_EXT,
    S::LINE_RASTERIZATION_MODE_EXT,
    S::LINE_STIPPLE_ENABLE_EXT,
    S::LINE_STIPPLE_KHR,
    S::DEPTH_BIAS,
];

/// The conservative rasterization and NVIDIA states the second test
/// leaves dynamic.
const COVERAGE_STATES: [S; 12] = [
    S::CONSERVATIVE_RASTERIZATION_MODE_EXT,
    S::EXTRA_PRIMITIVE_OVERESTIMATION_SIZE_EXT,
    S::VIEWPORT_W_SCALING_ENABLE_NV,
    S::VIEWPORT_SWIZZLE_NV,
    S::COVERAGE_TO_COLOR_ENABLE_NV,
    S::COVERAGE_TO_COLOR_LOCATION_NV,
    S::COVERAGE_MODULATION_MODE_NV,
    S::COVERAGE_MODULATION_TABLE_ENABLE_NV,
    S::COVERAGE_MODULATION_TABLE_NV,
    S::COVERAGE_REDUCTION_MODE_NV,
    S::REPRESENTATIVE_FRAGMENT_TEST_ENABLE_NV,
    S::SHADING_RATE_IMAGE_ENABLE_NV,
];

/// What the device offers, or `None` with a skip line unless it offers
/// every extension and feature named.
fn support_for(
    test_name: &'static str,
    extensions: &[&CStr],
    features: &[&str],
) -> Option<DeviceSupport> {
    let support = probe_support(test_name)?;
    let offered = support.extension_names();
    if let Some(missing) = extensions.iter().find(|name| !offered.contains(name)) {
        skip(test_name, &format_args!("no {}", missing.to_string_lossy()));
        return None;
    }
    if let Some(missing) = features.iter().find(|name| !support.features.is_on(name)) {
        skip(test_name, &format_args!("no {missing}"));
        return None;
    }
    Some(support)
}

/// A request for `extensions` with every EDS3 feature the device offers.
fn eds3_request(extensions: &[&'static CStr], support: &DeviceSupport) -> DeviceRequest {
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    let offered: Eds3Features = support.features.get().unwrap_or_default();
    request.features.enable(|_: Eds3Features| offered);
    request
}

/// Records `body` between bind and draw in the scene, then submits it.
fn draw_with(
    test: &TestDevice,
    scene: &TriangleScene,
    pipeline: &Arc<Pipeline>,
    body: impl FnOnce(&mut crate::commands::CommandRecorder<'_>),
) {
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "eds3").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh; `body` sets every state the pipeline
    // reads before the draw.
    unsafe {
        scene.begin(&mut recorder);
        recorder.bind_pipeline(pipeline);
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        body(&mut recorder);
        recorder.draw(3, 1, 0, 0).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    run(&timeline, recorder.finish().unwrap());
}

fn run(timeline: &Arc<QueueTimeline>, list: CommandList) {
    // SAFETY: no semaphores; the list orders its own work.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    timeline.maintain(usize::MAX);
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_with_eds3_raster_and_blend_state() {
    let name = "draws_with_eds3_raster_and_blend_state";
    let extensions = [
        ash::ext::extended_dynamic_state3::NAME,
        ash::khr::line_rasterization::NAME,
        ash::ext::depth_bias_control::NAME,
    ];
    let features = [
        "extendedDynamicState3TessellationDomainOrigin",
        "extendedDynamicState3DepthClampEnable",
        "extendedDynamicState3PolygonMode",
        "extendedDynamicState3RasterizationSamples",
        "extendedDynamicState3SampleMask",
        "extendedDynamicState3AlphaToCoverageEnable",
        "extendedDynamicState3AlphaToOneEnable",
        "extendedDynamicState3LogicOpEnable",
        "extendedDynamicState3ColorBlendEnable",
        "extendedDynamicState3ColorBlendEquation",
        "extendedDynamicState3ColorWriteMask",
        "extendedDynamicState3LineRasterizationMode",
        "extendedDynamicState3LineStippleEnable",
        "depthBiasControl",
        "logicOp",
        "alphaToOne",
        "depthClamp",
    ];
    let Some(support) = support_for(name, &extensions, &features) else {
        return;
    };
    let mut request = eds3_request(&extensions, &support);
    request
        .features
        .enable_core(|f| f.logic_op(true).alpha_to_one(true).depth_clamp(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceDepthBiasControlFeaturesEXT| f.depth_bias_control(true));
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .pipeline(&test, |state| state.dynamic_states = &RASTER_STATES)
        .unwrap();
    let equation = vk::ColorBlendEquationEXT {
        src_color_blend_factor: vk::BlendFactor::ONE,
        dst_color_blend_factor: vk::BlendFactor::ZERO,
        color_blend_op: vk::BlendOp::ADD,
        src_alpha_blend_factor: vk::BlendFactor::ONE,
        dst_alpha_blend_factor: vk::BlendFactor::ZERO,
        alpha_blend_op: vk::BlendOp::ADD,
    };
    let bias = DepthBias2 {
        constant: 0.0,
        clamp: 0.0,
        slope: 0.0,
        representation: vk::DepthBiasRepresentationEXT::LEAST_REPRESENTABLE_VALUE_FORMAT,
        exact: false,
    };
    let one = vk::SampleCountFlags::TYPE_1;
    draw_with(&test, &scene, &pipeline, |recorder| {
        recorder
            .set_tessellation_domain_origin(vk::TessellationDomainOrigin::UPPER_LEFT)
            .unwrap();
        recorder.set_depth_clamp_enable(false).unwrap();
        recorder.set_polygon_mode(vk::PolygonMode::FILL).unwrap();
        recorder.set_rasterization_samples(one).unwrap();
        recorder.set_sample_mask(one, &[u32::MAX]).unwrap();
        recorder.set_alpha_to_coverage_enable(false).unwrap();
        recorder.set_alpha_to_one_enable(false).unwrap();
        recorder.set_logic_op_enable(false).unwrap();
        recorder.set_color_blend_enable(0, &[false]).unwrap();
        recorder.set_color_blend_equation(0, &[equation]).unwrap();
        recorder
            .set_line_rasterization_mode(vk::LineRasterizationModeEXT::DEFAULT)
            .unwrap();
        recorder.set_line_stipple_enable(false).unwrap();
        recorder.set_line_stipple(1, u16::MAX).unwrap();
        recorder.set_depth_bias2(&bias).unwrap();
        assert_eq!(
            unset(recorder),
            Some(S::COLOR_WRITE_MASK_EXT),
            "the write mask is still unset"
        );
        let red_and_alpha = vk::ColorComponentFlags::R | vk::ColorComponentFlags::A;
        recorder.set_color_write_mask(0, &[red_and_alpha]).unwrap();
    });
    let output = scene.pixels();
    // The triangle is green, and the mask writes only red and alpha.
    assert_eq!(pixel(&output, SIZE / 2, SIZE / 2), [0, 0, 0, 255]);
    assert_eq!(pixel(&output, 0, 0), [0, 0, 0, 0]);
    drop((pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_with_eds3_coverage_state() {
    let name = "draws_with_eds3_coverage_state";
    let extensions = [
        ash::ext::extended_dynamic_state3::NAME,
        ash::ext::conservative_rasterization::NAME,
        ash::nv::viewport_swizzle::NAME,
        ash::nv::clip_space_w_scaling::NAME,
        ash::nv::framebuffer_mixed_samples::NAME,
        ash::nv::coverage_reduction_mode::NAME,
        ash::nv::fragment_coverage_to_color::NAME,
        ash::nv::representative_fragment_test::NAME,
        ash::nv::shading_rate_image::NAME,
    ];
    let features = [
        "extendedDynamicState3ConservativeRasterizationMode",
        "extendedDynamicState3ExtraPrimitiveOverestimationSize",
        "extendedDynamicState3ViewportWScalingEnable",
        "extendedDynamicState3ViewportSwizzle",
        "extendedDynamicState3CoverageToColorEnable",
        "extendedDynamicState3CoverageToColorLocation",
        "extendedDynamicState3CoverageModulationMode",
        "extendedDynamicState3CoverageModulationTableEnable",
        "extendedDynamicState3CoverageModulationTable",
        "extendedDynamicState3CoverageReductionMode",
        "extendedDynamicState3RepresentativeFragmentTestEnable",
        "extendedDynamicState3ShadingRateImageEnable",
    ];
    let Some(support) = support_for(name, &extensions, &features) else {
        return;
    };
    let Some(test) = test_device_with(name, &eds3_request(&extensions, &support)) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .pipeline(&test, |state| state.dynamic_states = &COVERAGE_STATES)
        .unwrap();
    let identity = vk::ViewportSwizzleNV {
        x: vk::ViewportCoordinateSwizzleNV::POSITIVE_X,
        y: vk::ViewportCoordinateSwizzleNV::POSITIVE_Y,
        z: vk::ViewportCoordinateSwizzleNV::POSITIVE_Z,
        w: vk::ViewportCoordinateSwizzleNV::POSITIVE_W,
    };
    draw_with(&test, &scene, &pipeline, |recorder| {
        recorder
            .set_conservative_rasterization_mode(vk::ConservativeRasterizationModeEXT::DISABLED)
            .unwrap();
        recorder
            .set_extra_primitive_overestimation_size(0.0)
            .unwrap();
        assert!(recorder
            .set_extra_primitive_overestimation_size(-1.0)
            .is_err());
        recorder.set_viewport_w_scaling_enable(false).unwrap();
        recorder.set_viewport_swizzle(0, &[identity]).unwrap();
        recorder.set_coverage_to_color_enable(false).unwrap();
        recorder.set_coverage_to_color_location(0).unwrap();
        recorder
            .set_coverage_modulation_mode(vk::CoverageModulationModeNV::NONE)
            .unwrap();
        recorder
            .set_coverage_modulation_table_enable(false)
            .unwrap();
        recorder.set_coverage_modulation_table(&[1.0]).unwrap();
        recorder
            .set_coverage_reduction_mode(vk::CoverageReductionModeNV::MERGE)
            .unwrap();
        recorder
            .set_representative_fragment_test_enable(false)
            .unwrap();
        recorder.set_shading_rate_image_enable(false).unwrap();
    });
    let output = scene.pixels();
    assert_eq!(pixel(&output, SIZE / 2, SIZE / 2), [0, 255, 0, 255]);
    drop((pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_eds3_state_the_device_lacks() {
    let Some(test) = test_device("refuses_eds3_state_the_device_lacks") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    for (states, feature) in [
        (
            &[S::POLYGON_MODE_EXT][..],
            Some("extendedDynamicState3PolygonMode"),
        ),
        (&[S::LINE_STIPPLE_KHR][..], None),
    ] {
        let refused = scene.pipeline(&test, |state| state.dynamic_states = states);
        match feature {
            Some(name) => assert!(matches!(
                refused,
                Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(n))) if n == name
            )),
            None => assert!(matches!(
                refused,
                Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
            )),
        }
    }
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "eds3 refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let feature = |result: Result<(), VulkanError>| match result {
        Err(VulkanError::Command(CommandError::FeatureNotEnabled(name))) => Some(name),
        _ => None,
    };
    assert_eq!(
        feature(recorder.set_polygon_mode(vk::PolygonMode::FILL)),
        Some("extendedDynamicState3PolygonMode")
    );
    assert_eq!(
        feature(recorder.set_polygon_mode(vk::PolygonMode::LINE)),
        Some("fillModeNonSolid")
    );
    let bias = DepthBias2 {
        constant: 0.0,
        clamp: 0.0,
        slope: 0.0,
        representation: vk::DepthBiasRepresentationEXT::LEAST_REPRESENTABLE_VALUE_FORMAT,
        exact: false,
    };
    assert_eq!(
        feature(recorder.set_depth_bias2(&bias)),
        Some("depthBiasControl")
    );
    assert!(recorder.set_line_stipple(0, 1).is_err());
    assert!(matches!(
        recorder.set_line_stipple(1, 1),
        Err(VulkanError::Command(CommandError::NeedsExtension(_)))
    ));
    assert!(recorder.set_color_blend_enable(0, &[]).is_err());
    assert!(recorder
        .set_sample_mask(vk::SampleCountFlags::TYPE_1, &[])
        .is_err());
    run(&timeline, recorder.finish().unwrap());
    drop((pool, timeline, scene));
    test.finish();
}

/// The state a draw would find unset, without recording one.
fn unset(recorder: &mut crate::commands::CommandRecorder<'_>) -> Option<S> {
    // SAFETY: the draw is refused before it records, or the caller's state
    // is complete.
    match unsafe { recorder.draw(3, 1, 0, 0) } {
        Err(VulkanError::Command(CommandError::DynamicStateUnset(state))) => Some(state),
        _ => None,
    }
}
