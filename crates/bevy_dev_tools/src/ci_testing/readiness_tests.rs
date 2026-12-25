use alloc::sync::Arc;
use bevy_app::{prelude::*, AppExit, TaskPoolPlugin};
use bevy_asset::{
    io::{
        memory::{Dir, MemoryAssetReader},
        AssetSourceBuilder, AssetSourceId, Reader,
    },
    prelude::*,
    AssetLoader, LoadContext,
};
use bevy_diagnostic::{FrameCount, FrameCountPlugin};
use bevy_ecs::prelude::*;
use bevy_reflect::TypePath;
use bevy_render::view::screenshot::{Captured, Screenshot};
use bevy_time::{Time, TimePlugin};
use core::{
    convert::Infallible,
    future::poll_fn,
    task::{Poll, Waker},
};
use std::{path::Path, sync::Mutex};

use super::{readiness::SETTLED_FRAMES, *};

const FRAME_TIME: f32 = 0.25;
const EVENT_FRAME: u32 = 3;
const PATH: &str = "a.txt";
/// Enough for a load that nothing holds back
const MANY_FRAMES: usize = 10_000;

#[derive(Asset, TypePath)]
struct Text;

/// Finishes only once the gate is open.
#[derive(TypePath)]
struct TextLoader(Gate);

#[derive(Clone, Default)]
struct Gate(Arc<Mutex<GateState>>);

#[derive(Default)]
struct GateState {
    open: bool,
    waiting: Vec<Waker>,
}

impl Gate {
    fn open(&self) {
        let mut state = self.0.lock().unwrap();
        state.open = true;
        state.waiting.drain(..).for_each(Waker::wake);
    }

    async fn opened(&self) {
        poll_fn(|context| {
            let mut state = self.0.lock().unwrap();
            if state.open {
                return Poll::Ready(());
            }
            state.waiting.push(context.waker().clone());
            Poll::Pending
        })
        .await;
    }
}

impl AssetLoader for TextLoader {
    type Asset = Text;
    type Settings = ();
    type Error = Infallible;

    async fn load(
        &self,
        _: &mut dyn Reader,
        _: &(),
        _: &mut LoadContext<'_>,
    ) -> Result<Text, Infallible> {
        self.0.opened().await;
        Ok(Text)
    }

    fn extensions(&self) -> &[&str] {
        &["txt"]
    }
}

/// The time and the frame in which each event arrived.
#[derive(Resource, Default)]
struct Arrivals(Vec<(f32, u32)>);

fn record_arrivals(
    mut events: MessageReader<CiTestingCustomEvent>,
    mut arrivals: ResMut<Arrivals>,
    time: Res<Time>,
    frame: Res<FrameCount>,
) {
    arrivals
        .0
        .extend(events.read().map(|_| (time.elapsed_secs(), frame.0)));
}

/// An app with an event on [`EVENT_FRAME`], and with an asset that loads once the gate opens.
fn app(ready_timeout: Option<f32>) -> (App, Gate) {
    let files = Dir::default();
    files.insert_asset_text(Path::new(PATH), "");
    let gate = Gate::default();

    let mut app = App::new();
    app.register_asset_source(
        AssetSourceId::Default,
        AssetSourceBuilder::new(move || {
            Box::new(MemoryAssetReader {
                root: files.clone(),
            })
        }),
    )
    .add_plugins((
        TaskPoolPlugin::default(),
        TimePlugin,
        FrameCountPlugin,
        AssetPlugin::default(),
    ))
    .init_asset::<Text>()
    .register_asset_loader(TextLoader(gate.clone()))
    .insert_resource(CiTestingConfig {
        setup: CiTestingSetup {
            fixed_frame_time: Some(FRAME_TIME),
            ready_timeout,
        },
        events: vec![CiTestingEventOnFrame(
            EVENT_FRAME,
            CiTestingEvent::Custom(String::new()),
        )],
    })
    .add_plugins(CiTestingPlugin)
    .init_resource::<Arrivals>()
    .add_systems(PostUpdate, record_arrivals);
    (app, gate)
}

