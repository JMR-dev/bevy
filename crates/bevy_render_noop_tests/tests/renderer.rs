//! Runs the renderer on a scene of each kind and checks what a GPU isn't needed for.
//!
//! A scene passes if every frame is clean: `wgpu` accepts every call, and every
//! pipeline that the scene asks for is created, so its shaders compile and fit
//! their bind groups. Each scene also names pipelines that must be there, so
//! that it can't pass because nothing was drawn.

use bevy_anti_alias::{
    contrast_adaptive_sharpening::ContrastAdaptiveSharpening, fxaa::Fxaa, smaa::Smaa,
    taa::TemporalAntiAliasing,
};
use bevy_asset::{Assets, Handle};
use bevy_camera::{Camera2d, Camera3d, Hdr};
use bevy_color::Color;
use bevy_core_pipeline::{
    core_2d::{Opaque2d, Transparent2d},
    core_3d::{AlphaMask3d, Opaque3d, Transparent3d},
    deferred::Opaque3dDeferred,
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
    DistanceFog, MeshMaterial3d, ScreenSpaceAmbientOcclusion, ScreenSpaceReflections, Shadow,
    StandardMaterial,
};
use bevy_post_process::{
    bloom::Bloom,
    dof::DepthOfField,
    effect_stack::{ChromaticAberration, Vignette},
    motion_blur::MotionBlur,
};
use bevy_render::{
    render_phase::{
        BinnedPhaseItem, SortedPhaseItem, ViewBinnedRenderPhases, ViewSortedRenderPhases,
    },
    renderer::RenderGraph,
    view::Msaa,
    ExtractSchedule, Render, RenderStartup,
};
use bevy_render_noop_tests::{DeviceProfile, RenderTestApp};
use bevy_shape::{Circle, Cuboid, Plane3d, Rectangle, Sphere};
use bevy_sprite::{Sprite, Text2d};
use bevy_sprite_render::{ColorMaterial, MeshMaterial2d};
use bevy_transform::components::Transform;
use bevy_ui::{
    widget::{ImageNode, Text},
    BackgroundColor, BorderColor, BoxShadow, Node, UiTargetCamera, Val,
};
use bevy_ui_render::{extract_layout::ExtractedUiLayout, TransparentUi};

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
/// way to draw a mesh has one.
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
    let world = app.main_world_mut();
    world.spawn(floor);
    world.spawn(glass);
    world.spawn(cutout);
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

/// Panics unless a ready pipeline has each of the labels.
fn assert_pipelines(app: &RenderTestApp, expected: &[&str]) {
    let ready = app.ready_pipelines();
    let missing: Vec<_> = expected
        .iter()
        .filter(|label| !ready.iter().any(|ready| ready == *label))
        .collect();
    assert!(
        missing.is_empty(),
        "no pipeline for {missing:?} among {ready:#?}"
    );
}

fn assert_has_view_target(app: &RenderTestApp, camera: Entity) {
    let components = app.render_components(camera);
    assert!(
        components.contains("ViewTarget"),
        "the camera has nothing to draw to, so no pass ran: {components:?}"
    );
}

/// Whether a view has something to draw in the phase, in the last frame.
fn draws_binned<P: BinnedPhaseItem>(app: &RenderTestApp) -> bool {
    let phases = app.render_world().resource::<ViewBinnedRenderPhases<P>>();
    phases.values().any(|phase| !phase.is_empty())
}

