//! Faults of the files that plugins build into the app.

use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_asset::{AssetServer, Handle};
use bevy_ecs::resource::Resource;
use bevy_render_noop_tests::{Problem, RenderFailure, RenderTestApp};
use bevy_shader::Shader;

/// A file that no plugin embeds, in the place where this crate's files would be.
const FORGOTTEN_FILE: &str = "embedded://bevy_render_noop_tests/forgotten.wesl";

/// How long the asset server may take to answer. It answers on another
/// thread, usually before the first frame ends.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);

/// Keeps the handle, as a plugin keeps the handles of its shaders.
#[derive(Resource)]
struct Forgotten(Handle<Shader>);

/// What a plugin does that loads a file which it no longer embeds.
fn ask_for_a_file_that_is_not_embedded(app: &mut App) {
    let handle = app.world().resource::<AssetServer>().load(FORGOTTEN_FILE);
    app.insert_resource(Forgotten(handle));
}

/// Runs frames until one fails.
///
/// # Panics
///
/// If none fails in time.
fn first_failure(app: &mut RenderTestApp) -> RenderFailure {
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    while Instant::now() < deadline {
        if let Err(failure) = app.try_frame() {
            return failure;
        }
    }
    panic!("no frame failed within {ANSWER_TIMEOUT:?}");
}

#[test]
fn a_file_that_is_asked_for_but_not_embedded_is_reported() {
    let mut app = RenderTestApp::with_setup(ask_for_a_file_that_is_not_embedded);

    let failure = first_failure(&mut app);

    let names_the_file = |problem: &Problem| matches!(problem, Problem::AssetLoad { path, .. } if path == FORGOTTEN_FILE);
    assert!(
        failure.0.iter().any(names_the_file),
        "unexpected failure: {failure}"
    );
    let world = app.main_world();
    let state = world
        .resource::<AssetServer>()
        .load_state(&world.resource::<Forgotten>().0);
    assert!(state.is_failed(), "the asset server says: {state:?}");
}
