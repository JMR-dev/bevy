//! Plain, generic and trait functions, some of them never run.

use crate::limits::HasArea;

/// A rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rectangle {
    /// From left to right.
    pub width: f32,
    /// From top to bottom.
    pub height: f32,
}

impl Rectangle {
    /// Only the compiler runs this one.
    pub const fn square(side: f32) -> Self {
        Self {
            width: side,
            height: side,
        }
    }

    /// The corner with this number.
    pub fn corner(&self, number: u32) -> (f32, f32) {
        match number % 4 {
            0 => (0.0, 0.0),
            1 => (self.width, 0.0),
            2 => (self.width, self.height),
            3 => (0.0, self.height),
            _ => unreachable!(),
        }
    }

    /// Nothing calls this one.
    pub fn turned(&self) -> Self {
        Self {
            width: self.height,
            height: self.width,
        }
    }
}

/// A square made while compiling.
pub const UNIT: Rectangle = Rectangle::square(1.0);

impl HasArea for Rectangle {
    fn area(&self) -> f32 {
        self.width * self.height
    }
}

impl From<(f32, f32)> for Rectangle {
    fn from((width, height): (f32, f32)) -> Self {
        Self { width, height }
    }
}

impl From<Rectangle> for (f32, f32) {
    fn from(rectangle: Rectangle) -> Self {
        (rectangle.width, rectangle.height)
    }
}

/// The larger of two shapes. Tests call it with one type of the two.
pub fn larger<A: HasArea, B: HasArea>(first: &A, second: &B) -> f32 {
    if first.area() > second.area() {
        first.area()
    } else {
        second.area()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expect_positive(area: f32) {
        if area <= 0.0 {
            panic!("this line of a test is never run");
        }
    }

    #[test]
    fn finds_corners_and_areas() {
        let shape = Rectangle::from((2.0, 3.0));
        assert_eq!(shape.corner(0), (0.0, 0.0));
        assert_eq!(shape.corner(5), (2.0, 0.0));
        assert_eq!(shape.corner(2), (2.0, 3.0));
        assert_eq!(shape.corner(3), (0.0, 3.0));
        expect_positive(larger(&shape, &UNIT));
    }
}
