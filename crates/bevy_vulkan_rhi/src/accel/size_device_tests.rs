//! Device tests for the builds a size query refuses. Recorded builds ask
//! for their sizes too, so they refuse the same ones.

use ash::vk;

use super::test_scene::{ray_device, Scene, BUILD};
use super::{build_sizes, AccelError, BufferSlice, Geometry, Level, Triangles};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::test_support::{test_device_with, TestDevice};

type Flags = vk::BuildAccelerationStructureFlagsKHR;

fn assert_refused(
    test: &TestDevice,
    (level, flags): (Level, Flags),
    geometry: Geometry<'_>,
    expected: AccelError,
) {
    let result = build_sizes(&test.device, level, flags, &[geometry]);
    assert!(
        matches!(&result, Err(VulkanError::Accel(error)) if *error == expected),
        "{result:?} isn't {expected:?}"
    );
}

fn scene_triangles(scene: &Scene) -> Triangles<'_> {
    let Geometry::Triangles(triangles) = scene.triangle() else {
        unreachable!("the scene's geometry is a triangle");
    };
    triangles
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_need_geometry_that_suits_the_level() {
    let Some(test) = ray_device("sizes_need_geometry_that_suits_the_level") else {
        return;
    };
    let scene = Scene::new(&test);
    assert_refused(
        &test,
        (Level::Top, BUILD),
        scene.triangle(),
        AccelError::Invalid("a top level holds one instances geometry"),
    );
    assert_refused(
        &test,
        (Level::Bottom, BUILD),
        scene.instance_geometry(),
        AccelError::Invalid("instances belong in a top level"),
    );
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_need_the_feature_as_well_as_the_extension() {
    let mut request = DeviceRequest::default();
    request
        .extensions
        .push(ash::khr::acceleration_structure::NAME);
    request
        .features
        .enable::<vk::PhysicalDeviceVulkan12Features>(|f| f.buffer_device_address(true));
    let name = "sizes_need_the_feature_as_well_as_the_extension";
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let scene = Scene::new(&test);
    assert_refused(
        &test,
        (Level::Bottom, BUILD),
        scene.triangle(),
        AccelError::NotEnabled,
    );
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_need_flags_that_agree() {
    let Some(test) = ray_device("sizes_need_flags_that_agree") else {
        return;
    };
    let scene = Scene::new(&test);
    let cases = [
        (
            Flags::PREFER_FAST_TRACE | Flags::PREFER_FAST_BUILD,
            AccelError::Invalid("build flags don't contradict each other"),
        ),
        (
            Flags::MOTION_NV,
            AccelError::Invalid("build flags are ones known here"),
        ),
        (
            Flags::ALLOW_OPACITY_MICROMAP_UPDATE_EXT,
            AccelError::FeatureNotEnabled("micromap"),
        ),
    ];
    for (flags, expected) in cases {
        assert_refused(&test, (Level::Bottom, flags), scene.triangle(), expected);
    }
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_need_strides_and_formats_vulkan_reads() {
    let Some(test) = ray_device("sizes_need_strides_and_formats_vulkan_reads") else {
        return;
    };
    let scene = Scene::new(&test);
    let triangles = scene_triangles(&scene);
    let unaligned = |what, value, alignment| AccelError::Unaligned {
        what,
        value,
        alignment,
    };
    let cases = [
        (
            Geometry::Triangles(Triangles {
                stride: 13,
                ..triangles
            }),
            unaligned("vertex stride", 13, 4),
        ),
        (
            Geometry::Triangles(Triangles {
                format: vk::Format::D32_SFLOAT,
                ..triangles
            }),
            AccelError::Invalid("the vertex format is one the device builds from"),
        ),
        (
            Geometry::Aabbs {
                boxes: BufferSlice::whole(&scene.vertices),
                stride: 12,
                count: 1,
                flags: vk::GeometryFlagsKHR::OPAQUE,
            },
            unaligned("box stride", 12, 8),
        ),
    ];
    for (geometry, expected) in cases {
        assert_refused(&test, (Level::Bottom, BUILD), geometry, expected);
    }
    let shifted = Triangles {
        vertices: BufferSlice {
            buffer: &scene.vertices,
            offset: 2,
        },
        ..triangles
    };
    let result = build_sizes(
        &test.device,
        Level::Bottom,
        BUILD,
        &[Geometry::Triangles(shifted)],
    );
    assert!(
        matches!(
            result,
            Err(VulkanError::Accel(AccelError::Unaligned {
                what: "vertex address",
                alignment: 4,
                ..
            }))
        ),
        "{result:?}"
    );
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_need_geometry_flags_vulkan_defines() {
    let Some(test) = ray_device("sizes_need_geometry_flags_vulkan_defines") else {
        return;
    };
    let scene = Scene::new(&test);
    let undefined = Geometry::Triangles(Triangles {
        flags: vk::GeometryFlagsKHR::from_raw(1 << 8),
        ..scene_triangles(&scene)
    });
    assert_refused(
        &test,
        (Level::Bottom, BUILD),
        undefined,
        AccelError::Invalid("geometry flags are ones known here"),
    );
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_need_slices_that_start_in_their_buffer() {
    let Some(test) = ray_device("sizes_need_slices_that_start_in_their_buffer") else {
        return;
    };
    let scene = Scene::new(&test);
    for offset in [scene.vertices.size() + 4, u64::MAX - 3] {
        let vertices = BufferSlice {
            buffer: &scene.vertices,
            offset,
        };
        let geometry = Geometry::Triangles(Triangles {
            vertices,
            ..scene_triangles(&scene)
        });
        assert_refused(
            &test,
            (Level::Bottom, BUILD),
            geometry,
            AccelError::Invalid("a buffer slice starts by its buffer's end"),
        );
    }
    drop(scene);
    test.finish();
}
