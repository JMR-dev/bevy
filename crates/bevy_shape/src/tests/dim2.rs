//! 2D shapes: documented defaults, constructors, and what a line segment can do.

use super::{assert_close, moved_2d};
use crate::{
    Annulus, Arc2d, Capsule2d, Circle, CircularSector, CircularSegment, ConvexPolygon, Ellipse,
    Measured2d, Plane2d, Polygon, Polyline2d, Ray2d, Rectangle, Rhombus, Ring, Segment2d, ToRing,
    Triangle2d,
};
use bevy_math::{ops, vec2, Dir2, InvalidDirectionError, Rot2, Vec2};

#[test]
fn defaults_are_as_documented() {
    let half = Vec2::splat(0.5);
    assert_eq!(Circle::default(), Circle::new(0.5));
    // It covers two thirds of a circle, where the documentation says one third.
    let arc = Arc2d::default();
    assert_eq!(arc.radius, 0.5);
    assert_eq!(CircularSector::default().arc, arc);
    assert_eq!(CircularSegment::default().arc, arc);
    assert_eq!(Ellipse::default(), Ellipse::new(1.0, 0.5));
    assert_eq!(Annulus::default(), Annulus::new(0.5, 1.0));
    assert_eq!(Rhombus::default().half_diagonals, half);
    assert_eq!(Plane2d::default().normal, Dir2::Y);
    assert_eq!(Rectangle::default().half_size, half);
    // The capsule's length leaves out the semicircles.
    assert_eq!(Capsule2d::default(), Capsule2d::new(0.5, 1.0));
    let corners = [vec2(0.0, 0.5), vec2(-0.5, -0.5), vec2(0.5, -0.5)];
    assert_eq!(Triangle2d::default().vertices, corners);
    let ends = [vec2(-0.5, 0.0), vec2(0.5, 0.0)];
    assert_eq!(Segment2d::default().vertices, ends);
    assert_eq!(Polyline2d::default().vertices, ends);
}

/// The distances from a point on an ellipse to its two foci add up to its longer diameter.
#[test]
fn ellipses_have_foci() {
    let ellipse = Ellipse::from_size(vec2(6.0, 10.0));
    assert_eq!(ellipse, Ellipse::new(3.0, 5.0));
    let focus = Vec2::Y * ellipse.focal_length();
    for angle in [0.0, 0.7, 1.6, 4.0] {
        let point = Vec2::from_angle(angle) * vec2(3.0, 5.0);
        let sum = point.distance(focus) + point.distance(-focus);
        assert_close(sum, 10.0, "sum of distances");
    }
}

#[test]
fn rectangles_have_sizes() {
    assert_eq!(Rectangle::from_length(3.0), Rectangle::new(3.0, 3.0));
    assert_eq!(Rectangle::new(3.0, 5.0).size(), vec2(3.0, 5.0));
}

#[test]
fn a_rhombus_is_closest_at_its_tips() {
    let rhombus = Rhombus::new(4.0, 2.0);
    assert_eq!(rhombus.closest_point(vec2(0.1, 9.0)), vec2(0.0, 1.0));
    assert_eq!(rhombus.closest_point(vec2(-0.1, -9.0)), vec2(0.0, -1.0));
    assert_eq!(rhombus.closest_point(vec2(-9.0, 0.1)), vec2(-2.0, 0.0));
}

/// From (1, 2) to (4, 6), which makes a triangle with sides 3, 4 and 5.
const SEGMENT: Segment2d = Segment2d::new(vec2(1.0, 2.0), vec2(4.0, 6.0));

#[track_caller]
fn check_ends(segment: Segment2d, start: Vec2, end: Vec2) {
    assert_close(segment.point1(), start, "start");
    assert_close(segment.point2(), end, "end");
}

#[test]
fn segments_have_length_direction_and_normals() {
    assert_eq!(SEGMENT.length(), 5.0);
    assert_eq!(SEGMENT.length_squared(), 25.0);
    assert_eq!(SEGMENT.scaled_direction(), vec2(3.0, 4.0));
    assert_close(*SEGMENT.direction(), vec2(0.6, 0.8), "direction");
    // Turned by 90° to the left and to the right.
    assert_eq!(SEGMENT.scaled_left_normal(), vec2(-4.0, 3.0));
    assert_close(*SEGMENT.left_normal(), vec2(-0.8, 0.6), "left");
    assert_eq!(SEGMENT.scaled_right_normal(), vec2(4.0, -3.0));
    assert_close(*SEGMENT.right_normal(), vec2(0.8, -0.6), "right");

    let point = Segment2d::new(Vec2::ONE, Vec2::ONE);
    let zero = Err(InvalidDirectionError::Zero);
    assert_eq!(point.try_direction(), zero);
    assert_eq!(point.try_left_normal(), zero);
    assert_eq!(point.try_right_normal(), zero);
}

#[test]
#[should_panic(expected = "Failed to compute the direction")]
fn a_point_has_no_direction() {
    Segment2d::new(Vec2::ONE, Vec2::ONE).direction();
}

#[test]
#[should_panic(expected = "Failed to compute the left-hand side normal")]
fn a_point_has_no_left_normal() {
    Segment2d::new(Vec2::ONE, Vec2::ONE).left_normal();
}

#[test]
#[should_panic(expected = "Failed to compute the right-hand side normal")]
fn a_point_has_no_right_normal() {
    Segment2d::new(Vec2::ONE, Vec2::ONE).right_normal();
}

