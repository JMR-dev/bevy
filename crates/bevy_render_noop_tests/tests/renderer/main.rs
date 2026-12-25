//! Runs the renderer on a scene of each kind and checks what a GPU isn't needed for.
//!
//! A scene passes if every frame is clean and its last frame did the scene's
//! work. Clean means that `wgpu` accepts every call, that no error is logged,
//! and that every pipeline that the scene asks for is created, so its shaders
//! compile and fit their bind groups. The work is the list of passes that
//! `wgpu` encoded, each with its numbers of draws and of instances: see
//! `expected.rs`.
//!
//! The lists are what tells a scene that draws from one that only prepares to.
//! Bevy skips a pass without a word when a view lacks something the pass asks
//! for, and a draw function may skip its item.

mod expected;

use bevy_anti_alias::{
    contrast_adaptive_sharpening::ContrastAdaptiveSharpening, fxaa::Fxaa, smaa::Smaa,
    taa::TemporalAntiAliasing,
};
use bevy_asset::{Assets, Handle};
use bevy_camera::{Camera2d, Camera3d, Hdr};
use bevy_color::Color;
use bevy_core_pipeline::{
    prepass::{DeferredPrepass, DepthPrepass, MotionVectorPrepass, NormalPrepass},
    schedule::{Core2d, Core3d},
};
use bevy_ecs::{
    bundle::Bundle,
    entity::Entity,
    schedule::{ScheduleLabel, Schedules},
};
use bevy_image::Image;
use bevy_light::{
    DirectionalLight, FogVolume, PointLight, SpotLight, VolumetricFog, VolumetricLight,
};
use bevy_material::{AlphaMode, OpaqueRendererMethod};
use bevy_math::Vec3;
use bevy_mesh::{Mesh, Mesh2d, Mesh3d, Meshable};
use bevy_pbr::{
    wireframe::Wireframe, DistanceFog, MeshMaterial3d, ScreenSpaceAmbientOcclusion,
    ScreenSpaceReflections, StandardMaterial,
};
use bevy_post_process::{
    auto_exposure::AutoExposure,
    bloom::Bloom,
    dof::DepthOfField,
    effect_stack::{ChromaticAberration, Vignette},
    motion_blur::MotionBlur,
};
use bevy_render::{
    batching::gpu_preprocessing::GpuPreprocessingSupport,
    material_bind_groups::material_uses_bindless_resources,
    renderer::{RenderDevice, RenderGraph},
    view::Msaa,
    ExtractSchedule, Render, RenderStartup,
};
use bevy_render_noop_tests::{DeviceProfile, RenderTestApp};
use bevy_shape::{Circle, Cuboid, Plane3d, Rectangle, Sphere};
use bevy_sprite::{Sprite, Text2d};
use bevy_sprite_render::{ColorMaterial, MeshMaterial2d, Wireframe2d};
use bevy_transform::components::Transform;
use bevy_ui::{
    widget::{ImageNode, Text},
    BackgroundColor, BorderColor, BoxShadow, Node, UiTargetCamera, Val,
};
use bevy_ui_render::extract_layout::ExtractedUiLayout;

fn spawn_camera_3d(app: &mut RenderTestApp, effects: impl Bundle) -> Entity {
    let target = app.render_target();
    let place = Transform::from_xyz(0.0, 3.0, 8.0).looking_at(Vec3::ZERO, Vec3::Y);
    let camera = (Camera3d::default(), target, place, effects);
    app.main_world_mut().spawn(camera).id()
}

fn spawn_camera_2d(app: &mut RenderTestApp, effects: impl Bundle) -> Entity {
    let target = app.render_target();
    app.main_world_mut().spawn((Camera2d, target, effects)).id()
}

fn add_mesh(app: &mut RenderTestApp, mesh: impl Into<Mesh>) -> Handle<Mesh> {
    app.main_world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(mesh)
}

fn add_material(app: &mut RenderTestApp, material: StandardMaterial) -> Handle<StandardMaterial> {
    let mut materials = app
        .main_world_mut()
        .resource_mut::<Assets<StandardMaterial>>();
    materials.add(material)
}

fn add_image(app: &mut RenderTestApp) -> Handle<Image> {
    app.main_world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::default())
}

