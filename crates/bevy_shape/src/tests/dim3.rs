//! 3D shapes: documented defaults, constructors, planes, segments and tetrahedra.

use super::{assert_close, moved_3d};
use crate::{
    Capsule3d, Cone, ConicalFrustum, Cuboid, Cylinder, InfinitePlane3d, Measured2d, Measured3d,
    Plane3d, Polyline3d, Ray3d, Segment3d, Sphere, Tetrahedron, Torus, Triangle3d,
};
use bevy_math::{vec2, vec3, Dir3, InvalidDirectionError, Quat, Vec3};
use core::f32::consts::FRAC_PI_2;

#[test]
fn defaults_are_as_documented() {
    let half = Vec3::splat(0.5);
    assert_eq!(Sphere::default(), Sphere::new(0.5));
    assert_eq!(InfinitePlane3d::default().normal, Dir3::Y);
    assert_eq!(Cuboid::default().half_size, half);
    assert_eq!(Cylinder::default(), Cylinder::new(0.5, 1.0));
    assert_eq!(Capsule3d::default(), Capsule3d::new(0.5, 1.0));
    assert_eq!(Cone::default(), Cone::new(0.5, 1.0));
    let frustum = ConicalFrustum {
        radius_top: 0.25,
        radius_bottom: 0.5,
        height: 0.5,
    };
    assert_eq!(ConicalFrustum::default(), frustum);
    // Minor radius 0.25 and major radius 0.75.
    assert_eq!(Torus::default(), Torus::new(0.5, 1.0));
    let ends = [vec3(-0.5, 0.0, 0.0), vec3(0.5, 0.0, 0.0)];
    assert_eq!(Segment3d::default().vertices, ends);
    assert_eq!(Polyline3d::default().vertices, ends);
}

#[test]
fn shapes_have_sizes() {
    assert_eq!(Cuboid::from_length(3.0), Cuboid::new(3.0, 3.0, 3.0));
    assert_eq!(Cuboid::new(3.0, 5.0, 7.0).size(), vec3(3.0, 5.0, 7.0));
    let plane = Plane3d::new(vec3(0.0, 0.0, -2.0), vec2(1.5, 2.5));
    assert_eq!(plane.normal, Dir3::NEG_Z);
    // 3 by 5.
    assert_eq!(plane.area(), 15.0);
    assert_eq!(plane.perimeter(), 16.0);
}

#[test]
fn planes_can_be_laid_onto_the_xy_plane_and_back() {
    let plane = InfinitePlane3d::new(vec3(1.0, 2.0, -2.0));
    let origin = vec3(4.0, 0.0, 1.0);
    let onto_plane = plane.isometry_from_xy(origin);
    for point in [vec3(0.0, 0.0, 0.0), vec3(3.0, -2.0, 0.0)] {
        let on_plane = onto_plane * point;
        let height = (on_plane - origin).dot(*plane.normal);
        assert_close(height, 0.0, "height above the plane");
        let back = plane.isometry_into_xy(origin) * on_plane;
        assert_close(back, point, "there and back");
    }
}

/// From (1, 2, 3) to (3, 5, 9), which is 7 long.
const SEGMENT: Segment3d = Segment3d::new(vec3(1.0, 2.0, 3.0), vec3(3.0, 5.0, 9.0));

#[track_caller]
fn check_ends(segment: Segment3d, start: Vec3, end: Vec3) {
    assert_close(segment.point1(), start, "start");
    assert_close(segment.point2(), end, "end");
}

#[test]
fn segments_have_length_and_direction() {
    assert_eq!(SEGMENT.length_squared(), 49.0);
    assert_eq!(SEGMENT.scaled_direction(), vec3(2.0, 3.0, 6.0));
    let direction = vec3(2.0, 3.0, 6.0) / 7.0;
    assert_close(*SEGMENT.direction(), direction, "direction");
    let point = Segment3d::new(Vec3::ONE, Vec3::ONE);
    assert_eq!(point.try_direction(), Err(InvalidDirectionError::Zero));
}

#[test]
#[should_panic(expected = "Failed to compute the direction")]
fn a_point_has_no_direction() {
    Segment3d::new(Vec3::ONE, Vec3::ONE).direction();
}