#[test]
fn segments_can_be_made_from_what_describes_them() {
    let (start, end) = (vec2(1.0, 2.0), vec2(4.0, 6.0));
    assert_eq!(Segment2d::from([start, end]), SEGMENT);
    assert_eq!(Segment2d::from((start, end)), SEGMENT);
    let direction = Dir2::from_xy(3.0, 4.0).unwrap();
    let ray = Ray2d::new(start, direction);
    check_ends(Segment2d::from_ray_and_length(ray, 5.0), start, end);
    let centered = Segment2d::from_scaled_direction(vec2(3.0, 4.0));
    check_ends(centered, vec2(-1.5, -2.0), vec2(1.5, 2.0));
}

#[test]
fn segments_move_and_turn() {
    let quarter = Rot2::FRAC_PI_2;
    check_ends(SEGMENT.rotated(quarter), vec2(-2.0, 1.0), vec2(-6.0, 4.0));
    let around_start = SEGMENT.rotated_around(quarter, vec2(1.0, 2.0));
    check_ends(around_start, vec2(1.0, 2.0), vec2(-3.0, 5.0));
    // The center is (2.5, 4).
    let around_center = SEGMENT.rotated_around_center(quarter);
    check_ends(around_center, vec2(4.5, 2.5), vec2(0.5, 5.5));
    check_ends(SEGMENT.centered(), vec2(-1.5, -2.0), vec2(1.5, 2.0));
    let translated = SEGMENT.translated(vec2(10.0, -1.0));
    check_ends(translated, vec2(11.0, 1.0), vec2(14.0, 5.0));
    check_ends(SEGMENT.resized(10.0), vec2(-0.5, 0.0), vec2(5.5, 8.0));
    check_ends(SEGMENT.reversed(), vec2(4.0, 6.0), vec2(1.0, 2.0));
    let isometry = moved_2d();
    let [start, end] = SEGMENT.vertices.map(|point| isometry * point);
    check_ends(SEGMENT.transformed(isometry), start, end);
}

#[test]
fn polylines_are_divided_evenly() {
    let (start, end) = (vec2(1.0, 2.0), vec2(4.0, -4.0));
    let line = Polyline2d::with_subdivisions(start, end, 2);
    let expected = [start, vec2(2.0, 0.0), vec2(3.0, -2.0), end];
    assert_eq!(line.vertices, expected);
    let line = Polyline2d::with_subdivisions(start, end, 0);
    assert_eq!(line.vertices, [start, end]);
}

#[test]
fn reversed_triangles_wind_the_other_way() {
    let triangle = Triangle2d::new(vec2(0.0, 1.0), vec2(3.0, 2.0), vec2(1.0, 5.0));
    assert_ne!(
        triangle.winding_order(),
        triangle.reversed().winding_order()
    );
    assert_eq!(triangle.reversed().reversed(), triangle);
    assert_eq!(triangle.reversed().vertices[1], triangle.vertices[1]);
}

#[test]
fn convex_polygons_only_turn_one_way() {
    let convex = [
        vec2(0.0, 0.0),
        vec2(4.0, -1.0),
        vec2(5.0, 3.0),
        vec2(1.0, 4.0),
    ];
    let mut clockwise = convex;
    clockwise.reverse();
    for vertices in [convex, clockwise] {
        let polygon = ConvexPolygon::try_from(Polygon::new(vertices)).unwrap();
        assert_eq!(polygon.vertices(), vertices);
        assert_eq!(Polygon::from(polygon).vertices, vertices);
    }
    // Pushed in, wherever the list starts.
    let mut dented = [convex[0], convex[1], convex[2], vec2(2.0, 1.0)];
    for _ in 0..4 {
        assert!(ConvexPolygon::new(dented).is_err());
        dented.rotate_left(1);
    }
    assert_eq!(ConvexPolygon::new_unchecked(dented).vertices(), dented);
}

#[test]
fn simple_polygons_do_not_touch_themselves() {
    let check = |vertices: [Vec2; 4], simple: bool| {
        assert_eq!(Polygon::new(vertices).is_simple(), simple, "{vertices:?}");
    };
    // The third edge crosses the first one, and only meets it once the others have ended.
    let bow = [
        vec2(0.0, 0.0),
        vec2(5.0, 1.0),
        vec2(2.0, 0.0),
        vec2(0.0, 3.0),
    ];
    check(bow, false);
    check([bow[0], bow[2], bow[1], bow[3]], true);
    // Two edges start at the same height and end at the same height.
    let dent = [
        vec2(0.0, 1.0),
        vec2(0.0, 0.0),
        vec2(2.0, 1.0),
        vec2(1.0, 4.0),
    ];
    check(dent, true);
    // The line through the first edge crosses the third one, but the edge itself doesn't reach it.
    let near = [
        vec2(8.0, 0.0),
        vec2(4.0, 8.0),
        vec2(5.0, 16.0),
        vec2(0.0, 0.0),
    ];
    check(near, true);
}

#[test]
fn rings_are_what_is_left_of_the_outer_shape() {
    let ring = Circle::new(5.0).to_ring(2.0);
    assert_eq!(ring, Ring::new(Circle::new(5.0), Circle::new(3.0)));
    let annulus = Annulus::new(3.0, 5.0);
    assert!(ops::abs(ring.area() - annulus.area()) < 1e-4);
    assert!(ops::abs(ring.perimeter() - annulus.perimeter()) < 1e-4);
    // 6 * 10 - 4 * 8, and 2 * (6 + 10) + 2 * (4 + 8).
    let frame = Ring::from_primitive_and_thickness(Rectangle::new(6.0, 10.0), 1.0);
    assert_close(frame.area(), 28.0, "area");
    assert_close(frame.perimeter(), 56.0, "perimeter");
}
