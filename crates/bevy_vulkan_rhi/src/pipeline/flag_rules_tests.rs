//! Tests for the create flags each kind of pipeline takes.

use ash::vk::PipelineCreateFlags2KHR as F;

use super::compute_tests::{scale_layout, COMPUTE, SCALE};
use super::flag_rules::{check_asked_flags, check_no_null_stages, flag_features, PipelineKind};
use super::test_modules::test_module;
use super::triangle_scene::TriangleScene;
use super::{ComputePipelineDesc, GraphicsPipelineDesc, Pipeline, PipelineError, ShaderStage};
use crate::accel::test_scene::{Scene, BUILD};
use crate::accel::Level;
use crate::error::VulkanError;
use crate::pipeline::RayTracingPipelineDesc;
use crate::ray_tracing::test_pipeline::{bindings, desc, modules, ray_tracing_request, stages};
use crate::ray_tracing::ShaderGroup;
use crate::test_support::{test_device, test_device_with};

const KINDS: [PipelineKind; 4] = [
    PipelineKind::Compute,
    PipelineKind::Graphics,
    PipelineKind::GraphicsLibrary,
    PipelineKind::RayTracing,
];
const WRONG_KIND: PipelineError =
    PipelineError::Invalid("a create flag isn't one this kind of pipeline takes");

/// Which of [`KINDS`] take `flags` on a device with every feature.
fn takers(flags: F) -> Vec<PipelineKind> {
    KINDS
        .into_iter()
        .filter(|&kind| check_asked_flags(kind, flags, |_| true).is_ok())
        .collect()
}

#[test]
fn names_the_features_create_flags_need() {
    let cases = [
        (F::empty(), vec![]),
        (F::DISPATCH_BASE | F::DISABLE_OPTIMIZATION, vec![]),
        (F::RAY_TRACING_NO_NULL_MISS_SHADERS, vec![]),
        (
            F::FAIL_ON_PIPELINE_COMPILE_REQUIRED,
            vec!["pipelineCreationCacheControl"],
        ),
        (
            F::CAPTURE_STATISTICS | F::EARLY_RETURN_ON_FAILURE,
            vec!["pipelineCreationCacheControl", "pipelineExecutableInfo"],
        ),
        (
            F::CAPTURE_INTERNAL_REPRESENTATIONS,
            vec!["pipelineExecutableInfo"],
        ),
        (F::NO_PROTECTED_ACCESS_EXT, vec!["pipelineProtectedAccess"]),
        (F::DESCRIPTOR_BUFFER_EXT, vec!["descriptorBuffer"]),
        (
            F::COLOR_ATTACHMENT_FEEDBACK_LOOP_EXT,
            vec!["attachmentFeedbackLoopLayout"],
        ),
        (
            F::RAY_TRACING_SKIP_TRIANGLES,
            vec!["rayTraversalPrimitiveCulling"],
        ),
        (
            F::RAY_TRACING_SKIP_AABBS,
            vec!["rayTraversalPrimitiveCulling"],
        ),
        (
            F::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY,
            vec!["rayTracingPipelineShaderGroupHandleCaptureReplay"],
        ),
        (F::RAY_TRACING_OPACITY_MICROMAP_EXT, vec!["micromap"]),
        (F::RAY_TRACING_ALLOW_MOTION_NV, vec!["rayTracingMotionBlur"]),
    ];
    for (flags, features) in cases {
        assert_eq!(flag_features(flags), features, "{flags:?}");
    }
}

#[test]
fn a_flag_without_its_feature_is_refused() {
    let flags = F::CAPTURE_STATISTICS | F::NO_PROTECTED_ACCESS_EXT;
    let refused = check_asked_flags(PipelineKind::Compute, flags, |name| {
        name == "pipelineExecutableInfo"
    });
    let missing = PipelineError::FeatureNotEnabled("pipelineProtectedAccess");
    assert_eq!(refused, Err(missing));
}

#[test]
fn each_kind_takes_its_own_flags() {
    use PipelineKind::{Compute, Graphics, GraphicsLibrary, RayTracing};
    let cases = [
        (F::ALLOW_DERIVATIVES, KINDS.to_vec()),
        (F::FAIL_ON_PIPELINE_COMPILE_REQUIRED, KINDS.to_vec()),
        (F::DISPATCH_BASE, vec![Compute]),
        (F::INDIRECT_BINDABLE_NV, vec![Graphics, GraphicsLibrary]),
        (
            F::NO_PROTECTED_ACCESS_EXT,
            vec![Compute, Graphics, GraphicsLibrary],
        ),
        (
            F::RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT,
            vec![Compute, GraphicsLibrary, RayTracing],
        ),
        (F::RAY_TRACING_NO_NULL_MISS_SHADERS, vec![RayTracing]),
        (F::RAY_TRACING_ALLOW_MOTION_NV, vec![RayTracing]),
        (F::RAY_TRACING_OPACITY_MICROMAP_EXT, vec![RayTracing]),
        (F::LIBRARY, vec![]),
        (F::DERIVATIVE, vec![]),
        (F::DEFER_COMPILE_NV, vec![]),
        (F::from_raw(1 << 63), vec![]),
    ];
    for (flags, kinds) in cases {
        assert_eq!(takers(flags), kinds, "{flags:?}");
    }
}

