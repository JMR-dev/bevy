use crate::{sampling::FromRng, Dir2, Dir3, Dir3A, Rot2, Vec2, Vec3};
use alloc::vec::Vec;
use rand::{rngs::StdRng, SeedableRng};

const SAMPLES: usize = 100_000;

/// Five standard deviations of each mean below, so it is enough for practically every seed.
const TOLERANCE: f32 = 0.012;

/// Checks that the points are spread evenly over a circle or a sphere, in n dimensions. Each
/// coordinate then has a mean of 0, a mean square of 1 / n, and a mean fourth power of
/// 3 / (n (n + 2)). Points of a cube that are moved to the sphere only differ in the last one: it
/// is 0.18 instead of 0.2.
#[track_caller]
fn assert_uniform(points: Vec<Vec3>, dimensions: f32) {
    let is_used = Vec3::new(1.0, 1.0, dimensions - 2.0);
    let fourth_power = 3.0 / (dimensions * (dimensions + 2.0));
    let means: [(&str, fn(Vec3) -> Vec3, f32); 3] = [
        ("mean", |point| point, 0.0),
        ("mean square", |point| point * point, 1.0 / dimensions),
        (
            "mean fourth power",
            |point| point * point * point * point,
            fourth_power,
        ),
    ];
    for (name, power, expected) in means {
        let sum: Vec3 = points.iter().copied().map(power).sum();
        let mean = sum / points.len() as f32;
        let is_expected = mean.abs_diff_eq(is_used * expected, TOLERANCE);
        assert!(is_expected, "{name}: {mean} is not {expected}");
    }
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
