//! Tests of how transforms are made, taken apart, combined and applied.

use super::{assert_close, CYCLE, QUARTER_TURN, SAMPLE, TOLERANCE};
use crate::{
    components::{GlobalTransform, Transform},
    traits::TransformPoint,
};
use bevy_math::{Affine3A, Dir3, Isometry3d, Mat4, Quat, Vec3, Vec3A};

const POINT: Vec3 = Vec3::new(1.0, 2.0, -1.0);
/// The scale makes (2, 6, -5) of the point, and a quarter turn (-6, 2, -5).
const SCALED_AND_TURNED: Vec3 = Vec3::new(-6.0, 2.0, -5.0);
const TRANSFORMED: Vec3 = Vec3::new(1.0, 13.0, 8.0);
/// The same without the scale.
const TURNED_AND_MOVED: Vec3 = Vec3::new(5.0, 12.0, 12.0);

#[test]
fn points_are_scaled_then_turned_then_moved() {
    let global = GlobalTransform::from(SAMPLE);
    assert_close(SAMPLE.transform_point(POINT), TRANSFORMED, "local");
    assert_close(SAMPLE * POINT, TRANSFORMED, "local operator");
    assert_close(global.transform_point(POINT), TRANSFORMED, "global");
    assert_close(global * POINT, TRANSFORMED, "global operator");
}

#[test]
fn vectors_are_not_moved() {
    let global = GlobalTransform::from(SAMPLE);
    assert_close(SAMPLE.transform_vector(POINT), SCALED_AND_TURNED, "local");
    assert_close(global.transform_vector(POINT), SCALED_AND_TURNED, "global");
}

/// Goes through the trait, even where the type has a method of the same name.
fn through_trait(transform: &impl TransformPoint) -> Vec3 {
    transform.transform_point(POINT.to_array())
}

#[test]
fn every_type_with_the_trait_transforms_points() {
    assert_close(through_trait(&SAMPLE), TRANSFORMED, "Transform");
    let global = GlobalTransform::from(SAMPLE);
    assert_close(through_trait(&global), TRANSFORMED, "GlobalTransform");
    let matrix: Mat4 = SAMPLE.to_matrix();
    assert_close(through_trait(&matrix), TRANSFORMED, "Mat4");
    let affine: Affine3A = SAMPLE.compute_affine();
    assert_close(through_trait(&affine), TRANSFORMED, "Affine3A");
    let isometry: Isometry3d = SAMPLE.to_isometry();
    assert_close(through_trait(&isometry), TURNED_AND_MOVED, "Isometry3d");
}

#[test]
fn constructors_leave_the_other_parts_alone() {
    let Transform {
        translation,
        rotation,
        scale,
    } = SAMPLE;
    let identity = Transform::IDENTITY;
    assert_eq!(Transform::default(), identity);
    assert_eq!(identity.transform_point(POINT), POINT);

    let moved = Transform {
        translation,
        ..identity
    };
    assert_eq!(Transform::from_xyz(7.0, 11.0, 13.0), moved);
    assert_eq!(Transform::from_translation(translation), moved);
    let turned = Transform {
        rotation,
        ..identity
    };
    assert_eq!(Transform::from_rotation(rotation), turned);
    assert_eq!(
        Transform::from_scale(scale),
        Transform { scale, ..identity }
    );
    assert_eq!(
        Transform::from_isometry(Isometry3d::new(translation, rotation)),
        Transform {
            scale: Vec3::ONE,
            ..SAMPLE
        }
    );
    let built = identity
        .with_translation(translation)
        .with_rotation(rotation)
        .with_scale(scale);
    assert_eq!(built, SAMPLE);
}

#[test]
fn global_constructors_match_the_local_ones() {
    let Transform {
        translation,
        rotation,
        scale,
    } = SAMPLE;
    let isometry = Isometry3d::new(translation, rotation);
    for (global, local) in [
        (GlobalTransform::default(), Transform::IDENTITY),
        (
            GlobalTransform::from_xyz(7.0, 11.0, 13.0),
            Transform::from_translation(translation),
        ),
        (
            GlobalTransform::from_rotation(rotation),
            Transform::from_rotation(rotation),
        ),
        (
            GlobalTransform::from_scale(scale),
            Transform::from_scale(scale),
        ),
        (
            GlobalTransform::from_isometry(isometry),
            Transform::from_isometry(isometry),
        ),
        (GlobalTransform::from(SAMPLE.to_matrix()), SAMPLE),
    ] {
        let expected = local.compute_affine();
        assert!(
            global.affine().abs_diff_eq(expected, TOLERANCE),
            "{local:?}"
        );
    }
}