#[test]
fn segments_can_be_made_from_what_describes_them() {
    let (start, end) = (vec3(1.0, 2.0, 3.0), vec3(3.0, 5.0, 9.0));
    assert_eq!(Segment3d::from([start, end]), SEGMENT);
    assert_eq!(Segment3d::from((start, end)), SEGMENT);
    let direction = Dir3::new(end - start).unwrap();
    let ray = Ray3d::new(start, direction);
    check_ends(Segment3d::from_ray_and_length(ray, 7.0), start, end);
    let half = vec3(1.0, 1.5, 3.0);
    let from_vector = Segment3d::from_scaled_direction(end - start);
    check_ends(from_vector, -half, half);
    let from_length = Segment3d::from_direction_and_length(direction, 7.0);
    check_ends(from_length, -half, half);
}

#[test]
fn segments_move_and_turn() {
    // From X to Y, so (x, y, z) becomes (-y, x, z).
    let quarter = Quat::from_rotation_z(FRAC_PI_2);
    let rotated = SEGMENT.rotated(quarter);
    check_ends(rotated, vec3(-2.0, 1.0, 3.0), vec3(-5.0, 3.0, 9.0));
    let around_start = SEGMENT.rotated_around(quarter, vec3(1.0, 2.0, 3.0));
    check_ends(around_start, vec3(1.0, 2.0, 3.0), vec3(-2.0, 4.0, 9.0));
    // The center is (2, 3.5, 6).
    let around_center = SEGMENT.rotated_around_center(quarter);
    check_ends(around_center, vec3(3.5, 2.5, 3.0), vec3(0.5, 4.5, 9.0));
    let half = vec3(1.0, 1.5, 3.0);
    check_ends(SEGMENT.centered(), -half, half);
    let translated = SEGMENT.translated(vec3(10.0, -1.0, 0.5));
    check_ends(translated, vec3(11.0, 1.0, 3.5), vec3(13.0, 4.0, 9.5));
    let resized = SEGMENT.resized(14.0);
    check_ends(resized, vec3(0.0, 0.5, 0.0), vec3(4.0, 6.5, 12.0));
    check_ends(SEGMENT.reversed(), SEGMENT.point2(), SEGMENT.point1());
    let isometry = moved_3d();
    let [start, end] = SEGMENT.vertices.map(|point| isometry * point);
    check_ends(SEGMENT.transformed(isometry), start, end);
}

#[test]
fn polylines_are_divided_evenly() {
    let (start, end) = (vec3(1.0, 2.0, 0.0), vec3(4.0, -4.0, 3.0));
    let line = Polyline3d::with_subdivisions(start, end, 2);
    let expected = [start, vec3(2.0, 0.0, 1.0), vec3(3.0, -2.0, 2.0), end];
    assert_eq!(line.vertices, expected);
}

#[test]
fn degenerate_triangles_are_centered_on_their_largest_side() {
    // On a line, with the largest side between each pair in turn.
    let mut points = [
        vec3(1.0, 1.0, 0.0),
        vec3(3.0, 3.0, 4.0),
        vec3(2.0, 2.0, 2.0),
    ];
    for _ in 0..3 {
        let [a, b, c] = points;
        let center = Triangle3d::new(a, b, c).circumcenter();
        assert_close(center, vec3(2.0, 2.0, 2.0), "center");
        points.rotate_left(1);
    }
}

#[test]
fn faces_of_a_tetrahedron_enclose_it() {
    let [a, b, c, d] = [
        vec3(1.0, 0.0, 0.5),
        vec3(4.0, 1.0, 0.0),
        vec3(0.0, 5.0, 1.0),
        vec3(1.0, 1.0, 6.0),
    ];
    let outward = Tetrahedron::new(a, b, c, d);
    assert!(outward.signed_volume() > 0.0);
    let inward = Tetrahedron::new(b, a, c, d);
    for (tetrahedron, sign) in [(outward, 1.0), (inward, -1.0)] {
        let faces = tetrahedron.faces();
        // The divergence theorem adds up the pyramids between each face and the origin.
        let volume: f32 = faces
            .iter()
            .map(|face| face.vertices[0].dot(face.vertices[1].cross(face.vertices[2])) / 6.0)
            .sum();
        assert_close(volume, tetrahedron.signed_volume(), "volume");
        let area: f32 = faces.iter().map(Measured2d::area).sum();
        assert_close(area, tetrahedron.area(), "area");
        for face in faces {
            let outside = face.centroid() - tetrahedron.centroid();
            let normal = face.normal().unwrap();
            assert!(normal.dot(outside) * sign > 0.0, "{face:?}");
        }
    }
}

#[test]
fn reversed_triangles_face_the_other_way() {
    let triangle = Triangle3d::new(Vec3::X, Vec3::Y * 2.0, Vec3::Z * 3.0);
    let (normal, reversed) = (triangle.normal(), triangle.reversed().normal());
    assert_eq!(normal.unwrap(), -reversed.unwrap());
}
