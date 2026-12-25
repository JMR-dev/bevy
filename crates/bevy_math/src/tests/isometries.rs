//! Tests of isometries, 2D rotations, and the helpers for matrices.

use super::{assert_close, TOLERANCE};
use crate::{
    ops, reflection_matrix, vec4, Affine2, Affine3, Affine3A, Affine3Ext, Dir2, Dir3, Isometry2d,
    Isometry3d, Mat3, Quat, Rot2, Vec2, Vec3, Vec3A, Vec4,
};
use approx::{
    assert_abs_diff_eq, assert_relative_eq, assert_relative_ne, assert_ulps_eq, assert_ulps_ne,
    RelativeEq, UlpsEq,
};
use core::{f32::consts::FRAC_PI_2, fmt::Debug};

/// Turns X to Y, Y to Z and Z to X.
const CYCLE: Quat = Quat::from_xyzw(0.5, 0.5, 0.5, 0.5);

#[test]
fn isometries_in_2d_turn_before_they_move() {
    let rotation = Rot2::FRAC_PI_2;
    let isometry = Isometry2d::new(Vec2::new(7.0, 11.0), rotation);
    // A quarter turn makes (-2, 1) of the point.
    let [point, expected] = [Vec2::new(1.0, 2.0), Vec2::new(5.0, 12.0)];
    assert_abs_diff_eq!(isometry * point, expected, epsilon = TOLERANCE);
    let affine = Affine2::from(isometry);
    assert_abs_diff_eq!(
        affine.transform_point2(point),
        expected,
        epsilon = TOLERANCE
    );
    assert_abs_diff_eq!(isometry * Dir2::X, Dir2::Y, epsilon = TOLERANCE);

    let moved = Isometry2d::new(Vec2::new(7.0, 11.0), Rot2::IDENTITY);
    assert_eq!(Isometry2d::from_xy(7.0, 11.0), moved);
    assert_eq!(Isometry2d::from(Vec2::new(7.0, 11.0)), moved);
    let turned = Isometry2d::new(Vec2::ZERO, rotation);
    assert_eq!(Isometry2d::from(rotation), turned);
}

#[test]
fn isometries_in_3d_turn_before_they_move() {
    let translation = Vec3::new(7.0, 11.0, 13.0);
    let isometry = Isometry3d::new(translation, CYCLE);
    // The rotation makes (3, 1, 2) of the point.
    let [point, expected] = [Vec3::new(1.0, 2.0, 3.0), Vec3::new(10.0, 12.0, 15.0)];
    assert_close(isometry * point, expected, "Vec3");
    assert_close(isometry * Vec3A::from(point), expected, "Vec3A");
    let affine = Affine3::from(isometry).transform_point3(point);
    assert_close(affine, expected, "Affine3");
    let affine = Affine3A::from(isometry).transform_point3(point);
    assert_close(affine, expected, "Affine3A");
    assert_close(isometry * Dir3::X, Vec3::Y, "Dir3");

    let moved = Isometry3d::new(translation, Quat::IDENTITY);
    assert_eq!(Isometry3d::from_xyz(7.0, 11.0, 13.0), moved);
    assert_eq!(Isometry3d::from(translation), moved);
    assert_eq!(Isometry3d::from(Vec3A::from(translation)), moved);
    assert_eq!(Isometry3d::from(CYCLE), Isometry3d::new(Vec3::ZERO, CYCLE));
}

#[test]
fn the_axes_of_an_isometry_follow_its_rotation() {
    let isometry = Isometry3d::new(Vec3::ONE, CYCLE);
    for (name, axis, expected) in [
        ("right", isometry.right(), Vec3::Y),
        ("left", isometry.left(), Vec3::NEG_Y),
        ("up", isometry.up(), Vec3::Z),
        ("down", isometry.down(), Vec3::NEG_Z),
        ("back", isometry.back(), Vec3::X),
        ("forward", isometry.forward(), Vec3::NEG_X),
    ] {
        assert_close(axis, expected, name);
    }
}

#[test]
fn an_isometry_looks_at_its_target() {
    let start = Isometry3d::from_xyz(7.0, 11.0, 13.0);
    let forward = Vec3::new(1.0, 2.0, 2.0) / 3.0;
    // The part of Y that is orthogonal to `forward`: Y - 2/3 * (1, 2, 2) / 3, or (-2, 5, -4) / 9.
    let up = Vec3::new(-2.0, 5.0, -4.0) / ops::sqrt(45.0);
    for looking in [
        start.looking_to(forward * 6.0, Vec3::Y),
        start.looking_at(Vec3::new(8.0, 13.0, 15.0), Vec3::Y),
    ] {
        assert_close(looking.forward(), forward, "forward");
        assert_close(looking.up(), up, "up");
        assert_close(looking.right(), forward.cross(up), "right");
        assert_eq!(looking.translation, start.translation);
    }

    let looking = start.looking_to(Vec3::Y, Vec3::Y);
    assert_close(looking.forward(), Vec3::Y, "up is forward");
    assert!(ops::abs(looking.up().dot(Vec3::Y)) < TOLERANCE);
    assert!(looking.rotation.is_normalized());
}

