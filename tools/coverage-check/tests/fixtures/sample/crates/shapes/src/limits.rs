//! Constants and declarations only, so no report ever mentions this file.

/// The most sides a shape may have.
pub const MOST_SIDES: u32 = 12;

/// Something with an area.
pub trait HasArea {
    /// The area.
    fn area(&self) -> f32;
}

/// A shape without a name.
pub struct Nameless;
