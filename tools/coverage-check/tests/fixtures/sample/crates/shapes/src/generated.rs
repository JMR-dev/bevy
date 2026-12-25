//! Functions that macros write.

/// Gives a type a function that counts its sides.
macro_rules! impl_sides {
    ($shape:ident, $sides:literal) => {
        /// A shape with a fixed number of sides.
        pub struct $shape;

        impl $shape {
            /// How many sides it has.
            pub fn sides(&self) -> u32 {
                $sides
            }

            /// Nothing calls this one for any type.
            pub fn corners(&self) -> u32 {
                self.sides()
            }
        }
    };
}

impl_sides!(Triangle, 3);
impl_sides!(Pentagon, 5);

/// Passes its items through, as Bevy's own macros for `cfg` do.
macro_rules! on_the_web {
    ($($item:item)*) => {
        $(#[cfg(target_arch = "wasm32")] $item)*
    };
}

on_the_web! {
    /// The sides of the browser's window.
    pub fn window_sides() -> u32 {
        4
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_the_sides_of_one_type() {
        assert_eq!(super::Triangle.sides(), 3);
    }
}
