//! Random points, compared with where the mass of a shape lies.
//!
//! For each shape, the samples have to be in it or on its surface, and the averages of their
//! coordinates and of the squares of these have to be the integrals over the shape. A density
//! that isn't uniform shifts at least one of them.

use crate::{
    sampling::mesh_sampling::UniformMeshSampler, Annulus, Capsule2d, Capsule3d, Circle,
    CircularSector, Cuboid, Cylinder, Extrusion, Measured2d, Measured3d, Rectangle, Rhombus,
    ShapeSample, Sphere, Tetrahedron, Triangle2d, Triangle3d,
};
use bevy_math::{ops, vec2, vec3, Vec2, Vec3};
use chacha20::ChaCha8Rng;
use core::f32::consts::PI;
use rand::{distr::Distribution, SeedableRng};

/// A part of a shape: its size, and the averages of coordinates and their squares.
#[derive(Clone, Copy)]
struct Part(f32, Vec3, Vec3);

/// A part whose center of mass is the origin.
fn centered(size: f32, squares: [f32; 3]) -> Part {
    Part(size, Vec3::ZERO, squares.into())
}

/// The averages over a line, triangle or tetrahedron, from its corners.
/// <https://en.wikipedia.org/wiki/Simplex#Random_sampling>
fn simplex(size: f32, corners: &[Vec3]) -> Part {
    let count = corners.len() as f32;
    let sum: Vec3 = corners.iter().sum();
    let squares: Vec3 = corners.iter().map(|corner| corner * corner).sum();
    let average = (sum * sum + squares) / (count * (count + 1.0));
    Part(size, sum / count, average)
}

fn join(parts: &[Part]) -> Part {
    let size: f32 = parts.iter().map(|part| part.0).sum();
    let mean: Vec3 = parts.iter().map(|part| part.1 * part.0).sum();
    let squares: Vec3 = parts.iter().map(|part| part.2 * part.0).sum();
    Part(size, mean / size, squares / size)
}

/// Points of flat shapes are in space too, at a depth of 0.
trait InSpace {
    fn in_space(self) -> Vec3;
}

impl InSpace for Vec2 {
    fn in_space(self) -> Vec3 {
        self.extend(0.0)
    }
}

impl InSpace for Vec3 {
    fn in_space(self) -> Vec3 {
        self
    }
}

/// Checks samples against the expected averages, and that `off` is 0 for all of them.
#[track_caller]
fn check<T: InSpace>(samples: impl Distribution<T>, off: impl Fn(Vec3) -> f32, expected: Part) {
    const COUNT: usize = 40_000;
    let (mut sum, mut squares) = (Vec3::ZERO, Vec3::ZERO);
    let rng = ChaCha8Rng::seed_from_u64(7);
    for sample in samples.sample_iter(rng).take(COUNT) {
        let point = sample.in_space();
        assert!(off(point) < 1e-4, "{point} is off by {}", off(point));
        sum += point;
        squares += point * point;
    }
    let Part(_, mean, average) = expected;
    let (sum, squares) = (sum / COUNT as f32, squares / COUNT as f32);
    // The averages of so many samples deviate by about 1/200 of the shape's size, or of its square.
    let size = ops::sqrt(average.max_element());
    assert!(sum.abs_diff_eq(mean, 0.03 * size), "{sum}, not {mean}");
    let close = squares.abs_diff_eq(average, 0.03 * size * size);
    assert!(close, "{squares}, not {average}");
}

/// Checks both kinds of samples. `outside` is negative inside of the shape, 0 on its surface, and
/// positive outside.
#[track_caller]
fn check_both<S>(shape: S, outside: impl Fn(Vec3) -> f32, interior: Part, surface: Part)
where
    S: ShapeSample<Output: InSpace> + Clone,
{
    check(shape.clone().interior_dist(), &outside, interior);
    check(shape.boundary_dist(), |p| outside(p).abs(), surface);
}

#[test]
fn round_shapes() {
    let ball = centered(1.0, [9.0 / 5.0; 3]);
    let sphere = centered(1.0, [9.0 / 3.0; 3]);
    check_both(Sphere::new(3.0), |p| p.length() - 3.0, ball, sphere);

    let outside = |p: Vec3| (p.length() - 3.0).max(2.0 - p.length());
    let interior = centered(1.0, [(4.0 + 9.0) / 4.0, (4.0 + 9.0) / 4.0, 0.0]);
    let circles = [2.0, 3.0].map(|r| centered(r, [r * r / 2.0, r * r / 2.0, 0.0]));
    check_both(Annulus::new(2.0, 3.0), outside, interior, join(&circles));

    let (radius, half) = (3.0, 0.8);
    let (sin, cos) = ops::sin_cos(half);
    let double = ops::sin(2.0 * half) / (2.0 * half);
    let outside = |p: Vec3| {
        let from_axis = ops::atan2(p.x, p.y).abs() - half;
        (p.length() - radius).max(from_axis * p.length())
    };
    let mean = Vec3::Y * radius * sin / half;
    let squares = vec3(1.0 - double, 1.0 + double, 0.0) * radius * radius / 2.0;
    let interior = Part(1.0, mean * 2.0 / 3.0, squares / 2.0);
    let arc = Part(2.0 * half * radius, mean, squares);
    let [left, right] =
        [-sin, sin].map(|x| simplex(radius, &[Vec3::ZERO, vec3(x, cos, 0.0) * radius]));
    let sector = CircularSector::new(radius, half);
    check_both(sector, outside, interior, join(&[arc, left, right]));
}

