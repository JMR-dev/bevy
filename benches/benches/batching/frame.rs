//! Whole frames of the render world, for scenes in which batching is about half of the work.
//!
//! These show how much a change to the batching systems matters for a frame. They also notice what
//! [`systems`](crate::systems) can't: work that moves to another system.
//!
//! There is no opaque 3D scene, since batching takes only a few percent of its frames.

use crate::{
    config,
    headless::{time_render_world, update_and_assert_renders},
    scene::{self, Sharing},
};
use benches::bench;
use bevy_app::App;
use criterion::{criterion_group, Criterion, Throughput};
use std::cell::LazyCell;

criterion_group!(name = benches; config = config(); targets = unchanged_scene);

const ENTITIES: usize = 10_000;

/// A scene in which nothing moves. The phases are sorted, batched and uploaded in each frame.
fn unchanged_scene(c: &mut Criterion) {
    type Setup = fn(usize, Sharing) -> App;
    let setups: [(&str, Setup); 3] = [
        ("transparent_3d", scene::transparent_3d),
        ("opaque_2d", scene::opaque_2d),
        ("transparent_2d", scene::transparent_2d),
    ];
    let entities = scene::entity_count(ENTITIES);

    let mut group = c.benchmark_group(bench!("unchanged_scene"));
    group.throughput(Throughput::Elements(entities as u64));
    for (name, setup) in setups {
        let mut app = LazyCell::new(|| setup(entities, Sharing::Everything));
        group.bench_function(name, |b| {
            b.iter_custom(|frames| {
                let total = (0..frames).map(|_| time_render_world(&mut app)).sum();
                update_and_assert_renders(&mut app);
                total
            });
        });
    }
    group.finish();
}
