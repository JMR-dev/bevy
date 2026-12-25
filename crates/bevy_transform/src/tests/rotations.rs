//! Tests of the methods that turn a transform.

use super::{assert_close, CYCLE, QUARTER_TURN, SAMPLE, TOLERANCE};
use crate::components::Transform;
use bevy_math::{Dir3, Quat, Vec3};
use core::f32::consts::FRAC_PI_2;

/// Where X and Y point to after a quarter turn, of a transform that turned X to Y, Y to Z and Z
/// to X before. Around an axis of the parent, the quarter turn comes last, and around a local axis
/// first.
#[test]
fn quarter_turns_around_each_axis() {
    type Turn = fn(&mut Transform);
    let turns: [(&str, Turn, Vec3, Vec3); 6] = [
        ("x", |t| t.rotate_x(FRAC_PI_2), Vec3::Z, Vec3::NEG_Y),
        ("y", |t| t.rotate_y(FRAC_PI_2), Vec3::Y, Vec3::X),
        ("z", |t| t.rotate_z(FRAC_PI_2), Vec3::NEG_X, Vec3::Z),
        ("local x", |t| t.rotate_local_x(FRAC_PI_2), Vec3::Y, Vec3::X),
        (
            "local y",
            |t| t.rotate_local_y(FRAC_PI_2),
            Vec3::NEG_X,
            Vec3::Z,
        ),
        (
            "local z",
            |t| t.rotate_local_z(FRAC_PI_2),
            Vec3::Z,
            Vec3::NEG_Y,
        ),
    ];
    for (name, turn, right, up) in turns {
        let mut transform = SAMPLE.with_rotation(CYCLE);
        turn(&mut transform);
        assert_close(transform.right(), right, name);
        assert_close(transform.up(), up, name);
        assert_eq!(transform.translation, SAMPLE.translation);
        assert_eq!(transform.scale, SAMPLE.scale);
    }
}

#[test]
fn turns_around_any_axis_match_the_ones_around_x_y_and_z() {
    let start = Transform::from_rotation(CYCLE);
    let [mut turned, mut expected] = [start; 2];
    turned.rotate_axis(Dir3::Z, FRAC_PI_2);
    expected.rotate_z(FRAC_PI_2);
    assert!(turned.rotation.abs_diff_eq(expected.rotation, TOLERANCE));

    let [mut turned, mut expected] = [start; 2];
    turned.rotate_local_axis(Dir3::Z, FRAC_PI_2);
    expected.rotate_local_z(FRAC_PI_2);
    assert!(turned.rotation.abs_diff_eq(expected.rotation, TOLERANCE));
}

#[test]
fn turning_around_a_point_moves_the_transform() {
    // The translation is (3, 1, 4) away from the point, and a quarter turn makes it (-1, 3, 4).
    let point = Vec3::new(1.0, 2.0, 5.0);
    let start = Transform::from_xyz(4.0, 3.0, 9.0).with_rotation(CYCLE);
    let expected = Vec3::new(0.0, 5.0, 9.0);

    let mut moved = start;
    moved.translate_around(point, QUARTER_TURN);
    assert_close(moved.translation, expected, "translate_around");
    assert_eq!(moved.rotation, CYCLE);

    let mut turned = start;
    turned.rotate_around(point, QUARTER_TURN);
    assert_close(turned.translation, expected, "rotate_around");
    assert_close(turned.right(), Vec3::NEG_X, "right");
    assert_close(turned.up(), Vec3::Z, "up");
}

/// An axis whose length is off, as if a value had been written to it through reflection.
#[cfg(all(debug_assertions, feature = "bevy_reflect"))]
fn axis_with_length(length: f32) -> Dir3 {
    use bevy_reflect::GetPath;
    let mut axis = Dir3::Y;
    *axis.path_mut::<f32>("0.y").unwrap() = length;
    axis
}

/// An error of 0.001 is only worth a warning here. The feature `glam_assert` of `bevy_math` is
/// stricter: with it, this test fails, as does the one for scales of 0 in `global_transform.rs`.
#[test]
fn an_axis_may_be_off_by_rounding_errors() {
    let mut transform = Transform::IDENTITY;
    transform.rotate_axis(Dir3::new_unchecked(Vec3::Y * 1.001), FRAC_PI_2);
    assert!(transform.right().abs_diff_eq(Vec3::NEG_Z, 0.002));
    transform.rotate_local_axis(Dir3::new_unchecked(Vec3::Y * 0.999), FRAC_PI_2);
    assert!(transform.right().abs_diff_eq(Vec3::NEG_X, 0.004));
}

#[cfg(all(debug_assertions, feature = "bevy_reflect"))]
#[test]
#[should_panic(expected = "The axis given to `Transform::rotate_axis` is not normalized.")]
fn an_axis_has_to_be_normalized() {
    let mut transform = Transform::IDENTITY;
    transform.rotate_axis(axis_with_length(1.02), FRAC_PI_2);
}

#[cfg(all(debug_assertions, feature = "bevy_reflect"))]
#[test]
#[should_panic(expected = "The axis given to `Transform::rotate_axis_local` is not normalized.")]
fn a_local_axis_has_to_be_a_number() {
    let mut transform = Transform::IDENTITY;
    transform.rotate_local_axis(axis_with_length(f32::NAN), FRAC_PI_2);
}

