# `Transform::align` with opposite second axes

**File:** `Transform::align` in `crates/bevy_transform/src/components/transform.rs`

## What differs, and why

The second of its two rotations goes around the main direction, by the angle between the second axis and its goal.
Upstream takes the shortest rotation from one to the other.
If the two are opposite, there is no shortest one, and `Quat::from_rotation_arc` chooses any axis.
`align(Dir3::X, Dir3::X, Dir3::Y, Dir3::NEG_Y)` then turned the main axis to `NEG_X`, although the documentation promises `X`.

For all other directions, both ways give the same rotation up to rounding errors.

## In a merge

Keep this side, unless upstream fixes it too.
`the_second_axis_can_point_the_other_way` in `src/tests/rotations.rs` fails without it.

## Goes away when

Upstream fixes the bug.
