//! Tests that compare shapes with formulas and with the points they consist of.

mod bounds;
mod dim2;
mod dim3;
mod insets;
#[cfg(feature = "bevy_reflect")]
mod reflection;
#[cfg(feature = "rand")]
mod sampling;
mod view;

use bevy_math::{EulerRot, Isometry2d, Isometry3d, NormedVectorSpace, Quat, Rot2, Vec2, Vec3};
use core::fmt::Debug;

/// Coordinates here are at most about 10, where the next `f32` is 1e-6 away.
const TOLERANCE: f32 = 1e-5;

#[track_caller]
fn assert_close<V>(actual: V, expected: V, context: &str)
where
    V: NormedVectorSpace<Scalar = f32> + Debug,
{
    assert!(
        actual.distance(expected) <= TOLERANCE,
        "{context}: {actual:?} is not {expected:?}"
    );
}

/// A move and a turn that map no axis onto another one.
fn moved_2d() -> Isometry2d {
    Isometry2d::new(Vec2::new(3.0, -4.0), Rot2::degrees(35.0))
}

/// A move and a turn that map no axis onto another one.
fn moved_3d() -> Isometry3d {
    let rotation = Quat::from_euler(EulerRot::XYZ, 0.4, -0.9, 1.7);
    Isometry3d::new(Vec3::new(3.0, -4.0, 5.0), rotation)
}
