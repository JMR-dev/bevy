# Curves and shapes

**Files:** in `crates/bevy_curve/src/`, `lib.rs`, `adaptors.rs`, `sample_curves.rs` and `cubic_splines/mod.rs`. In `crates/bevy_shape/src/`, `lib.rs`, `dim3.rs`, `inset.rs`, and `extrusion.rs`, `mod.rs` and `primitive_impls.rs` below `bounding/bounded3d/`.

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

The tests in both `src/tests/` folders are new. They compare curves and shapes with formulas, numeric derivatives and points on their outlines.

## In a merge

- Keep this side for the fixes, unless upstream fixed the same bug. Then take upstream's.
- If upstream adds an easing function, a spline or a shape, the tests don't notice that it is missing from them. Add it to `tests/easing.rs`, `tests/splines.rs`, or `tests/reflection.rs` and `tests/bounds.rs`.
- To check the result, run `cargo test -p bevy_curve -p bevy_shape --all-features`.

## Goes away when

Upstream fixes the bugs. The tests stay.
