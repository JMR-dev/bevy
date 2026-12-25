use bevy_math::{Affine2, Vec2};

use super::UiGlobalTransform;

/// With glam's assertions on, as the feature `debug_glam_assert` turns them on, glam
/// panics when it is asked for an inverse that doesn't exist. So this must not ask.
/// `cargo test -p bevy_ui --lib --features bevy_math/debug_glam_assert` shows the
/// difference.
#[test]
fn a_transform_that_scales_to_nothing_has_no_inverse() {
    let flat = UiGlobalTransform::from_scale(Vec2::new(0., 1.));

    assert_eq!(flat.try_inverse(), None);
}

#[test]
fn the_inverse_undoes_the_transform() {
    let affine = Affine2::from_scale_angle_translation(Vec2::new(2., 4.), 0., Vec2::new(10., -6.));
    let point = Vec2::new(3., 5.);

    let inverse = UiGlobalTransform::from(affine).try_inverse().unwrap();

    assert_eq!(
        inverse.transform_point2(affine.transform_point2(point)),
        point
    );
}