/// A floor, a box that is blended and a ball that is cut out, so that each
/// way to draw a mesh has one. The floor's edges are drawn as lines too,
/// where the device can do that. And two crates of one mesh and one material,
/// which Bevy puts into one batch.
fn spawn_meshes_3d(app: &mut RenderTestApp, method: OpaqueRendererMethod) {
    let material = |alpha_mode| StandardMaterial {
        base_color: Color::srgba(0.8, 0.7, 0.6, 0.5),
        alpha_mode,
        opaque_render_method: method,
        ..Default::default()
    };
    let floor = (
        Mesh3d(add_mesh(app, Plane3d::default().mesh().size(10.0, 10.0))),
        MeshMaterial3d(add_material(app, material(AlphaMode::Opaque))),
        Wireframe,
    );
    let glass = (
        Mesh3d(add_mesh(app, Cuboid::default())),
        MeshMaterial3d(add_material(app, material(AlphaMode::Blend))),
        Transform::from_xyz(-1.0, 0.5, 0.0),
    );
    let cutout = (
        Mesh3d(add_mesh(app, Sphere::default())),
        MeshMaterial3d(add_material(app, material(AlphaMode::Mask(0.5)))),
        Transform::from_xyz(1.0, 0.5, 0.0),
    );
    let crate_mesh = add_mesh(app, Cuboid::default());
    let crate_material = add_material(app, material(AlphaMode::Opaque));
    let crates = [-3.0, 3.0].map(|x| {
        (
            Mesh3d(crate_mesh.clone()),
            MeshMaterial3d(crate_material.clone()),
            Transform::from_xyz(x, 0.5, -1.0),
        )
    });
    let world = app.main_world_mut();
    world.spawn(floor);
    world.spawn(glass);
    world.spawn(cutout);
    world.spawn_batch(crates);
}

/// One light of each kind, each with a shadow map.
fn spawn_lights(app: &mut RenderTestApp) {
    let above = Transform::from_xyz(2.0, 6.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y);
    let sun = DirectionalLight {
        shadow_maps_enabled: true,
        ..Default::default()
    };
    let lamp = PointLight {
        shadow_maps_enabled: true,
        ..Default::default()
    };
    let spot = SpotLight {
        shadow_maps_enabled: true,
        ..Default::default()
    };
    let world = app.main_world_mut();
    world.spawn((sun, above, VolumetricLight));
    world.spawn((lamp, above));
    world.spawn((spot, above));
}

#[test]
fn every_schedule_of_the_render_world_builds() {
    let mut app = RenderTestApp::new();
    // The startup schedule creates what other schedules' systems ask for when they are built.
    app.frame();
    let world = app.render_world_mut();
    let labels: Vec<_> = world
        .resource::<Schedules>()
        .iter()
        .map(|(_, schedule)| schedule.label())
        .collect();

    let failures: Vec<String> = labels
        .iter()
        .filter_map(|&label| {
            world.schedule_scope(label, |world, schedule| {
                let built = schedule.initialize(world);
                built
                    .err()
                    .map(|error| error.to_string(schedule.graph(), world))
            })
        })
        .collect();

    assert_eq!(failures, Vec::<String>::new());
    let expected = [
        Core2d.intern(),
        Core3d.intern(),
        ExtractSchedule.intern(),
        Render.intern(),
        RenderGraph.intern(),
        RenderStartup.intern(),
    ];
    for label in expected {
        assert!(
            labels.contains(&label),
            "{label:?} is missing among {labels:?}"
        );
    }
}

/// The names of the plugins that gave up on the app's device, sorted.
fn plugins_not_loaded(app: &RenderTestApp) -> Vec<&str> {
    let mut names: Vec<&str> = app
        .plugins_not_loaded()
        .iter()
        .filter_map(|warning| warning.split_whitespace().next())
        .collect();
    names.sort_unstable();
    names
}

fn gpu_preprocessing(app: &RenderTestApp) -> GpuPreprocessingSupport {
    *app.render_world().resource::<GpuPreprocessingSupport>()
}

/// Whether the device binds the material of the 3D scenes through binding
/// arrays, many materials to a bind group. The scenes' draws differ with it.
fn binds_standard_material_bindlessly(app: &RenderTestApp) -> bool {
    let device = app.render_world().resource::<RenderDevice>();
    material_uses_bindless_resources::<StandardMaterial>(device)
}

#[test]
fn the_default_device_loads_every_plugin_but_the_atmosphere() {
    let app = RenderTestApp::new();

    // The atmosphere can't load on the noop backend: see `DeviceProfile`.
    // `software_device.rs` tests it on a real device.
    assert_eq!(plugins_not_loaded(&app), ["AtmospherePlugin"]);
    assert!(
        gpu_preprocessing(&app).is_culling_supported(),
        "meshes should be culled on the GPU"
    );
    assert!(
        binds_standard_material_bindlessly(&app),
        "materials should be bound bindlessly, with the slab size of any platform"
    );
}

#[test]
fn a_device_without_optional_features_loads_what_webgpu_allows() {
    let app = RenderTestApp::on_device(&DeviceProfile::minimal(), |_| {});

    assert_eq!(
        plugins_not_loaded(&app),
        [
            "AtmospherePlugin",
            "ScreenSpaceAmbientOcclusionPlugin",
            "WireframePlugin"
        ]
    );
    let preprocessing = gpu_preprocessing(&app);
    assert!(
        preprocessing.is_available() && !preprocessing.is_culling_supported(),
        "meshes should be preprocessed on the GPU and culled on the CPU"
    );
    assert!(
        !binds_standard_material_bindlessly(&app),
        "each material should have a bind group of its own"
    );
}