#[test]
fn flags_that_contradict_each_other_are_refused() {
    let protection = F::NO_PROTECTED_ACCESS_EXT | F::PROTECTED_ACCESS_ONLY_EXT;
    assert_eq!(takers(protection), []);
    let skips = F::RAY_TRACING_SKIP_TRIANGLES | F::RAY_TRACING_SKIP_AABBS;
    assert_eq!(takers(skips), []);
}

#[test]
fn no_null_flags_need_the_stage_in_every_hit_group() {
    let any_hit = F::RAY_TRACING_NO_NULL_ANY_HIT_SHADERS;
    let closest_hit = F::RAY_TRACING_NO_NULL_CLOSEST_HIT_SHADERS;
    let triangles = |closest_hit, any_hit| ShaderGroup::Triangles {
        closest_hit,
        any_hit,
    };
    let boxes = ShaderGroup::Procedural {
        intersection: 3,
        closest_hit: Some(1),
        any_hit: None,
    };
    let general = ShaderGroup::General(0);
    let passes = |flags, groups: &[ShaderGroup]| check_no_null_stages(flags, groups).is_ok();
    let both = triangles(Some(1), Some(2));
    assert!(passes(any_hit | closest_hit, &[general, both]));
    assert!(passes(F::empty(), &[triangles(None, None), boxes]));
    assert!(passes(closest_hit, &[both, boxes]));
    assert!(!passes(any_hit, &[both, boxes]));
    assert!(!passes(closest_hit, &[triangles(None, Some(2))]));
}

fn refused_with<T: core::fmt::Debug>(made: &Result<T, VulkanError>, expected: PipelineError) {
    assert!(
        matches!(made, Err(VulkanError::Pipeline(error)) if *error == expected),
        "{made:?}"
    );
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn compute_pipelines_refuse_flags_that_arent_theirs() {
    let Some(test) = test_device("compute_pipelines_refuse_flags_that_arent_theirs") else {
        return;
    };
    let (layouts, layout) = scale_layout(&test);
    let module = test_module(&test.device, "scale", SCALE);
    let make = |flags| {
        Pipeline::compute(&ComputePipelineDesc {
            flags,
            ..ComputePipelineDesc::new("scale", &layout, ShaderStage::new(COMPUTE, &module))
        })
    };
    refused_with(
        &make(F::DERIVATIVE),
        PipelineError::Invalid("a pipeline has no base pipeline to derive from"),
    );
    refused_with(&make(F::RAY_TRACING_NO_NULL_MISS_SHADERS), WRONG_KIND);
    refused_with(
        &make(F::INDIRECT_BINDABLE_NV),
        PipelineError::Invalid("make indirectly bindable compute pipelines with compute_indirect"),
    );
    refused_with(
        &make(F::DESCRIPTOR_BUFFER_EXT),
        PipelineError::Invalid("DESCRIPTOR_BUFFER_EXT needs sets that live in descriptor buffers"),
    );
    make(F::DISPATCH_BASE | F::ALLOW_DERIVATIVES).unwrap();
    drop((module, layout, layouts));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn graphics_pipelines_refuse_flags_that_arent_theirs() {
    let Some(test) = test_device("graphics_pipelines_refuse_flags_that_arent_theirs") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let make = |flags| {
        scene.with_desc(
            &test,
            |_| {},
            |desc| Pipeline::graphics(&GraphicsPipelineDesc { flags, ..*desc }),
        )
    };
    refused_with(
        &make(F::LIBRARY),
        PipelineError::Invalid("make libraries with PipelineLibrary or RayTracingLibrary"),
    );
    refused_with(&make(F::DISPATCH_BASE), WRONG_KIND);
    make(F::DISABLE_OPTIMIZATION).unwrap();
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn ray_tracing_pipelines_have_the_stages_their_flags_promise() {
    let name = "ray_tracing_pipelines_have_the_stages_their_flags_promise";
    let Some(test) = test_device_with(name, &ray_tracing_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let bindings = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let stages = stages(&modules);
    let make = |flags| {
        Pipeline::ray_tracing(&RayTracingPipelineDesc {
            flags,
            ..desc(&bindings.layout, &stages)
        })
    };
    refused_with(
        &make(F::RAY_TRACING_NO_NULL_ANY_HIT_SHADERS),
        PipelineError::Invalid("NO_NULL_ANY_HIT_SHADERS needs an any hit stage in every hit group"),
    );
    refused_with(&make(F::DISPATCH_BASE), WRONG_KIND);
    make(F::RAY_TRACING_NO_NULL_CLOSEST_HIT_SHADERS).unwrap();
    drop((bindings, top, scene));
    test.finish();
}
