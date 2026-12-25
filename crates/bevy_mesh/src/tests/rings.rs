//! Rings and their extrusions: each triangle has to face away from the shape, in the order of its
//! corners and in their normals. Materials don't draw triangles that face away from the camera.

use crate::{Extrudable, Mesh, MeshBuilder, Meshable};
use bevy_math::{Vec2, Vec3};
use bevy_shape::{
    Capsule2d, Circle, CircularSector, CircularSegment, ConvexPolygon, Ellipse, Extrusion, Inset,
    Primitive2d, Rectangle, RegularPolygon, Rhombus, Ring, ToRing, Triangle2d,
};

const COUNTERCLOCKWISE: [Vec2; 3] = [
    Vec2::new(-5.0, -5.0),
    Vec2::new(5.0, -4.0),
    Vec2::new(0.0, 5.0),
];
const CLOCKWISE: [Vec2; 3] = [
    COUNTERCLOCKWISE[1],
    COUNTERCLOCKWISE[0],
    COUNTERCLOCKWISE[2],
];

const DEPTH: f32 = 3.0;

fn positions(mesh: &Mesh) -> Vec<Vec3> {
    let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
    let positions = positions.as_float3().unwrap();
    positions.iter().copied().map(Vec3::from).collect()
}

/// A shape's corners, which its mesh has in the order of the outline.
fn outline(shape: &impl Meshable) -> Vec<Vec2> {
    let mesh = shape.mesh().build();
    positions(&mesh).into_iter().map(Vec3::truncate).collect()
}

/// Each corner with the one after it.
fn sides(outline: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + Clone {
    let next = outline.iter().cycle().skip(1);
    outline.iter().copied().zip(next.copied())
}

fn area(outline: &[Vec2]) -> f32 {
    let doubled: f32 = sides(outline).map(|(a, b)| a.perp_dot(b)).sum();
    doubled.abs() / 2.0
}

/// Whether a point is inside of an outline without dents, which may go either way around.
fn is_inside(outline: &[Vec2], point: Vec2) -> bool {
    let mut turns = sides(outline).map(|(a, b)| (b - a).perp_dot(point - a));
    turns.clone().all(|turn| turn >= 0.0) || turns.all(|turn| turn <= 0.0)
}

/// A triangle of a mesh: its center, and a vector of the length of its area to where it faces.
struct Face {
    center: Vec3,
    area: Vec3,
}

/// The faces of a mesh. Checks that the normals of their corners point to the same side.
#[track_caller]
fn faces(mesh: &Mesh) -> Vec<Face> {
    let positions = positions(mesh);
    let normals = mesh.attribute(Mesh::ATTRIBUTE_NORMAL).unwrap();
    let normals = normals.as_float3().unwrap();
    let indices: Vec<usize> = mesh.indices().unwrap().iter().collect();
    let mut faces = Vec::new();
    for corners in indices.as_chunks::<3>().0 {
        let [a, b, c] = corners.map(|index| positions[index]);
        let area = (b - a).cross(c - a) / 2.0;
        // Two rings of sectors share their center, which leaves a triangle without area.
        if area.length() < 1e-5 {
            continue;
        }
        for index in corners {
            let normal = Vec3::from(normals[*index]);
            assert!(normal.dot(area) > 0.0, "{normal} at {a}, {b}, {c}");
        }
        let center = (a + b + c) / 3.0;
        faces.push(Face { center, area });
    }
    faces
}

#[track_caller]
fn check_flat<P: Primitive2d + Meshable>(ring: Ring<P>) {
    let expected = area(&outline(&ring.outer_shape)) - area(&outline(&ring.inner_shape));
    let mut total = 0.0;
    for face in faces(&ring.mesh().build()) {
        assert!(face.area.z > 0.0, "faces down at {}", face.center);
        total += face.area.z;
    }
    assert!((total - expected).abs() < 1e-3, "{total}, not {expected}");
}

#[track_caller]
fn check_extrusion<P>(ring: Ring<P>)
where
    P: Primitive2d + Meshable<Output: Extrudable>,
{
    let (outer, inner) = (outline(&ring.outer_shape), outline(&ring.inner_shape));
    let expected = (area(&outer) - area(&inner)) * DEPTH;
    let is_solid = |point: Vec3| {
        let flat = point.truncate();
        point.z.abs() < DEPTH / 2.0 && is_inside(&outer, flat) && !is_inside(&inner, flat)
    };
    let mut volume = 0.0;
    for Face { center, area } in faces(&Extrusion::new(ring, DEPTH).mesh().build()) {
        let step = area.normalize() * 0.01;
        assert!(!is_solid(center + step), "faces into the shape at {center}");
        assert!(is_solid(center - step), "nothing behind {center}");
        // The divergence theorem adds up the pyramids between each face and the origin.
        volume += center.dot(area) / 3.0;
    }
    assert!((volume - expected).abs() < 1e-2, "{volume}, not {expected}");
}

#[test]
fn rings_of_triangles_face_up() {
    for vertices in [COUNTERCLOCKWISE, CLOCKWISE] {
        check_flat(Triangle2d { vertices }.to_ring(0.5));
    }
}

#[test]
fn extruded_rings_of_triangles_face_outward() {
    for vertices in [COUNTERCLOCKWISE, CLOCKWISE] {
        check_extrusion(Triangle2d { vertices }.to_ring(0.5));
    }
}

#[test]
fn rings_can_be_made_from_two_triangles() {
    for vertices in [COUNTERCLOCKWISE, CLOCKWISE] {
        let hole = vertices.map(|corner| corner * 0.5);
        let ring = Ring::new(Triangle2d { vertices }, Triangle2d { vertices: hole });
        check_flat(ring);
        check_extrusion(ring);
    }
}

#[test]
fn rings_of_convex_polygons_face_up() {
    let mut corners = [
        Vec2::new(-4.0, -3.0),
        Vec2::new(5.0, -4.0),
        Vec2::new(6.0, 2.0),
        Vec2::new(-2.0, 5.0),
    ];
    for _ in 0..2 {
        let polygon = |scale: f32| ConvexPolygon::new(corners.map(|corner| corner * scale));
        check_flat(Ring::new(polygon(1.0).unwrap(), polygon(0.6).unwrap()));
        corners.reverse();
    }
}

#[test]
fn rings_of_other_shapes_face_outward() {
    #[track_caller]
    fn check<P>(shape: P)
    where
        P: Primitive2d + Meshable<Output: Extrudable> + Inset + Copy,
    {
        check_flat(shape.to_ring(0.5));
        check_extrusion(shape.to_ring(0.5));
    }
    check(Circle::new(5.0));
    check(Capsule2d::new(3.0, 4.0));
    check(Rectangle::new(8.0, 6.0));
    check(Rhombus::new(8.0, 6.0));
    check(RegularPolygon::new(5.0, 5));
    check(CircularSegment::new(5.0, 1.25));

    let ellipses = Ring::new(Ellipse::new(5.0, 3.0), Ellipse::new(4.0, 2.0));
    check_flat(ellipses);
    check_extrusion(ellipses);
    let [outer, inner] = [5.0, 4.0].map(|radius| CircularSector::new(radius, 1.0));
    check_flat(Ring::new(outer, inner));
}
