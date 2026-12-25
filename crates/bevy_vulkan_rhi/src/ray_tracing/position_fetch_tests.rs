//! Device tests for position fetch: ray queries reading the hit triangle's
//! vertices from a structure built to allow it, and the build flag refused
//! without the feature.

use ash::vk;

use crate::accel::test_scene::{ray_device, ray_request, Scene, Tracer, BUILD};
use crate::accel::{build_sizes, AccelError, Level};
use crate::error::VulkanError;
use crate::test_support::test_device_with;

const POSITION_FETCH: &[u8] = include_bytes!("../test_shaders/position_fetch.comp.spv");
const DATA_ACCESS: vk::BuildAccelerationStructureFlagsKHR =
    vk::BuildAccelerationStructureFlagsKHR::from_raw(
        BUILD.as_raw() | vk::BuildAccelerationStructureFlagsKHR::ALLOW_DATA_ACCESS.as_raw(),
    );

#[test]
#[ignore = "needs a Vulkan device"]
fn ray_queries_fetch_the_hit_triangles_positions() {
    let mut request = ray_request();
    request
        .extensions
        .push(ash::khr::ray_tracing_position_fetch::NAME);
    request
        .features
        .enable::<vk::PhysicalDeviceRayTracingPositionFetchFeaturesKHR>(|f| {
            f.ray_tracing_position_fetch(true)
        });
    let Some(test) = test_device_with("ray_queries_fetch_the_hit_triangles_positions", &request)
    else {
        return;
    };
    let scene = Scene::new(&test);
    let (bottom, top) = scene.build_with(DATA_ACCESS);
    let tracer = Tracer::with_shader(&test, &scene, &top, POSITION_FETCH).unwrap();
    scene.run(|recorder| {
        // SAFETY: the structures were built by the last submission, which
        // the host waited for.
        unsafe { tracer.trace(recorder, &scene.hits) };
    });
    assert_eq!(scene.hits(), [110, 0, 110, 0]);
    drop((tracer, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn data_access_needs_position_fetch() {
    let Some(test) = ray_device("data_access_needs_position_fetch") else {
        return;
    };
    let scene = Scene::new(&test);
    assert!(matches!(
        build_sizes(
            &test.device,
            Level::Bottom,
            DATA_ACCESS,
            &[scene.triangle()]
        ),
        Err(VulkanError::Accel(AccelError::FeatureNotEnabled(
            "rayTracingPositionFetch"
        )))
    ));
    drop(scene);
    test.finish();
}
