use crate::{sampling::FromRng, Dir2, Dir3, Dir3A, Rot2, Vec2, Vec3};
use alloc::vec::Vec;
use rand::{rngs::StdRng, SeedableRng};

const SAMPLES: usize = 20_000;

/// Checks that the points are spread evenly over a circle or a sphere. Each coordinate then has a
/// mean of 0, and a mean square of 1 / `dimensions`. The mean of `SAMPLES` values is off by less
/// than 0.03, or six standard deviations, for practically every seed.
#[track_caller]
fn assert_uniform(points: Vec<Vec3>, dimensions: f32) {
    let count = points.len() as f32;
    let mean = points.iter().sum::<Vec3>() / count;
    let mean_square = points.iter().map(|point| point * point).sum::<Vec3>() / count;
    let is_used = Vec3::new(1.0, 1.0, dimensions - 2.0);
    assert!(mean.abs_diff_eq(Vec3::ZERO, 0.03), "{mean}");
    assert!(
        mean_square.abs_diff_eq(is_used / dimensions, 0.03),
        "{mean_square}"
    );
    assert!(points.iter().all(|point| point.is_normalized()));
}

#[test]
fn random_directions_and_rotations_are_uniform() {
    let mut rng = StdRng::seed_from_u64(7_313_429_298);
    let flat = |point: Vec2| point.extend(0.0);
    let points = (0..SAMPLES).map(|_| flat(*Dir2::from_rng(&mut rng)));
    assert_uniform(points.collect(), 2.0);
    let points = (0..SAMPLES).map(|_| flat(Rot2::from_rng(&mut rng) * Vec2::X));
    assert_uniform(points.collect(), 2.0);
    let points = (0..SAMPLES).map(|_| *Dir3::from_rng(&mut rng));
    assert_uniform(points.collect(), 3.0);
    let points = (0..SAMPLES).map(|_| Dir3A::from_rng(&mut rng).to_vec3());
    assert_uniform(points.collect(), 3.0);
}
