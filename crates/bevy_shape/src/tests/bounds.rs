//! Bounding volumes, compared with the points of the shapes that they are around.

use super::{assert_close, moved_2d, moved_3d};
use crate::{
    Aabb2d, Aabb3d, AabbCast2d, AabbCast3d, Arc2d, Bounded2d, Bounded3d, BoundedExtrusion,
    BoundingCircle, BoundingCircleCast, BoundingSphere, BoundingSphereCast, BoundingVolume,
    CircularSector, ConicalFrustum, ConvexPolygon, Cuboid, Ellipse, Extrusion, IntersectsVolume,
    Primitive2d, Ray2d, Ray3d, RayCast2d, RayCast3d, Rectangle, Ring, Segment2d, Triangle2d,
    Triangle3d,
};
use alloc::vec::Vec;
use bevy_math::{
    vec2, vec3, vec3a, Dir2, Dir3, Isometry2d, Isometry3d, Quat, Rot2, Vec2, Vec3, Vec3A,
};
use core::f32::consts::{FRAC_PI_2, TAU};

/// Bounds of round shapes come from `sqrt(1 - x²)`. Close to 0, rounding makes it wrong by up to
/// `sqrt(f32::EPSILON)`, or 0.0003, times a radius of up to 4.
const TOLERANCE: f32 = 3e-3;

fn unit_circle() -> impl Iterator<Item = Vec2> {
    (0..720).map(|step| Vec2::from_angle(step as f32 / 720.0 * TAU))
}

/// Checks that a shape's box and circle hold all the points, and that both touch some.
#[track_caller]
fn check_2d(shape: &impl Bounded2d, points: impl IntoIterator<Item = Vec2>) {
    let points: Vec<Vec2> = points.into_iter().collect();
    for isometry in [Isometry2d::IDENTITY, moved_2d()] {
        let moved = || points.iter().map(|point| isometry * *point);
        let aabb = shape.aabb_2d(isometry);
        let min = moved().reduce(Vec2::min).unwrap();
        let max = moved().reduce(Vec2::max).unwrap();
        assert!(aabb.min.abs_diff_eq(min, TOLERANCE), "{aabb:?}, not {min}");
        assert!(aabb.max.abs_diff_eq(max, TOLERANCE), "{aabb:?}, not {max}");
        let circle = shape.bounding_circle(isometry);
        let distances = moved().map(|point| point.distance(circle.center));
        let farthest = distances.fold(0.0, f32::max);
        assert!((circle.radius() - farthest).abs() < TOLERANCE, "{circle:?}");
    }
}

/// Checks that a shape's box and sphere hold all the points, and that both touch some.
#[track_caller]
fn check_3d(shape: &impl Bounded3d, points: impl IntoIterator<Item = Vec3>) {
    let points: Vec<Vec3> = points.into_iter().collect();
    let turned = Isometry3d::from_rotation(Quat::from_rotation_x(FRAC_PI_2));
    for isometry in [Isometry3d::IDENTITY, turned, moved_3d()] {
        let moved = || points.iter().map(|point| isometry * Vec3A::from(*point));
        let aabb = shape.aabb_3d(isometry);
        let min = moved().reduce(Vec3A::min).unwrap();
        let max = moved().reduce(Vec3A::max).unwrap();
        assert!(aabb.min.abs_diff_eq(min, TOLERANCE), "{aabb:?}, not {min}");
        assert!(aabb.max.abs_diff_eq(max, TOLERANCE), "{aabb:?}, not {max}");
        let sphere = shape.bounding_sphere(isometry);
        let distances = moved().map(|point| point.distance(sphere.center));
        let farthest = distances.fold(0.0, f32::max);
        assert!((sphere.radius() - farthest).abs() < TOLERANCE, "{sphere:?}");
    }
}

/// The points of both ends of an extrusion with a depth of 3.
fn both_ends(points: impl IntoIterator<Item = Vec2>) -> impl Iterator<Item = Vec3> {
    points
        .into_iter()
        .flat_map(|point| [point.extend(-1.5), point.extend(1.5)])
}

/// No two sides are equal, and no side is parallel to an axis.
const OBTUSE: [Vec2; 3] = [vec2(-3.0, -1.0), vec2(5.0, 0.5), vec2(1.0, 1.5)];
const ACUTE: [Vec2; 3] = [vec2(-3.0, -1.0), vec2(5.0, 0.5), vec2(1.0, 6.0)];

#[test]
fn full_arcs_and_sectors_are_as_large_as_circles() {
    let circle = || unit_circle().map(|point| point * 2.0);
    // More than half a turn to each side.
    check_2d(&Arc2d::new(2.0, 3.5), circle());
    check_2d(&CircularSector::new(2.0, 3.5), circle());
}

