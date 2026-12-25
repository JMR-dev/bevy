# Color conversions

**Files:** in `crates/bevy_color/`, `src/hwba.rs`, `src/oklaba.rs`, `src/okhsla.rs`, the `bevy_reflect` feature in `Cargo.toml`, and the declaration of `tests` in `src/lib.rs`.

## What differs, and why

- **Negative hues** wrap when HWB, HSV or HSL become sRGB. In upstream, every negative hue ends up between red and yellow, so `Color::hsl(-30.0, 1.0, 0.5)` is orange instead of pink.
- **Oklab and Okhsl** become linear RGB in a `wgpu_types::Color`. Upstream copies their channels, so that lightness is stored as red.
- **`ColorCurve`** implements `Reflect` with this crate's own `bevy_reflect` feature. In upstream it only does if another crate turns on `bevy_curve/bevy_reflect`.
- The tests in `src/tests/` are new. They compare all color types and palettes with published values.

## In a merge

- Keep this side for the three fixes, unless upstream fixed the same bug. Then take upstream's.
- If upstream adds a color space, add it to the lists in `tests/mod.rs` and `tests/conversions.rs`.
- If upstream changes a palette, `tests/palettes.rs` fails. Its comments name the published source of each table.
- To check the result, run `cargo test -p bevy_color --all-features`.

## Goes away when

Upstream fixes the three bugs. The tests stay.
