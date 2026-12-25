# Curves and shapes

**Files:** in `crates/bevy_curve/src/`, `lib.rs`, `adaptors.rs`, `sample_curves.rs` and `cubic_splines/mod.rs`. In `crates/bevy_shape/src/`, `lib.rs`, `dim3.rs`, `inset.rs`, and `extrusion.rs`, `mod.rs` and `primitive_impls.rs` below `bounding/bounded3d/`. In `crates/bevy_mesh/src/`, `lib.rs` and `primitives/dim2.rs`.

## What differs, and why

Each of these is a bug in upstream that a new test found.

In `bevy_curve`:

- **`chain_continue`** makes no jump if the second curve's domain starts at another time than the first one's.
- **`RationalCurve::velocity` and `acceleration`** are derivatives with respect to the curve's parameter, as documented. Upstream returns those with respect to the segment's own, which differ where knots aren't 1 apart.
- **Type paths** of curves with functions name `bevy_curve` as their crate, and short paths shorten the parameters too. The debug output of `UnevenSampleCurve` has its own name.

In `bevy_shape`:

- **Boxes around extrusions** have the right size for an `Ellipse` whose axes lie along the world's, and for a `Segment2d` that isn't centered. Upstream's are flat for the first, and in the wrong place for the second.
- **`Triangle3d::bounding_sphere`** turns with the triangle.
- **`BoundingSphere::closest_point`** works for spheres away from the origin.
- **`InfinitePlane3d::project_point`** projects along the normal of the turned plane.
- **`Triangle2d::inset`** also shrinks clockwise triangles. Upstream makes them larger.

In `bevy_mesh`:

- **`RingMeshBuilder`** turns its triangles around if the outer outline goes clockwise, so that they face +Z if the outer shape contains the inner one, as `Ring` asks for. Upstream's face -Z for two clockwise outlines. With `to_ring`, that didn't show for triangles, because the inner outline was the larger one. So this belongs to the fix of `Triangle2d::inset`: with only one of the two, flat rings of clockwise triangles disappear in 3D. The meshes of clockwise `ConvexPolygon`s are still inside out, as in upstream, and so are the walls of their extruded rings.

The tests in the `src/tests/` folders of the three crates are new. They compare curves and shapes with formulas, numeric derivatives and points on their outlines, and check which way the triangles of rings face.

## In a merge

- Keep this side for the fixes, unless upstream fixed the same bug. Then take upstream's.
- If upstream adds an easing function, a spline or a shape, the tests don't notice that it is missing from them. Add it to `tests/easing.rs`, `tests/splines.rs`, or `tests/reflection.rs` and `tests/bounds.rs`.
- To check the result, run `cargo test -p bevy_curve -p bevy_shape -p bevy_mesh --all-features`.

## Goes away when

Upstream fixes the bugs. The tests stay.