/// Meshes of each kind under lights of each kind, with shadows.
fn settle_lit_3d_scene(app: &mut RenderTestApp) {
    spawn_camera_3d(app, ());
    spawn_meshes_3d(app, OpaqueRendererMethod::Forward);
    spawn_lights(app);

    app.settle();
}

#[test]
fn a_lit_3d_scene_renders() {
    let mut app = RenderTestApp::new();

    settle_lit_3d_scene(&mut app);

    app.assert_passes(expected::LIT_3D);
}

#[test]
fn a_lit_3d_scene_renders_on_a_device_without_optional_features() {
    let mut app = RenderTestApp::on_device(&DeviceProfile::minimal(), |_| {});

    settle_lit_3d_scene(&mut app);

    app.assert_passes(expected::LIT_3D_ON_A_MINIMAL_DEVICE);
}

#[test]
fn a_3d_scene_with_prepasses_and_effects_renders() {
    let mut app = RenderTestApp::new();
    let prepasses = (DepthPrepass, NormalPrepass, MotionVectorPrepass);
    let post_process = (
        AutoExposure::default(),
        Bloom::default(),
        DepthOfField::default(),
        MotionBlur::default(),
        ChromaticAberration::default(),
        Vignette::default(),
    );
    let anti_alias = (
        Msaa::Off,
        TemporalAntiAliasing::default(),
        Smaa::default(),
        ContrastAdaptiveSharpening::default(),
        ScreenSpaceAmbientOcclusion::default(),
    );
    spawn_camera_3d(&mut app, (Hdr, prepasses, post_process, anti_alias));
    spawn_camera_3d(&mut app, (Msaa::Sample4, Fxaa::default()));
    spawn_meshes_3d(&mut app, OpaqueRendererMethod::Forward);
    spawn_lights(&mut app);

    app.settle();

    app.assert_passes(expected::EFFECTS_3D);
}

#[test]
fn a_deferred_3d_scene_with_fog_renders() {
    let mut app = RenderTestApp::new();
    let effects = (
        Msaa::Off,
        DepthPrepass,
        DeferredPrepass,
        ScreenSpaceReflections::default(),
        DistanceFog::default(),
        VolumetricFog::default(),
    );
    spawn_camera_3d(&mut app, effects);
    spawn_meshes_3d(&mut app, OpaqueRendererMethod::Deferred);
    spawn_lights(&mut app);
    app.main_world_mut().spawn((
        FogVolume::default(),
        Transform::from_scale(Vec3::splat(8.0)),
    ));

    app.settle();

    app.assert_passes(expected::DEFERRED_3D);
}

#[test]
fn a_2d_scene_renders() {
    let mut app = RenderTestApp::new();
    spawn_camera_2d(&mut app, ());
    let image = add_image(&mut app);
    let shapes = [
        add_mesh(&mut app, Rectangle::default()),
        add_mesh(&mut app, Circle::default()),
    ];
    let colors = [Color::srgb(0.9, 0.2, 0.2), Color::srgba(0.2, 0.2, 0.9, 0.5)];
    let world = app.main_world_mut();
    world.spawn(Sprite::from_image(image));
    world.spawn(Text2d::new("2D text"));
    for (shape, color) in shapes.into_iter().zip(colors) {
        let material = world.resource_mut::<Assets<ColorMaterial>>().add(color);
        world.spawn((Mesh2d(shape), MeshMaterial2d(material), Wireframe2d));
    }

    app.settle();

    app.assert_passes(expected::SHAPES_2D);
}

#[test]
fn a_ui_scene_renders() {
    let mut app = RenderTestApp::new();
    let camera = spawn_camera_2d(&mut app, ());
    let image = add_image(&mut app);
    let panel = Node {
        width: Val::Px(48.0),
        height: Val::Px(48.0),
        border: bevy_ui::UiRect::all(Val::Px(2.0)),
        ..Default::default()
    };
    let shadow = BoxShadow::new(
        Color::BLACK,
        Val::Px(2.0),
        Val::Px(2.0),
        Val::Px(1.0),
        Val::Px(3.0),
    );
    // Without a window, no camera is the default one for UI.
    let on_camera = UiTargetCamera(camera);
    let world = app.main_world_mut();
    world.spawn((
        panel,
        BackgroundColor(Color::srgb(0.1, 0.1, 0.3)),
        BorderColor::all(Color::WHITE),
        shadow,
        on_camera.clone(),
    ));
    world.spawn((Text::new("UI text"), on_camera.clone()));
    world.spawn((ImageNode::new(image), on_camera));

    app.settle();

    let layout = app.render_world().resource::<ExtractedUiLayout>();
    assert_eq!(
        layout.layout.len(),
        3,
        "not every node reached the renderer"
    );
    app.assert_passes(expected::UI);
}