fn update(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

fn arrivals(app: &App) -> &[(f32, u32)] {
    &app.world().resource::<Arrivals>().0
}

fn elapsed(app: &App) -> f32 {
    app.world().resource::<Time>().elapsed_secs()
}

#[test]
fn events_come_on_their_frame_without_a_timeout() {
    let (mut app, _gate) = app(None);
    let _loading: Handle<Text> = app.world().resource::<AssetServer>().load(PATH);

    update(&mut app, EVENT_FRAME as usize);
    assert!(arrivals(&app).is_empty());
    update(&mut app, 1);
    assert_eq!(arrivals(&app).len(), 1);
}

#[test]
fn events_and_time_wait_for_assets() {
    let (mut app, gate) = app(Some(1_000.0));
    let _loading: Handle<Text> = app.world().resource::<AssetServer>().load(PATH);

    update(&mut app, 100);
    assert!(arrivals(&app).is_empty());
    assert_eq!(elapsed(&app), 0.0);

    gate.open();
    let frames = (0..MANY_FRAMES).find(|_| {
        app.update();
        !arrivals(&app).is_empty()
    });
    assert!(frames.is_some());
}

/// However long an asset takes, the event comes at the same time and in the same frame of the app.
/// Temporal effects depend on the frame.
#[test]
fn waiting_does_not_change_the_moment_of_events() {
    let moment_with_wait = |frames: usize| {
        let (mut app, gate) = app(Some(1_000.0));
        let _loading: Handle<Text> = app.world().resource::<AssetServer>().load(PATH);
        update(&mut app, frames);
        gate.open();
        for _ in 0..MANY_FRAMES {
            if let Some(moment) = arrivals(&app).first() {
                return *moment;
            }
            app.update();
        }
        panic!("the event never came");
    };
    assert_eq!(moment_with_wait(0), moment_with_wait(57));
    assert_eq!(moment_with_wait(0).1, EVENT_FRAME);
}

/// A scene takes a few frames to spawn and to ask for its pipelines after its file has loaded.
#[test]
fn events_wait_until_the_app_has_settled() {
    let (mut app, _gate) = app(Some(1_000.0));

    let before_event = SETTLED_FRAMES + EVENT_FRAME;
    update(&mut app, before_event as usize);
    assert!(arrivals(&app).is_empty());
    update(&mut app, 1);
    assert_eq!(arrivals(&app).len(), 1);
}

/// The next scene must not start at a time that depends on how long reading back the image takes.
#[test]
fn time_waits_for_screenshots() {
    let (mut app, _gate) = app(Some(1_000.0));
    let screenshot = app.world_mut().spawn(Screenshot::primary_window()).id();

    update(&mut app, 100);
    assert_eq!(elapsed(&app), 0.0);

    app.world_mut().despawn(screenshot);
    update(&mut app, 100);
    assert!(elapsed(&app) > 0.0);
}

/// Nothing new loads because of a screenshot, so there is nothing to settle after it.
#[test]
fn events_go_on_right_after_a_screenshot() {
    let (mut app, _gate) = app(Some(1_000.0));
    update(&mut app, SETTLED_FRAMES as usize);
    let screenshot = app.world_mut().spawn(Screenshot::primary_window()).id();
    update(&mut app, 100);

    app.world_mut().entity_mut(screenshot).insert(Captured);
    update(&mut app, EVENT_FRAME as usize);
    assert!(arrivals(&app).is_empty());
    update(&mut app, 1);
    assert_eq!(arrivals(&app).len(), 1);
}

#[test]
fn exits_with_an_error_if_it_never_gets_ready() {
    let (mut app, _gate) = app(Some(0.0));
    let _loading: Handle<Text> = app.world().resource::<AssetServer>().load(PATH);
    assert_eq!(app.should_exit(), None);

    let exit = (0..MANY_FRAMES).find_map(|_| {
        app.update();
        app.should_exit()
    });
    assert_eq!(exit, Some(AppExit::error()));
    assert!(arrivals(&app).is_empty());
}