/// Checks the length and the angle of the axes, and that the transform isn't mirrored.
#[track_caller]
fn assert_axes(transform: Transform, forward: Vec3, up: Vec3, context: &str) {
    assert_close(transform.forward(), forward, context);
    assert_close(transform.up(), up, context);
    assert_close(transform.right(), forward.cross(up), context);
}

#[test]
fn looking_somewhere_keeps_up_as_close_as_possible() {
    let forward = Vec3::new(1.0, 2.0, 2.0) / 3.0;
    // The part of Y that is orthogonal to `forward`: Y - 2/3 * (1, 2, 2) / 3, or (-2, 5, -4) / 9.
    let up = Vec3::new(-2.0, 5.0, -4.0) / 45_f32.sqrt();

    let looking = SAMPLE.looking_to(forward * 7.0, Dir3::Y);
    assert_axes(looking, forward, up, "looking_to");
    assert_eq!(looking.translation, SAMPLE.translation);
    assert_eq!(looking.scale, SAMPLE.scale);

    let target = SAMPLE.translation + Vec3::new(1.0, 2.0, 2.0);
    let looking = SAMPLE.looking_at(target, Vec3::Y * 3.0);
    assert_axes(looking, forward, up, "looking_at");
}

#[test]
fn looking_nowhere_uses_the_documented_axes() {
    let looking = SAMPLE.looking_to(Vec3::ZERO, Vec3::X);
    assert_axes(looking, Vec3::NEG_Z, Vec3::X, "no direction");
    let looking = SAMPLE.looking_to(Vec3::X, Vec3::ZERO);
    assert_axes(looking, Vec3::X, Vec3::Y, "no up");

    let looking = SAMPLE.looking_to(Vec3::Y, Vec3::Y);
    let up = *looking.up();
    assert!(up.dot(Vec3::Y).abs() < TOLERANCE, "{up}");
    assert_axes(looking, Vec3::Y, up, "up is forward");
}

/// The promises in the documentation of [`Transform::align`].
#[track_caller]
fn assert_aligned(axes: [Vec3; 2], directions: [Vec3; 2]) {
    let [axis, second_axis] = axes;
    let [direction, second_direction] = directions;
    let context = alloc::format!("{axes:?} to {directions:?}");
    let aligned = SAMPLE.aligned_by(axis, direction, second_axis, second_direction);
    assert!(aligned.rotation.is_normalized(), "{context}");
    assert_eq!(aligned.translation, SAMPLE.translation);

    let main = direction.normalize();
    assert_close(aligned.rotation * axis.normalize(), main, &context);
    let image = aligned.rotation * second_axis.normalize();
    // Without its part along the main direction, the image points to where the second one does.
    let expected = second_direction.reject_from_normalized(main).normalize();
    let actual = image.reject_from_normalized(main).normalize();
    assert_close(actual, expected, &context);
}

#[test]
fn both_axes_are_aligned() {
    let axes = [Vec3::new(1.0, 2.0, 2.0), Vec3::new(3.0, -1.0, 0.5)];
    assert_aligned(axes, [Vec3::new(2.0, -1.0, 4.0), Vec3::new(1.0, 1.0, 0.0)]);
    assert_aligned(axes, axes);
    assert_aligned([Vec3::X, Vec3::Y], [Vec3::NEG_X, Vec3::Z]);
}

/// The half turn that is left after the main axis is aligned has to be around that axis.
#[test]
fn the_second_axis_can_point_the_other_way() {
    assert_aligned([Vec3::X, Vec3::Y], [Vec3::X, Vec3::NEG_Y]);
    assert_aligned([Vec3::Z, Vec3::X], [Vec3::Z, Vec3::NEG_X]);
    let axes = [Vec3::new(1.0, 2.0, 2.0), Vec3::new(3.0, -1.0, 0.5)];
    assert_aligned(axes, [axes[0], -axes[1]]);
    // So close to the opposite that rounding makes it the same.
    assert_aligned([Vec3::X, Vec3::Y], [Vec3::X, Vec3::new(0.0, -1.0, 1e-5)]);
}

#[test]
fn missing_axes_are_replaced_as_documented() {
    let [mut transform, mut expected] = [SAMPLE; 2];
    transform.align(Vec3::ZERO, Vec3::Z, Vec3::ZERO, Vec3::X);
    expected.align(Vec3::X, Vec3::Z, Vec3::Y, Vec3::X);
    assert_eq!(transform, expected);
    transform.align(Vec3::Y, Vec3::ZERO, Vec3::Z, Vec3::ZERO);
    expected.align(Vec3::Y, Vec3::X, Vec3::Z, Vec3::Y);
    assert_eq!(transform, expected);
}

#[test]
fn a_parallel_second_axis_is_ignored() {
    let expected = Quat::from_rotation_arc(Vec3::X, Vec3::Z);
    let parallel_axes = SAMPLE.aligned_by(Vec3::X, Vec3::Z, Vec3::X, Vec3::Y);
    assert_eq!(parallel_axes.rotation, expected);
    let parallel_directions = SAMPLE.aligned_by(Vec3::X, Vec3::Z, Vec3::Y, Vec3::NEG_Z);
    assert_eq!(parallel_directions.rotation, expected);
}
