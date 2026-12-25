//! Runs the atmosphere, which can't load on the noop backend, on a real device.
//!
//! Bevy asks the adapter what a texture format can be used for before it
//! loads the atmosphere plugin, and the noop adapter names no use. A real
//! device answers, and it needs no GPU: Mesa's lavapipe is a Vulkan driver
//! that renders on the processor. Everything else that the harness checks
//! works there as on the noop backend, since it reads `wgpu` and not the
//! driver.
//!
//! These tests are ignored unless they are asked for, since they need that
//! driver. CI runs them in the job `vulkan-device-tests`, through
//! `.github/scripts/vulkan-device-tests.sh`, which lets the Vulkan loader see
//! no other driver. A test never falls back to another device. Without the
//! driver it prints a line that starts with `SKIP:` and ends, and the script
//! fails on a skip that it doesn't expect. With `BEVY_VULKAN_DEVICE_TESTS=1`,
//! as the script sets it, the test fails by itself.
//!
//! The list of passes is exact, as on the noop backend. It is what Mesa's
//! driver gives in the versions 26.2.4 and 26.3.2. Where a driver offers a
//! feature more or less, Bevy takes another path, and the list has to be
//! made again.

extern crate alloc;

use alloc::collections::BTreeSet;

use bevy_asset::Assets;
use bevy_camera::Camera3d;
use bevy_core_pipeline::schedule::Core3d;
use bevy_ecs::entity::Entity;
use bevy_light::{
    atmosphere::ScatteringMedium, Atmosphere, AtmosphereEnvironmentMapLight, DirectionalLight,
};
use bevy_math::{UVec2, UVec3, Vec3};
use bevy_mesh::{Mesh, Mesh3d};
use bevy_pbr::{AtmosphereSettings, MeshMaterial3d, ScreenSpaceTransmission, StandardMaterial};
use bevy_render::{
    renderer::RenderAdapterInfo,
    view::{Msaa, ViewTarget},
};
use bevy_render_noop_tests::{software_render_creation, PassWork, RenderTestApp, ScheduleOrder};
use bevy_shape::Cuboid;
use bevy_transform::components::Transform;
use wgpu::DeviceType;

/// Set to `1`, it makes a missing driver fail these tests, as it does for the
/// device tests of the Vulkan crates.
const DEVICE_TESTS: &str = "BEVY_VULKAN_DEVICE_TESTS";

/// The app on a software Vulkan driver, or `None` after a line that says why
/// the test is skipped.
#[expect(
    clippy::print_stdout,
    reason = "CI's script for device tests reads SKIP lines from the tests' output"
)]
fn software_app(test_name: &str) -> Option<RenderTestApp> {
    let Some(renderer) = software_render_creation() else {
        let is_required = std::env::var(DEVICE_TESTS).as_deref() == Ok("1");
        assert!(
            !is_required,
            "{test_name}: Vulkan has no driver that renders on the processor"
        );
        println!("SKIP: {test_name}: no software Vulkan driver");
        return None;
    };
    let app = RenderTestApp::try_with_renderer(renderer, |_| {})
        .unwrap_or_else(|failure| panic!("{failure}"));
    let adapter = app.render_world().resource::<RenderAdapterInfo>();
    assert_eq!(
        adapter.device_type,
        DeviceType::Cpu,
        "{test_name}: Bevy chose {}, which is no software driver",
        adapter.name
    );
    Some(app)
}

/// The atmosphere's tables at a fraction of their default sizes. Rendering on
/// the processor is slow, and the passes are the same.
fn small_atmosphere() -> AtmosphereSettings {
    AtmosphereSettings {
        transmittance_lut_size: UVec2::new(64, 32),
        multiscattering_lut_size: UVec2::new(16, 16),
        sky_view_lut_size: UVec2::new(64, 32),
        aerial_view_lut_size: UVec3::new(16, 16, 16),
        ..Default::default()
    }
}

/// An atmosphere and a camera that sees it. The camera has no multisampling,
/// which costs time on the processor, so the sky's shader is compiled only
/// for one sample.
fn spawn_atmosphere_and_camera(app: &mut RenderTestApp) -> Entity {
    let target = app.render_target();
    let world = app.main_world_mut();
    let medium = world
        .resource_mut::<Assets<ScatteringMedium>>()
        .add(ScatteringMedium::earth(16, 16));
    world.spawn(Atmosphere::earth(medium));
    let place = Transform::from_xyz(0.0, 3.0, 8.0).looking_at(Vec3::ZERO, Vec3::Y);
    let camera = (Camera3d::default(), target, Msaa::Off, place);
    world.spawn((camera, small_atmosphere())).id()
}