#[test]
fn polygons_touch_their_bounds() {
    let mut vertices = OBTUSE;
    for _ in 0..3 {
        let [a, b, c] = vertices;
        check_2d(&Triangle2d::new(a, b, c), vertices);
        vertices.rotate_left(1);
    }
    let vertices = [ACUTE[0], ACUTE[1], ACUTE[2], vec2(-2.0, 4.0)];
    check_2d(&ConvexPolygon::new(vertices).unwrap(), vertices);
    let [a, b, c] = ACUTE;
    let outer = Triangle2d::new(a, b, c);
    check_2d(
        &Ring::new(outer, Triangle2d::new(a * 0.1, b * 0.1, c * 0.1)),
        ACUTE,
    );
}

#[test]
fn elliptic_extrusions_touch_their_bounds() {
    let ellipse = Extrusion::new(Ellipse::new(4.0, 2.0), 3.0);
    let outline = unit_circle().map(|point| point * vec2(4.0, 2.0));
    check_3d(&ellipse, both_ends(outline));
}

#[test]
fn extruded_segments_can_be_anywhere() {
    let (start, end) = (vec2(1.0, 2.0), vec2(4.0, 6.0));
    let segment = Extrusion::new(Segment2d::new(start, end), 3.0);
    check_3d(&segment, both_ends([start, end]));
}

#[test]
fn extruded_rings_are_as_large_as_the_outer_shape() {
    let ring = Ring::new(Rectangle::new(8.0, 6.0), Rectangle::new(4.0, 2.0));
    let corners = [
        vec2(4.0, 3.0),
        vec2(4.0, -3.0),
        vec2(-4.0, 3.0),
        vec2(-4.0, -3.0),
    ];
    check_3d(&Extrusion::new(ring, 3.0), both_ends(corners));
}

/// A shape that only has 2D bounds of its own, as a user could define it.
struct Custom(Triangle2d);

impl Primitive2d for Custom {}
impl BoundedExtrusion for Custom {}
impl Bounded2d for Custom {
    fn aabb_2d(&self, isometry: impl Into<Isometry2d>) -> Aabb2d {
        self.0.aabb_2d(isometry)
    }

    fn bounding_circle(&self, isometry: impl Into<Isometry2d>) -> BoundingCircle {
        self.0.bounding_circle(isometry)
    }
}

#[test]
fn extrusions_of_custom_shapes_get_tight_bounds() {
    for vertices in [ACUTE, OBTUSE] {
        let [a, b, c] = vertices;
        let custom = Extrusion::new(Custom(Triangle2d::new(a, b, c)), 3.0);
        check_3d(&custom, both_ends(vertices));
    }
}

#[test]
fn cones_can_be_wider_at_the_top() {
    // Flat enough that the smallest sphere is around the wider end.
    let frustum = ConicalFrustum {
        radius_top: 4.0,
        radius_bottom: 1.0,
        height: 2.0,
    };
    let points = unit_circle().flat_map(|Vec2 { x, y: z }| {
        let (top, bottom) = (vec3(4.0 * x, 1.0, 4.0 * z), vec3(x, -1.0, z));
        [top, bottom]
    });
    check_3d(&frustum, points);
}

#[test]
fn triangles_in_space_turn_with_their_bounds() {
    for [a, b, c] in [ACUTE, OBTUSE] {
        let vertices = [a.extend(1.0), b.extend(-2.0), c.extend(0.5)];
        let [a, b, c] = vertices;
        check_3d(&Triangle3d::new(a, b, c), vertices);
    }
}

#[test]
fn boxes_and_round_volumes_convert_into_each_other() {
    let aabb = Aabb2d {
        min: vec2(1.0, 2.0),
        max: vec2(7.0, 10.0),
    };
    let circle = aabb.bounding_circle();
    assert_eq!(circle, BoundingCircle::new(vec2(4.0, 6.0), 5.0));
    assert_eq!(
        circle.aabb_2d(),
        Aabb2d::new(vec2(4.0, 6.0), vec2(5.0, 5.0))
    );
    assert_eq!((circle.center(), circle.half_size()), (vec2(4.0, 6.0), 5.0));

    // Half of the diagonal of 4 by 6 by 12 is 7.
    let aabb = Aabb3d::from_min_max(vec3(1.0, 2.0, 3.0), vec3(5.0, 8.0, 15.0));
    assert_eq!(aabb, Aabb3d::new(vec3(3.0, 5.0, 9.0), vec3(2.0, 3.0, 6.0)));
    let sphere = aabb.bounding_sphere();
    assert_eq!(sphere, BoundingSphere::new(vec3(3.0, 5.0, 9.0), 7.0));
    let around = Aabb3d::new(vec3(3.0, 5.0, 9.0), Vec3::splat(7.0));
    assert_eq!(sphere.aabb_3d(), around);
    assert_eq!(sphere.half_size(), 7.0);
    let cuboid = Aabb3d::from(Cuboid::new(4.0, 6.0, 12.0));
    assert_eq!(cuboid, Aabb3d::new(Vec3::ZERO, vec3(2.0, 3.0, 6.0)));
}

