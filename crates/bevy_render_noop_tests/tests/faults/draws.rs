//! Faults by which a scene is drawn less, or not at all, while every frame
//! stays valid: a camera that doesn't run, a draw that is skipped, and a draw
//! function that fails.

use bevy_app::App;
use bevy_asset::{Assets, Handle};
use bevy_camera::{Camera, Camera2d};
use bevy_core_pipeline::core_2d::Transparent2d;
use bevy_ecs::{
    entity::Entity,
    query::ROQueryItem,
    schedule::IntoScheduleConfigs,
    system::{Res, ResMut, SystemParamItem},
};
use bevy_image::Image;
use bevy_math::FloatOrd;
use bevy_render::{
    render_phase::{
        AddRenderCommand, DrawFunctions, PhaseItemExtraIndex, RenderCommand, RenderCommandResult,
        TrackedRenderPass, ViewSortedRenderPhases,
    },
    render_resource::CachedRenderPipelineId,
    Render, RenderApp, RenderSystems,
};
use bevy_render_noop_tests::{PassWork, RenderTestApp};
use bevy_sprite::Sprite;

/// What a 2D camera and one sprite cause in a frame.
const ONE_SPRITE: &[PassWork<'static>] = &[
    ("main_opaque_pass_2d", 1, 0, 0),
    ("main_transparent_pass_2d", 1, 1, 1),
    ("tonemapping", 1, 1, 1),
    ("ui", 1, 0, 0),
    ("upscaling", 1, 1, 1),
];

/// Spawns a 2D camera and a sprite with the image, and returns the camera.
fn spawn_camera_and_sprite(app: &mut RenderTestApp, image: Handle<Image>) -> Entity {
    let target = app.render_target();
    let world = app.main_world_mut();
    world.spawn(Sprite::from_image(image));
    world.spawn((Camera2d, target)).id()
}

fn set_active(app: &mut RenderTestApp, camera: Entity, is_active: bool) {
    let mut camera = app.main_world_mut().entity_mut(camera);
    let mut camera = camera.get_mut::<Camera>().expect("a 2D camera has one");
    camera.is_active = is_active;
}

#[test]
fn a_camera_that_does_not_run_is_noticed_by_its_missing_passes() {
    let mut app = RenderTestApp::new();
    let image = app.main_world_mut().resource_mut::<Assets<Image>>();
    let image = image.into_inner().add(Image::default());
    let camera = spawn_camera_and_sprite(&mut app, image);

    set_active(&mut app, camera, false);
    app.settle();
    let while_off = app.pass_complaints(ONE_SPRITE);
    set_active(&mut app, camera, true);
    app.settle();
    let while_on = app.pass_complaints(ONE_SPRITE);

    let names_the_pass = |line: &String| line.contains("no pass `main_transparent_pass_2d`");
    assert!(while_off.iter().any(names_the_pass), "{while_off:#?}");
    assert_eq!(while_on, Vec::<String>::new());
}

/// A render command, added as a game would add its own, that draws nothing:
/// it skips its item, or fails.
struct PlantedDraw<const FAILS: bool>;

impl<const FAILS: bool> RenderCommand<Transparent2d> for PlantedDraw<FAILS> {
    type Param = ();
    type ViewQuery = ();
    type ItemQuery = ();

    fn render<'w>(
        _: &Transparent2d,
        _: ROQueryItem<'w, '_, ()>,
        _: Option<ROQueryItem<'w, '_, ()>>,
        _: SystemParamItem<'w, '_, ()>,
        _: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        if FAILS {
            RenderCommandResult::Failure("planted failure")
        } else {
            RenderCommandResult::Skip
        }
    }
}

/// Gives every 2D view one item that the planted command draws.
fn queue_planted_draw<const FAILS: bool>(
    draw_functions: Res<DrawFunctions<Transparent2d>>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent2d>>,
) {
    let draw_function = draw_functions.read().id::<PlantedDraw<FAILS>>();
    for phase in phases.values_mut() {
        phase.add_transient(Transparent2d {
            sort_key: FloatOrd(0.0),
            entity: (Entity::PLACEHOLDER, Entity::PLACEHOLDER.into()),
            pipeline: CachedRenderPipelineId::INVALID,
            draw_function,
            batch_range: 0..1,
            extracted_index: usize::MAX,
            extra_index: PhaseItemExtraIndex::None,
            indexed: false,
        });
    }
}

/// An app with a 2D camera whose only item is drawn by the planted command.
fn app_with_planted_draw<const FAILS: bool>() -> RenderTestApp {
    let mut app = RenderTestApp::with_setup(|app: &mut App| {
        app.sub_app_mut(RenderApp)
            .add_render_command::<Transparent2d, PlantedDraw<FAILS>>()
            .add_systems(
                Render,
                queue_planted_draw::<FAILS>.in_set(RenderSystems::Queue),
            );
    });
    let target = app.render_target();
    app.main_world_mut().spawn((Camera2d, target));
    app
}

#[test]
fn a_draw_that_is_skipped_is_noticed_by_its_missing_draw() {
    let mut app = app_with_planted_draw::<false>();

    app.settle();

    // The list is that of a camera whose one item is drawn.
    assert_eq!(
        app.pass_complaints(ONE_SPRITE),
        ["`main_transparent_pass_2d`: 1 with 0 draws of 0 instances, where 1 with 1 draws of 1 instances are expected"]
    );
}

#[test]
fn a_draw_function_that_fails_fails_the_frame() {
    let mut app = app_with_planted_draw::<true>();

    let failure = app
        .try_settle()
        .expect_err("the camera's one item can't be drawn");

    assert!(
        failure.has_logged_error("planted failure"),
        "unexpected failure: {failure}"
    );
}