/// A sun, an opaque box and one of glass, which shows what is behind it.
fn spawn_boxes_under_the_sun(app: &mut RenderTestApp) {
    let world = app.main_world_mut();
    let mesh = world.resource_mut::<Assets<Mesh>>().add(Cuboid::default());
    let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
    let opaque = materials.add(StandardMaterial::default());
    let glass = materials.add(StandardMaterial {
        specular_transmission: 0.9,
        ..Default::default()
    });
    world.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(opaque)));
    world.spawn((
        Mesh3d(mesh),
        MeshMaterial3d(glass),
        Transform::from_xyz(2.0, 0.0, 0.0),
    ));
    world.spawn((
        DirectionalLight::default(),
        Transform::from_xyz(2.0, 6.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

/// The sky, the tables it is made from, the environment map that is made of
/// it and filtered, and the two boxes: the opaque one, and the one of glass
/// in the transmissive pass. The boxes are drawn indirectly, so their lines
/// say that something is drawn, and not what.
const ATMOSPHERE_SCENE: &[PassWork<'static>] = &[
    ("atmosphere_luts", 1, 4, 0),
    ("bin unpacking", 1, 1, 0),
    ("clustering Z slicing pass", 1, 1, 0),
    ("clustering allocation global pass", 1, 1, 0),
    ("clustering allocation local pass", 1, 1, 0),
    ("clustering count pass", 1, 1, 0),
    ("clustering populate pass", 1, 1, 0),
    ("early_mesh_preprocessing", 1, 2, 0),
    ("environment_pass", 1, 1, 0),
    ("lightprobe_copy", 1, 1, 0),
    ("lightprobe_downsampling_first_pass", 1, 1, 0),
    ("lightprobe_downsampling_second_pass", 1, 1, 0),
    ("lightprobe_irradiance_map", 1, 1, 0),
    ("lightprobe_radiance_map", 1, 8, 0),
    ("main_indirect_parameters_building", 1, 4, 0),
    ("main_opaque_pass_3d", 1, 1, 0),
    ("main_transmissive_pass_3d", 1, 1, 0),
    ("render_sky", 1, 1, 1),
    ("tonemapping", 1, 1, 1),
    ("ui", 1, 0, 0),
    ("uniform allocation", 1, 1, 0),
    ("upscaling", 1, 1, 1),
];

#[test]
#[ignore = "requires a software Vulkan driver"]
fn a_scene_with_an_atmosphere_renders() {
    let Some(mut app) = software_app("a_scene_with_an_atmosphere_renders") else {
        return;
    };
    let camera = spawn_atmosphere_and_camera(&mut app);
    let lit_by_the_sky = (
        AtmosphereEnvironmentMapLight::default(),
        ScreenSpaceTransmission::default(),
    );
    app.main_world_mut()
        .entity_mut(camera)
        .insert(lit_by_the_sky);
    spawn_boxes_under_the_sun(&mut app);

    app.settle();

    app.assert_passes(ATMOSPHERE_SCENE);
}

#[test]
#[ignore = "requires a software Vulkan driver"]
fn the_sky_is_drawn_between_the_opaque_and_the_transparent_pass() {
    let test_name = "the_sky_is_drawn_between_the_opaque_and_the_transparent_pass";
    let Some(mut app) = software_app(test_name) else {
        return;
    };
    // The startup schedule creates what the passes ask for when the schedule is built.
    app.frame();
    let world = app.render_world_mut();
    let order = ScheduleOrder::of(world, Core3d);
    let target = world
        .component_id::<ViewTarget>()
        .expect("a pass that was just built reads the view target");

    let passes: Vec<&str> = order
        .readers_in_order(target)
        .into_iter()
        .map(|pass| pass.short_name.as_str())
        .collect();
    let place = |name: &str| {
        let place = passes.iter().position(|pass| *pass == name);
        place.unwrap_or_else(|| panic!("no pass `{name}` among {passes:?}"))
    };
    let open_with_the_sky: Vec<(&str, &str)> = order
        .unordered_readers(target)
        .into_iter()
        .map(|(first, second)| (first.short_name.as_str(), second.short_name.as_str()))
        .filter(|(first, second)| *first == "render_sky" || *second == "render_sky")
        .map(|(first, second)| (first.min(second), first.max(second)))
        .collect();

    assert!(place("main_opaque_pass_3d") < place("render_sky"));
    assert!(place("render_sky") < place("main_transparent_pass_3d"));
    // The one pair that the pass order test of the noop backend can't see. A
    // transmissive mesh shows a copy of what was drawn before it, so whether
    // the sky is in that copy depends on which of the two runs first.
    assert_eq!(
        open_with_the_sky,
        [("main_transmissive_pass_3d", "render_sky")]
    );
}

#[test]
#[ignore = "requires a software Vulkan driver"]
fn the_environment_map_of_the_atmosphere_leaves_only_what_is_known() {
    let test_name = "the_environment_map_of_the_atmosphere_leaves_only_what_is_known";
    let Some(mut app) = software_app(test_name) else {
        return;
    };
    let camera = spawn_atmosphere_and_camera(&mut app);
    app.settle();
    let before = app.render_components(camera);

    let mut main_camera = app.main_world_mut().entity_mut(camera);
    main_camera.insert(AtmosphereEnvironmentMapLight::default());
    app.settle();
    let with = app.render_components(camera);
    let mut main_camera = app.main_world_mut().entity_mut(camera);
    main_camera.remove::<AtmosphereEnvironmentMapLight>();
    app.settle();
    let after = app.render_components(camera);

    let added: BTreeSet<&String> = with.difference(&before).collect();
    let left: Vec<&str> = after.difference(&before).map(String::as_str).collect();
    assert!(
        !added.is_empty(),
        "the light adds nothing, so nothing is checked"
    );
    // The light works through `GeneratedEnvironmentMapLight`. Its prepare
    // systems put these two on the view, and its `Target` names neither, so
    // the textures and bind groups of the filter stay alive.
    assert_eq!(
        left,
        ["GeneratorBindGroups", "IntermediateTextures"],
        "while the light was there, the view also had {added:?}"
    );
}