#[test]
fn round_volumes_move_and_turn() {
    let circle = BoundingCircle::new(vec2(4.0, 6.0), 5.0);
    let moved = circle.translated_by(vec2(1.0, -2.0));
    assert_eq!(moved, BoundingCircle::new(vec2(5.0, 4.0), 5.0));
    let turned = circle.rotated_by(Rot2::FRAC_PI_2);
    assert_close(turned.center, vec2(-6.0, 4.0), "turned");
    assert_eq!(turned.radius(), 5.0);
}

#[test]
fn round_volumes_intersect_boxes() {
    // 3 to the right and 4 above the box, so 5 away from its corner.
    let corner = Aabb2d::new(Vec2::ZERO, Vec2::ONE);
    assert!(BoundingCircle::new(vec2(4.0, 5.0), 5.0).intersects(&corner));
    assert!(!BoundingCircle::new(vec2(4.0, 5.0), 4.9).intersects(&corner));
    // 2, 3 and 6 away, so 7 in total.
    let corner = Aabb3d::new(Vec3::ZERO, Vec3::ONE);
    assert!(BoundingSphere::new(vec3(3.0, 4.0, 7.0), 7.0).intersects(&corner));
    assert!(!BoundingSphere::new(vec3(3.0, 4.0, 7.0), 6.9).intersects(&corner));
}

#[test]
fn spheres_can_be_anywhere_when_looking_for_the_closest_point() {
    let sphere = BoundingSphere::new(vec3(10.0, 1.0, 1.0), 2.0);
    let closest = sphere.closest_point(vec3(15.0, 1.0, 1.0));
    assert_close(closest, vec3a(12.0, 1.0, 1.0), "outside");
    let inside = vec3a(9.0, 1.5, 1.0);
    assert_eq!(sphere.closest_point(inside), inside);
}

#[test]
fn casts_can_be_made_from_rays() {
    let ray = Ray2d::new(vec2(-5.0, 1.0), Dir2::X);
    let cast = RayCast2d::from_ray(ray, 20.0);
    assert_eq!(cast.direction_recip(), vec2(1.0, f32::INFINITY));
    let target = Aabb2d::new(vec2(4.0, 0.0), Vec2::splat(2.0));
    assert_eq!(cast.aabb_intersection_at(&target), Some(7.0));
    let aabb = Aabb2d::new(Vec2::ZERO, Vec2::ONE);
    let cast = AabbCast2d::from_ray(aabb, ray, 20.0);
    assert_eq!(cast.aabb_collision_at(target), Some(6.0));
    let circle = BoundingCircle::new(Vec2::ZERO, 1.0);
    let cast = BoundingCircleCast::from_ray(circle, ray, 20.0);
    let target = BoundingCircle::new(vec2(4.0, 1.0), 2.0);
    assert_eq!(cast.circle_collision_at(target), Some(6.0));

    let ray = Ray3d::new(vec3(-5.0, 1.0, 2.0), Dir3::X);
    let cast = RayCast3d::from_ray(ray, 20.0);
    let infinity = f32::INFINITY;
    assert_eq!(cast.direction_recip(), vec3a(1.0, infinity, infinity));
    let target = Aabb3d::new(vec3(4.0, 0.0, 1.0), Vec3::splat(2.0));
    assert_eq!(cast.aabb_intersection_at(&target), Some(7.0));
    let aabb = Aabb3d::new(Vec3::ZERO, Vec3::ONE);
    let cast = AabbCast3d::from_ray(aabb, ray, 20.0);
    assert_eq!(cast.aabb_collision_at(target), Some(6.0));
    let sphere = BoundingSphere::new(Vec3::ZERO, 1.0);
    let cast = BoundingSphereCast::from_ray(sphere, ray, 20.0);
    let target = BoundingSphere::new(vec3(4.0, 1.0, 2.0), 2.0);
    assert_eq!(cast.sphere_collision_at(target), Some(6.0));
    let short = BoundingSphereCast::from_ray(sphere, ray, 5.0);
    assert_eq!(short.sphere_collision_at(target), None);
}