/// Whether a view has something to draw in the phase, in the last frame.
fn draws_sorted<P: SortedPhaseItem>(app: &RenderTestApp) -> bool {
    let phases = app.render_world().resource::<ViewSortedRenderPhases<P>>();
    phases
        .values()
        .any(|phase| phase.iter_entities().next().is_some())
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

/// Draws meshes of each kind under lights of each kind, with shadows, and
/// gives the app back for more checks.
fn assert_lit_3d_scene_renders(mut app: RenderTestApp) -> RenderTestApp {
    let camera = spawn_camera_3d(&mut app, ());
    spawn_meshes_3d(&mut app, OpaqueRendererMethod::Forward);
    spawn_lights(&mut app);

    app.settle();

    assert_has_view_target(&app, camera);
    assert!(draws_binned::<Opaque3d>(&app), "the floor isn't drawn");
    assert!(draws_binned::<AlphaMask3d>(&app), "the ball isn't drawn");
    assert!(draws_sorted::<Transparent3d>(&app), "the box isn't drawn");
    assert!(draws_binned::<Shadow>(&app), "no shadow is drawn");
    assert_pipelines(
        &app,
        &[
            "pbr_opaque_mesh_pipeline",
            "pbr_alpha_blend_mesh_pipeline",
            "pbr_prepass_pipeline",
            "tonemapping pipeline",
        ],
    );
    app
}

/// A pipeline that exists only on a device with more storage textures than
/// WebGPU promises: ambient occlusion switches itself off without them.
const AMBIENT_OCCLUSION: &str = "ssao_preprocess_depth_pipeline";

#[test]
fn a_lit_3d_scene_renders() {
    let app = assert_lit_3d_scene_renders(RenderTestApp::new());

    assert_pipelines(&app, &[AMBIENT_OCCLUSION]);
}

#[test]
fn a_lit_3d_scene_renders_on_a_device_without_optional_features() {
    let app = RenderTestApp::on_device(&DeviceProfile::minimal(), |_| {});

    let app = assert_lit_3d_scene_renders(app);

    let has_ambient_occlusion = app
        .ready_pipelines()
        .iter()
        .any(|label| label == AMBIENT_OCCLUSION);
    assert!(
        !has_ambient_occlusion,
        "this device shouldn't take the paths of a desktop GPU"
    );
}

#[test]
fn a_3d_scene_with_prepasses_and_effects_renders() {
    let mut app = RenderTestApp::new();
    let prepasses = (DepthPrepass, NormalPrepass, MotionVectorPrepass);
    let post_process = (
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
    let camera = spawn_camera_3d(&mut app, (Hdr, prepasses, post_process, anti_alias));
    let multisampled = spawn_camera_3d(&mut app, (Msaa::Sample4, Fxaa::default()));
    spawn_meshes_3d(&mut app, OpaqueRendererMethod::Forward);
    spawn_lights(&mut app);

    app.settle();

    assert_has_view_target(&app, camera);
    assert_has_view_target(&app, multisampled);
    assert_pipelines(
        &app,
        &["bloom_downsampling_pipeline", "fxaa", "taa_pipeline"],
    );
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
    let camera = spawn_camera_3d(&mut app, effects);
    spawn_meshes_3d(&mut app, OpaqueRendererMethod::Deferred);
    spawn_lights(&mut app);
    app.main_world_mut().spawn((
        FogVolume::default(),
        Transform::from_scale(Vec3::splat(8.0)),
    ));

    app.settle();

    assert_has_view_target(&app, camera);
    assert!(
        draws_binned::<Opaque3dDeferred>(&app),
        "the floor isn't drawn"
    );
    assert_pipelines(
        &app,
        &[
            "deferred_lighting_pipeline",
            "SSR pipeline",
            "volumetric lighting pipeline",
        ],
    );
}

#[test]
fn a_2d_scene_renders() {
    let mut app = RenderTestApp::new();
    let camera = spawn_camera_2d(&mut app, ());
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
        world.spawn((Mesh2d(shape), MeshMaterial2d(material)));
    }

    app.settle();

    assert_has_view_target(&app, camera);
    assert!(
        draws_binned::<Opaque2d>(&app),
        "the opaque shape isn't drawn"
    );
    assert!(
        draws_sorted::<Transparent2d>(&app),
        "neither sprite, text nor the blended shape is drawn"
    );
    assert_pipelines(&app, &["sprite_pipeline", "opaque_mesh2d_pipeline"]);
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

    assert_has_view_target(&app, camera);
    let layout = app.render_world().resource::<ExtractedUiLayout>();
    assert_eq!(
        layout.layout.len(),
        3,
        "not every node reached the renderer"
    );
    assert!(draws_sorted::<TransparentUi>(&app), "no node is drawn");
    assert_pipelines(&app, &["ui_pipeline", "box_shadow_pipeline"]);
}
