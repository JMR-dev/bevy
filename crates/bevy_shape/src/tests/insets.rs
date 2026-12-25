//! Insets, checked by measuring how far each side has moved.

use super::assert_close;
use crate::{
    Capsule2d, Circle, CircularSegment, Inset, Rectangle, RegularPolygon, Rhombus, Triangle2d,
};
use alloc::vec::Vec;
use bevy_math::{ops, vec2, Vec2};

/// Checks that each side is parallel to the one before, `distance` closer to the middle.
#[track_caller]
fn check_sides(old: &[Vec2], new: &[Vec2], distance: f32) {
    assert_eq!(old.len(), new.len());
    let middle = old.iter().sum::<Vec2>() / old.len() as f32;
    for index in 0..old.len() {
        let next = (index + 1) % old.len();
        let side = (old[next] - old[index]).normalize();
        let inward = (middle - old[index]).reject_from(side).normalize();
        for corner in [new[index], new[next]] {
            let moved = (corner - old[index]).dot(inward);
            assert_close(moved, distance, "distance of a side");
        }
    }
}

#[test]
fn sides_of_polygons_move_inward() {
    let triangle = Triangle2d::new(vec2(-3.0, -1.0), vec2(5.0, 0.0), vec2(1.0, 6.0));
    let inset = triangle.inset(0.5);
    check_sides(&triangle.vertices, &inset.vertices, 0.5);
    // Outward works too.
    let outset = triangle.inset(-0.5);
    check_sides(&triangle.vertices, &outset.vertices, -0.5);

    let corners = |rhombus: Rhombus| {
        let Vec2 { x, y } = rhombus.half_diagonals;
        [vec2(x, 0.0), vec2(0.0, y), vec2(-x, 0.0), vec2(0.0, -y)]
    };
    let rhombus = Rhombus::new(8.0, 5.0);
    check_sides(&corners(rhombus), &corners(rhombus.inset(0.5)), 0.5);

    let corners = |polygon: RegularPolygon| polygon.vertices(0.3).into_iter().collect::<Vec<_>>();
    let pentagon = RegularPolygon::new(4.0, 5);
    check_sides(&corners(pentagon), &corners(pentagon.inset(0.5)), 0.5);

    let rectangle = Rectangle::new(4.0, 6.0).inset(0.5);
    assert_eq!(rectangle, Rectangle::new(3.0, 5.0));
}

#[test]
fn clockwise_triangles_shrink_too() {
    let triangle = Triangle2d::new(vec2(1.0, 6.0), vec2(5.0, 0.0), vec2(-3.0, -1.0));
    check_sides(&triangle.vertices, &triangle.inset(0.5).vertices, 0.5);
}

#[test]
fn round_sides_move_inward() {
    assert_eq!(Circle::new(3.0).inset(0.5), Circle::new(2.5));
    // The straight part stays as long as it is.
    let capsule = Capsule2d::new(3.0, 4.0).inset(0.5);
    assert_eq!(capsule, Capsule2d::new(2.5, 4.0));

    for half_angle in [1.0, 2.2] {
        let inset = CircularSegment::new(5.0, half_angle).inset(0.5);
        assert_close(inset.radius(), 4.5, "arc");
        // The chord moves up, toward the arc.
        let old_chord = 5.0 * ops::cos(half_angle);
        let new_chord = 4.5 * ops::cos(inset.half_angle());
        assert_close(new_chord, old_chord + 0.5, "chord");
    }
}
