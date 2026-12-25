//! Tests of what all directions have in common, and of the compass.

use crate::{
    ops, CompassOctant, CompassQuadrant, Dir2, Dir3, Dir3A, Dir4, IVec2, InvalidDirectionError,
    Vec2, Vec3, Vec3A, Vec4,
};
use alloc::format;
use approx::{assert_abs_diff_eq, assert_abs_diff_ne, assert_ulps_eq, assert_ulps_ne};
#[cfg(debug_assertions)]
use std::panic::catch_unwind;

/// Checks one of the types, for a vector of length 1 whose parts all differ.
macro_rules! check_direction {
    ($dir:ident, $vec:ident, $as_vec:ident, $from_parts:ident, [$x:expr $(, $rest:expr)*]) => {
        let vec = $vec::new($x $(, $rest)*);
        let dir = $dir::new_unchecked(vec);
        assert_eq!($dir::$from_parts($x $(, $rest)*), dir);
        assert_eq!(dir.$as_vec(), vec);
        assert_eq!($vec::from(dir), vec);
        assert_eq!(*-dir, -vec);
        assert_eq!(2.5 * dir, vec * 2.5);
        assert_eq!(format!("{dir}"), format!("{vec}"));

        assert_abs_diff_eq!($dir::try_from(vec * 5.0).unwrap(), dir, epsilon = 1e-6);
        assert_eq!($dir::try_from($vec::ZERO), Err(InvalidDirectionError::Zero));
        let infinite = $vec::splat(f32::INFINITY);
        assert_eq!($dir::try_from(infinite), Err(InvalidDirectionError::Infinite));
        assert_eq!($dir::try_from($vec::NAN), Err(InvalidDirectionError::NaN));

        // An error of 0.001 is only worth a warning, but one of 0.02 is a mistake.
        assert_eq!(*$dir::new_unchecked(vec * 1.001), vec * 1.001);
        #[cfg(debug_assertions)]
        assert!(catch_unwind(|| $dir::new_unchecked(vec * 1.02)).is_err());

        // Four steps between numbers are allowed by default, for each part.
        let off_by = |steps: u32| {
            $dir::new_unchecked($vec::new(f32::from_bits($x.to_bits() + steps) $(, $rest)*))
        };
        assert_ulps_eq!(dir, off_by(4));
        assert_ulps_ne!(dir, off_by(5));
        assert_abs_diff_ne!(dir, off_by(20), epsilon = 1e-6);
    };
}

#[test]
fn all_dimensions_behave_the_same() {
    check_direction!(Dir2, Vec2, as_vec2, from_xy_unchecked, [0.8_f32, -0.6]);
    let [x, y, z] = [6.0_f32 / 7.0, -3.0 / 7.0, 2.0 / 7.0];
    check_direction!(Dir3, Vec3, as_vec3, from_xyz_unchecked, [x, y, z]);
    check_direction!(Dir3A, Vec3A, as_vec3a, from_xyz_unchecked, [x, y, z]);
    let [x, y, z, w] = [10.0_f32 / 11.0, -4.0 / 11.0, 2.0 / 11.0, 1.0 / 11.0];
    check_direction!(Dir4, Vec4, as_vec4, from_xyzw_unchecked, [x, y, z, w]);

    let aligned = Dir3A::from_xyz(6.0, -3.0, 2.0).unwrap();
    assert_eq!(Dir3::from(aligned).as_vec3(), aligned.as_vec3a().to_vec3());
    assert_eq!(Dir3A::from(Dir3::from(aligned)), aligned);
}

#[test]
fn angles_start_at_x_and_go_to_y() {
    let direction = Dir2::from_angle(core::f32::consts::FRAC_PI_6);
    assert_abs_diff_eq!(direction.x, ops::sqrt(0.75), epsilon = 1e-6);
    assert_abs_diff_eq!(direction.y, 0.5, epsilon = 1e-6);
}

/// Clockwise from the north, where the indices start.
const NEIGHBORS: [IVec2; 8] = [
    IVec2::new(0, 1),
    IVec2::new(1, 1),
    IVec2::new(1, 0),
    IVec2::new(1, -1),
    IVec2::new(0, -1),
    IVec2::new(-1, -1),
    IVec2::new(-1, 0),
    IVec2::new(-1, 1),
];

#[test]
fn compass_directions_point_to_their_neighbors() {
    let origin = Vec2::new(3.0, -2.0);
    for (index, neighbor) in NEIGHBORS.into_iter().enumerate() {
        let octant = CompassOctant::from_index(index).unwrap();
        let quadrant = CompassQuadrant::from_index(index / 2).filter(|_| index % 2 == 0);
        let expected = Dir2::new(neighbor.as_vec2()).unwrap();
        assert_abs_diff_eq!(Dir2::from(octant), expected, epsilon = 1e-6);
        if let Some(quadrant) = quadrant {
            assert_eq!(Dir2::from(quadrant), expected);
        }
        for (other, candidate) in NEIGHBORS.into_iter().enumerate() {
            // Neighbors at a right angle, two places further, are in neither direction.
            let is_near = matches!((other + 8 - index) % 8, 0 | 1 | 7);
            let candidate = origin + candidate.as_vec2() * 4.0;
            assert_eq!(octant.is_in_direction(origin, candidate), is_near);
            if let Some(quadrant) = quadrant {
                assert_eq!(quadrant.is_in_direction(origin, candidate), is_near);
            }
        }
    }
}

/// Only an angle that isn't a number leads to such a direction.
#[test]
#[should_panic(expected = "unreachable")]
fn not_a_number_is_in_no_quadrant() {
    let _ = CompassQuadrant::from(Dir2::from_angle(f32::NAN));
}

#[test]
#[should_panic(expected = "unreachable")]
fn not_a_number_is_in_no_octant() {
    let _ = CompassOctant::from(Dir2::from_angle(f32::NAN));
}
