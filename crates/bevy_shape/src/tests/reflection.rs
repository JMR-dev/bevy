//! Reflection rebuilds shapes from dynamic values, and refuses other types.

use super::{moved_2d, moved_3d};
use crate::*;
use alloc::{boxed::Box, format};
use bevy_math::{vec2, vec3, Dir2, Dir3, Mat4, Vec2, Vec3};
use bevy_reflect::{ApplyError, FromReflect, Reflect, ReflectKind};
use core::fmt::Debug;

/// Checks that a dynamic copy still has all that is needed to build the value again, and that a
/// value of another type changes nothing.
#[track_caller]
fn check<T: Reflect + FromReflect + Debug>(mut value: T) {
    let before = format!("{value:?}");
    let dynamic = value.to_dynamic().unwrap();
    let rebuilt = T::from_reflect(&*dynamic).unwrap();
    assert_eq!(format!("{rebuilt:?}"), before);

    let refused = value.set(Box::new(5_u32)).unwrap_err();
    assert_eq!(refused.downcast_ref::<u32>(), Some(&5));
    let error = value.try_apply(&5_u32).unwrap_err();
    let expected = value.reflect_kind();
    assert!(
        matches!(
            error,
            ApplyError::MismatchedKinds { from_kind: ReflectKind::Opaque, to_kind }
                if to_kind == expected
        ),
        "{error}"
    );
    assert_eq!(format!("{value:?}"), before);
}

#[test]
fn flat_shapes_survive_reflection() {
    let points = [vec2(1.0, 2.0), vec2(4.0, 3.0), vec2(2.0, 7.0)];
    check(Circle::new(2.0));
    check(Arc2d::new(2.0, 0.7));
    check(CircularSector::new(2.0, 0.7));
    check(CircularSegment::new(2.0, 0.7));
    check(Ellipse::new(2.0, 3.0));
    check(Annulus::new(2.0, 3.0));
    check(Rhombus::new(2.0, 3.0));
    check(Plane2d::new(vec2(3.0, 4.0)));
    check(Line2d { direction: Dir2::Y });
    check(Segment2d::new(points[0], points[1]));
    check(Polyline2d::new(points));
    check(Triangle2d { vertices: points });
    check(Rectangle::new(2.0, 3.0));
    check(Polygon::new(points));
    check(ConvexPolygon::new(points).unwrap());
    check(RegularPolygon::new(2.0, 5));
    check(Capsule2d::new(2.0, 3.0));
}

#[test]
fn solid_shapes_survive_reflection() {
    let [a, b] = [vec3(1.0, 2.0, 3.0), vec3(4.0, 3.0, 5.0)];
    let [c, d] = [vec3(2.0, 7.0, 1.0), vec3(0.0, 1.0, 9.0)];
    check(Sphere::new(2.0));
    check(Plane3d::new(a, vec2(2.0, 3.0)));
    check(InfinitePlane3d::new(a));
    check(Line3d { direction: Dir3::Z });
    check(Segment3d::new(a, b));
    check(Polyline3d::new([a, b, c]));
    check(Cuboid::new(2.0, 3.0, 4.0));
    check(Cylinder::new(2.0, 3.0));
    check(Capsule3d::new(2.0, 3.0));
    check(Cone::new(2.0, 3.0));
    check(ConicalFrustum {
        radius_top: 2.0,
        radius_bottom: 3.0,
        height: 4.0,
    });
    check(Torus::new(2.0, 3.0));
    check(Triangle3d::new(a, b, c));
    check(Tetrahedron::new(a, b, c, d));
}

#[test]
fn volumes_rays_and_frustums_survive_reflection() {
    let circle = Circle::new(2.0).bounding_circle(moved_2d());
    let sphere = Sphere::new(2.0).bounding_sphere(moved_3d());
    let (flat, solid) = (circle.aabb_2d(), sphere.aabb_3d());
    check(circle);
    check(sphere);
    check(flat);
    check(solid);

    let ray = Ray2d::new(Vec2::ONE, Dir2::NEG_X);
    check(ray);
    check(RayCast2d::from_ray(ray, 5.0));
    check(AabbCast2d::from_ray(flat, ray, 5.0));
    check(BoundingCircleCast::from_ray(circle, ray, 5.0));
    let ray = Ray3d::new(Vec3::ONE, Dir3::NEG_Y);
    check(ray);
    check(RayCast3d::from_ray(ray, 5.0));
    check(AabbCast3d::from_ray(solid, ray, 5.0));
    check(BoundingSphereCast::from_ray(sphere, ray, 5.0));

    check(HalfSpace::new(vec3(1.0, 2.0, 3.0).extend(4.0)));
    let clip_from_world = Mat4::from_scale(vec3(1.0, 2.0, 3.0));
    check(ViewFrustum::from_clip_from_world(&clip_from_world));
}
