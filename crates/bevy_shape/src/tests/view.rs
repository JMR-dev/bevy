//! Rays, planes and what a camera sees.

use super::{assert_close, moved_3d};
use crate::{HalfSpace, InfinitePlane3d, Plane2d, Ray2d, Ray3d, ViewFrustum};
use bevy_math::{vec2, vec3, vec4, Dir2, Dir3, Mat4, Vec2, Vec3, Vec3A};

#[test]
fn rays_meet_planes() {
    let ray = Ray2d::new(vec2(1.0, 2.0), Dir2::from_xy(3.0, 4.0).unwrap());
    assert_close(ray.get_point(5.0), vec2(4.0, 6.0), "point");
    // The plane is the line where y is 10. That is 10 along the ray, which rises 8 there.
    let plane = Plane2d::new(Vec2::NEG_Y);
    let meeting = ray.plane_intersection_point(vec2(-3.0, 10.0), plane);
    assert_close(meeting.unwrap(), vec2(7.0, 10.0), "meeting");
    assert_eq!(ray.plane_intersection_point(vec2(-3.0, 1.0), plane), None);

    let direction = Dir3::new(vec3(2.0, 3.0, 6.0)).unwrap();
    let ray = Ray3d::new(vec3(1.0, 2.0, 3.0), direction);
    assert_close(ray.get_point(7.0), vec3(3.0, 5.0, 9.0), "point");
    let plane = InfinitePlane3d::new(Vec3::Z);
    let meeting = ray.plane_intersection_point(vec3(8.0, 8.0, 15.0), plane);
    assert_close(meeting.unwrap(), vec3(5.0, 8.0, 15.0), "meeting");
    assert_eq!(ray.plane_intersection_point(Vec3::ZERO, plane), None);
}

#[test]
fn points_are_projected_onto_turned_planes() {
    let plane = InfinitePlane3d::new(vec3(1.0, 2.0, -2.0));
    let isometry = moved_3d();
    let normal = isometry.rotation * *plane.normal;
    let point = vec3(4.0, 7.0, -1.0);
    let projected = plane.project_point(isometry, point);
    let on_plane = Vec3::from(isometry.translation);
    assert_close((projected - on_plane).dot(normal), 0.0, "height");
    // The shortest way is along the normal.
    assert_close((point - projected).cross(normal), Vec3::ZERO, "way");
    let distance = plane.signed_distance(isometry, point);
    assert_close((point - projected).dot(normal), distance, "distance");
}

#[test]
fn half_spaces_are_normalized() {
    let half_space = HalfSpace::new(vec4(0.0, 3.0, -4.0, 10.0));
    assert_close(half_space.normal_d(), vec4(0.0, 0.6, -0.8, 2.0), "normal");
}

const NEAR: f32 = 0.5;
const FAR: f32 = 20.0;

/// Sees as far to the sides as ahead, and half as far up and down. As in Bevy's projections, the
/// depth is 1 at the near plane and 0 at the far one.
fn projection() -> Mat4 {
    let depth = NEAR / (FAR - NEAR);
    Mat4::from_cols(
        vec4(1.0, 0.0, 0.0, 0.0),
        vec4(0.0, 2.0, 0.0, 0.0),
        vec4(0.0, 0.0, depth, -1.0),
        vec4(0.0, 0.0, depth * FAR, 0.0),
    )
}

fn sees(frustum: &ViewFrustum, point: Vec3) -> [bool; 6] {
    let point = Vec3A::from(point);
    frustum
        .half_spaces
        .map(|half_space| half_space.normal().dot(point) + half_space.d() > 0.0)
}

/// Checks a frustum with the given far plane, for a camera that looks along the negative Z axis
/// from `eye`.
#[track_caller]
fn check_frustum(frustum: &ViewFrustum, eye: Vec3, far: f32) {
    let ahead = 5.0;
    let inside = [
        vec3(4.9, 2.4, -ahead),
        vec3(-4.9, -2.4, -ahead),
        vec3(0.0, 0.0, 0.1 - far),
    ];
    for point in inside {
        assert_eq!(sees(frustum, eye + point), [true; 6], "{point}");
    }

    let missing = |point: Vec3| {
        let seen = sees(frustum, eye + point);
        assert_eq!(seen.iter().filter(|seen| !**seen).count(), 1, "{point}");
        seen.iter().position(|seen| !seen).unwrap()
    };
    assert_eq!(missing(vec3(-5.1, 0.0, -ahead)), 0);
    assert_eq!(missing(vec3(5.1, 0.0, -ahead)), 1);
    let above = missing(vec3(0.0, 2.6, -ahead));
    let below = missing(vec3(0.0, -2.6, -ahead));
    assert_eq!(above.min(below), 2);
    assert_eq!(above.max(below), 3);
    let beyond = missing(vec3(0.0, 0.0, -far - 0.1));
    assert_eq!(beyond, ViewFrustum::FAR_PLANE_IDX);

    let corners = frustum.corners().unwrap();
    for (x, y) in [(1.0, 0.5), (1.0, -0.5), (-1.0, 0.5), (-1.0, -0.5)] {
        let expected = eye + vec3(x, y, -1.0) * far;
        let distances = corners.map(|corner| corner.distance(expected));
        let closest = distances.into_iter().fold(f32::INFINITY, f32::min);
        assert!(closest < 0.01, "{expected} is not in {corners:?}");
    }
}

#[test]
fn frustums_hold_what_the_camera_sees() {
    let eye = vec3(3.0, -2.0, 7.0);
    let clip_from_world = projection() * Mat4::from_translation(-eye);
    let frustum = ViewFrustum::from_clip_from_world(&clip_from_world);
    check_frustum(&frustum, eye, FAR);
    let closer =
        ViewFrustum::from_clip_from_world_custom_far(&clip_from_world, &eye, &Vec3::Z, 8.0);
    check_frustum(&closer, eye, 8.0);
}
