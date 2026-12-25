//! Compiled for the web only, so no report ever mentions this file either.

/// The pixels of a canvas.
pub fn canvas_pixels(width: u32, height: u32) -> u32 {
    width * height
}

/// The name of the canvas.
pub const CANVAS: &str = "canvas";