#[test]
fn shapes_with_corners() {
    let outside = |p: Vec3| p.x.abs() / 2.0 + p.y.abs() / 3.0 - 1.0;
    let interior = centered(1.0, [4.0 / 6.0, 9.0 / 6.0, 0.0]);
    let edge = centered(1.0, [4.0 / 3.0, 9.0 / 3.0, 0.0]);
    check_both(Rhombus::new(4.0, 6.0), outside, interior, edge);

    let outside = |p: Vec3| (p.x.abs() - 2.0).max(p.y.abs() - 3.0);
    let interior = centered(1.0, [4.0 / 3.0, 9.0 / 3.0, 0.0]);
    let edge = join(&[
        centered(4.0, [4.0 / 3.0, 9.0, 0.0]),
        centered(6.0, [4.0, 9.0 / 3.0, 0.0]),
    ]);
    check_both(Rectangle::new(4.0, 6.0), outside, interior, edge);

    let outside = |p: Vec3| (p.abs() - vec3(1.0, 2.0, 3.0)).max_element();
    let interior = centered(1.0, [1.0 / 3.0, 4.0 / 3.0, 9.0 / 3.0]);
    let surface = join(&[
        centered(2.0 * 3.0, [1.0, 4.0 / 3.0, 9.0 / 3.0]),
        centered(1.0 * 3.0, [1.0 / 3.0, 4.0, 9.0 / 3.0]),
        centered(1.0 * 2.0, [1.0 / 3.0, 4.0 / 3.0, 9.0]),
    ]);
    check_both(Cuboid::new(2.0, 4.0, 6.0), outside, interior, surface);
}

/// How much longer the way from one end of an edge to the other gets through the point, for the
/// closest edge.
fn off_edges(edges: [[Vec3; 2]; 3], point: Vec3) -> f32 {
    edges
        .map(|[p, q]| p.distance(point) + point.distance(q) - p.distance(q))
        .into_iter()
        .fold(f32::INFINITY, f32::min)
}

fn area([a, b, c]: [Vec3; 3]) -> f32 {
    Triangle3d::new(a, b, c).area()
}

/// How much more area the triangles between the point and the edges have than the whole.
fn off_triangle([a, b, c]: [Vec3; 3], point: Vec3) -> f32 {
    area([a, b, point]) + area([b, c, point]) + area([c, a, point]) - area([a, b, c])
}

#[track_caller]
fn check_triangle<S>(triangle: S, corners: [Vec3; 3])
where
    S: ShapeSample<Output: InSpace> + Clone,
{
    let [a, b, c] = corners;
    let edges = [[a, b], [b, c], [c, a]];
    let expected = simplex(1.0, &corners);
    let interior = triangle.clone().interior_dist();
    check(interior, |p| off_triangle(corners, p), expected);
    let expected = join(&edges.map(|[p, q]| simplex(p.distance(q), &[p, q])));
    check(triangle.boundary_dist(), |p| off_edges(edges, p), expected);
}

#[test]
fn triangles_and_tetrahedra() {
    let vertices = [vec2(-1.0, 0.0), vec2(4.0, 1.0), vec2(1.0, 3.0)];
    let corners = vertices.map(|corner| corner.extend(0.0));
    check_triangle(Triangle2d { vertices }, corners);

    let [a, b, c, d] = [
        vec3(-1.0, 0.0, 2.0),
        vec3(4.0, 1.0, 0.0),
        vec3(1.0, 3.0, -1.0),
        vec3(0.0, 1.0, -3.0),
    ];
    check_triangle(Triangle3d::new(a, b, c), [a, b, c]);

    let tetrahedron = Tetrahedron::new(a, b, c, d);
    let faces = [[a, b, c], [a, b, d], [a, c, d], [b, c, d]];
    // The four parts between a point inside and the faces fill the whole.
    let more_volume = |point| {
        let parts = faces.map(|[p, q, r]| Tetrahedron::new(p, q, r, point).volume());
        parts.iter().sum::<f32>() - tetrahedron.volume()
    };
    let interior = simplex(1.0, &[a, b, c, d]);
    check(tetrahedron.interior_dist(), more_volume, interior);
    let off_faces = |point| {
        let off = faces.map(|face| off_triangle(face, point));
        off.into_iter().fold(f32::INFINITY, f32::min)
    };
    let surface = join(&faces.map(|face| simplex(area(face), &face)));
    check(tetrahedron.boundary_dist(), off_faces, surface);
    let mesh = UniformMeshSampler::try_new(tetrahedron.faces()).unwrap();
    check(mesh, off_faces, surface);
    assert!(UniformMeshSampler::try_new([Triangle3d::new(a, a, b)]).is_err());
}