#[test]
fn matrices_and_global_transforms_can_be_taken_apart() {
    let global = GlobalTransform::from(SAMPLE);
    assert!(global
        .to_matrix()
        .abs_diff_eq(SAMPLE.to_matrix(), TOLERANCE));
    for (name, transform) in [
        ("matrix", Transform::from_matrix(SAMPLE.to_matrix())),
        ("global", Transform::from(global)),
    ] {
        assert_close(transform.translation, SAMPLE.translation, name);
        assert_close(transform.scale, SAMPLE.scale, name);
        assert!(
            transform.rotation.abs_diff_eq(QUARTER_TURN, TOLERANCE),
            "{name}"
        );
    }

    assert_close(global.translation(), SAMPLE.translation, "translation");
    assert_close(
        global.translation_vec3a(),
        SAMPLE.translation,
        "aligned translation",
    );
    assert!(global.rotation().abs_diff_eq(QUARTER_TURN, TOLERANCE));
    let point = global.to_isometry().transform_point(POINT);
    assert_close(point, TURNED_AND_MOVED, "isometry");
}

#[test]
fn the_radius_reaches_the_corner_of_the_extents() {
    let global = GlobalTransform::from(SAMPLE);
    // The corner (1, 2, 1) becomes (2, 6, 5) after the scale. Turning keeps its length.
    let radius = global.radius_vec3a(Vec3A::new(1.0, 2.0, 1.0));
    assert!((radius - 65_f32.sqrt()).abs() < TOLERANCE, "{radius}");
}

#[test]
fn products_apply_the_right_side_first() {
    let right = Transform {
        translation: Vec3::new(-1.0, 4.0, 2.0),
        rotation: CYCLE,
        scale: Vec3::new(3.0, 0.5, 2.0),
    };
    let expected = SAMPLE.transform_point(right.transform_point(POINT));
    let [global_left, global_right] = [SAMPLE, right].map(GlobalTransform::from);
    assert_close(global_left * global_right * POINT, expected, "both global");
    assert_close(global_left * right * POINT, expected, "global and local");
    assert_close(SAMPLE * global_right * POINT, expected, "local and global");
}

#[test]
fn local_products_multiply_each_part() {
    let right = Transform {
        translation: Vec3::new(-1.0, 4.0, 2.0),
        rotation: CYCLE,
        scale: Vec3::new(3.0, 0.5, 2.0),
    };
    let product = SAMPLE * right;
    // The scale makes (-2, 12, 10) of the translation, and the quarter turn (-12, -2, 10).
    assert_close(
        product.translation,
        Vec3::new(-5.0, 9.0, 23.0),
        "translation",
    );
    assert_close(product.scale, Vec3::new(6.0, 1.5, 10.0), "scale");
    // X turns to Y and then to -X, Y turns to Z and stays there.
    assert_close(product.rotation * Vec3::X, Vec3::NEG_X, "right");
    assert_close(product.rotation * Vec3::Y, Vec3::Z, "up");
}

#[test]
fn a_part_that_is_not_finite_is_noticed() {
    assert!(SAMPLE.is_finite());
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let vector = Vec3::new(1.0, invalid, 2.0);
        assert!(!SAMPLE.with_translation(vector).is_finite());
        assert!(!SAMPLE.with_scale(vector).is_finite());
        let rotation = Quat::from_xyzw(0.0, 0.0, invalid, 1.0);
        assert!(!SAMPLE.with_rotation(rotation).is_finite());
    }
}

#[test]
fn directions_follow_the_rotation_only() {
    let local = SAMPLE.with_rotation(CYCLE);
    let global = GlobalTransform::from(local);
    let directions: [(&str, Dir3, Dir3, Vec3); 6] = [
        ("right", local.right(), global.right(), Vec3::Y),
        ("left", local.left(), global.left(), Vec3::NEG_Y),
        ("up", local.up(), global.up(), Vec3::Z),
        ("down", local.down(), global.down(), Vec3::NEG_Z),
        ("back", local.back(), global.back(), Vec3::X),
        ("forward", local.forward(), global.forward(), Vec3::NEG_X),
    ];
    for (name, local, global, expected) in directions {
        assert_close(local, expected, name);
        assert_close(global, expected, name);
    }
}

#[cfg(feature = "serialize")]
#[test]
fn missing_fields_get_their_defaults() {
    let transform: Transform = ron::from_str("(translation: (7.0, 11.0, 13.0))").unwrap();
    assert_eq!(transform, Transform::from_xyz(7.0, 11.0, 13.0));
}