/// Checks values of which one part is off by five steps between numbers, while the default allows
/// four.
#[track_caller]
fn check_comparisons<T: UlpsEq + RelativeEq<Epsilon = f32> + Debug>(start: T, others: [T; 2]) {
    assert_ulps_eq!(start, start);
    assert_relative_eq!(start, start);
    for other in others {
        assert_ulps_ne!(start, other);
        assert_ulps_eq!(start, other, max_ulps = 5);
        assert_relative_ne!(start, other);
        assert_relative_eq!(start, other, max_relative = 1e-6);
    }
}

#[test]
fn approximate_comparisons_look_at_every_part() {
    let next = |value: f32| f32::from_bits(value.to_bits() + 5);
    let start = Isometry2d::new(Vec2::new(7.0, 11.0), Rot2::radians(1.0));
    let [mut turned, mut moved] = [start; 2];
    turned.rotation.sin = next(turned.rotation.sin);
    moved.translation.y = next(moved.translation.y);
    check_comparisons(start, [turned, moved]);
    assert_ulps_ne!(start.rotation, turned.rotation);
    assert_ulps_eq!(start.rotation, turned.rotation, max_ulps = 5);

    let start = Isometry3d::new(Vec3::new(7.0, 11.0, 13.0), Quat::from_rotation_y(2.0));
    let [mut turned, mut moved] = [start; 2];
    turned.rotation.y = next(turned.rotation.y);
    moved.translation.z = next(moved.translation.z);
    check_comparisons(start, [turned, moved]);
}

#[test]
fn rotations_in_2d_are_made_of_sine_and_cosine() {
    assert_eq!(Rot2::default(), Rot2::radians(0.0));
    let mut rotation = Rot2::from(core::f32::consts::FRAC_PI_6);
    let (sin, cos) = rotation.sin_cos();
    assert_abs_diff_eq!(sin, 0.5, epsilon = TOLERANCE);
    assert_abs_diff_eq!(cos, ops::sqrt(0.75), epsilon = TOLERANCE);
    rotation *= Rot2::radians(FRAC_PI_2);
    assert_abs_diff_eq!(rotation, Rot2::degrees(120.0), epsilon = TOLERANCE);

    assert!(rotation.is_finite() && !rotation.is_nan());
    for (invalid, is_nan) in [(f32::NAN, true), (f32::INFINITY, false)] {
        for (sin, cos) in [(invalid, 1.0), (1.0, invalid)] {
            let rotation = Rot2 { cos, sin };
            assert!(!rotation.is_finite());
            assert_eq!(rotation.is_nan(), is_nan);
        }
    }
}

/// Its determinant is -3.
const MATRIX: Mat3 = Mat3::from_cols(
    Vec3::new(1.0, 2.0, 3.0),
    Vec3::new(4.0, 5.0, 6.0),
    Vec3::new(7.0, 8.0, 10.0),
);

#[test]
fn affine_transforms_are_packed_by_row() {
    let affine = Affine3::from_mat3_translation(MATRIX, Vec3::new(11.0, 12.0, 13.0));
    let rows = [
        vec4(1.0, 4.0, 7.0, 11.0),
        vec4(2.0, 5.0, 8.0, 12.0),
        vec4(3.0, 6.0, 10.0, 13.0),
    ];
    assert_eq!(affine.to_transpose(), rows);
    assert_eq!(Affine3::from_transpose(rows), affine);
}

#[test]
fn the_packed_inverse_transpose_undoes_the_matrix() {
    let affine = Affine3::from_mat3_translation(MATRIX, Vec3::ONE);
    let ([a, b], c): ([Vec4; 2], f32) = affine.inverse_transpose_3x3();
    let packed = Mat3::from_cols_array(&[a.x, a.y, a.z, a.w, b.x, b.y, b.z, b.w, c]);
    let product = packed.transpose() * MATRIX;
    assert!(product.abs_diff_eq(Mat3::IDENTITY, 1e-4), "{product}");
}

#[test]
fn a_reflection_turns_the_normal_around() {
    // The point is 13/3 away from the plane, so it moves by 26/9 of (1, 2, 2).
    let reflection = reflection_matrix(Vec3::new(1.0, 2.0, 2.0) / 3.0);
    let reflected = reflection * Vec3::new(3.0, 1.0, 4.0);
    assert_close(reflected, Vec3::new(1.0, -43.0, -16.0) / 9.0, "point");
}