#[test]
fn cylinders_and_extrusions() {
    // Radius 2 and half height 3. The surface is both ends and the side.
    let outside = |p: Vec3| (ops::hypot(p.x, p.z) - 2.0).max(p.y.abs() - 3.0);
    let interior = centered(1.0, [4.0 / 4.0, 9.0 / 3.0, 4.0 / 4.0]);
    let surface = join(&[
        centered(2.0 * PI * 4.0, [4.0 / 4.0, 9.0, 4.0 / 4.0]),
        centered(4.0 * PI * 6.0, [4.0 / 2.0, 9.0 / 3.0, 4.0 / 2.0]),
    ]);
    check_both(Cylinder::new(2.0, 6.0), outside, interior, surface);

    // The same shape, but along the Z axis.
    let turn = |v: Vec3| vec3(v.x, v.z, v.y);
    let extrusion = Extrusion::new(Circle::new(2.0), 6.0);
    let [interior, surface] = [interior, surface].map(|part| Part(part.0, part.1, turn(part.2)));
    check_both(extrusion, |p| outside(turn(p)), interior, surface);
}

/// Half circles and half spheres have their centers of mass off the middle, so the square of the
/// height is `h² + 2h * center + square`, for the distance `h` by which they are moved.
#[test]
fn capsules() {
    let (r, h) = (2.0, 3.0);
    let r2 = r * r;
    // The distance from the line between the centers of both ends.
    let outside = |p: Vec3| vec3(p.x, (p.y.abs() - h).max(0.0), p.z).length() - r;
    let moved = |center: f32, square: f32| h * h + 2.0 * h * center + square;
    let line = h * h / 3.0;

    let high = moved(4.0 * r / (3.0 * PI), r2 / 4.0);
    let interior = join(&[
        centered(4.0 * r * h, [r2 / 3.0, line, 0.0]),
        centered(PI * r2, [r2 / 4.0, high, 0.0]),
    ]);
    let high = moved(2.0 * r / PI, r2 / 2.0);
    let edge = join(&[
        centered(4.0 * h, [r2, line, 0.0]),
        centered(2.0 * PI * r, [r2 / 2.0, high, 0.0]),
    ]);
    check_both(Capsule2d::new(r, 2.0 * h), outside, interior, edge);

    let high = moved(3.0 * r / 8.0, r2 / 5.0);
    let interior = join(&[
        centered(2.0 * PI * r2 * h, [r2 / 4.0, line, r2 / 4.0]),
        centered(4.0 / 3.0 * PI * r2 * r, [r2 / 5.0, high, r2 / 5.0]),
    ]);
    let high = moved(r / 2.0, r2 / 3.0);
    let surface = join(&[
        centered(4.0 * PI * r * h, [r2 / 2.0, line, r2 / 2.0]),
        centered(4.0 * PI * r2, [r2 / 3.0, high, r2 / 3.0]),
    ]);
    check_both(Capsule3d::new(r, 2.0 * h), outside, interior, surface);
}

#[track_caller]
fn check_point<S: ShapeSample<Output: InSpace>>(shape: S, point: Vec3) {
    let mut rng = ChaCha8Rng::seed_from_u64(7);
    assert_eq!(shape.sample_interior(&mut rng).in_space(), point);
    assert_eq!(shape.sample_boundary(&mut rng).in_space(), point);
}

#[test]
fn shapes_without_size_are_points() {
    check_point(Rectangle::new(0.0, 0.0), Vec3::ZERO);
    check_point(Cuboid::new(0.0, 0.0, 0.0), Vec3::ZERO);
    check_point(Cylinder::new(0.0, 0.0), Vec3::ZERO);
    check_point(Capsule2d::new(0.0, 0.0), Vec3::ZERO);
    check_point(Capsule3d::new(0.0, 0.0), Vec3::ZERO);
    let point = Vec3::splat(2.0);
    check_point(Triangle3d::new(point, point, point), point);
    check_point(Tetrahedron::new(point, point, point, point), point);
}
