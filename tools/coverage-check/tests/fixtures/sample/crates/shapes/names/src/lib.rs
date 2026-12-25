//! A crate inside another one's folder, as Bevy's macro crates are.

/// The name of a shape with this many sides.
pub fn name(sides: u32) -> &'static str {
    match sides {
        3 => "triangle",
        4 => "rectangle",
        _ => "polygon",
    }
}
