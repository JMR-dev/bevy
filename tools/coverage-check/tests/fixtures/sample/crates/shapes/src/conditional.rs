//! Code that only some targets or features compile.

/// Two functions of the same name, of which one is compiled.
#[cfg(windows)]
pub fn separator() -> char {
    '\\'
}

/// Two functions of the same name, of which one is compiled.
#[cfg(not(windows))]
pub fn separator() -> char {
    '/'
}

/// Compiled with the feature `rounding`, which one of two runs turns on.
#[cfg(feature = "rounding")]
pub fn rounded(length: f32) -> f32 {
    length.round()
}

/// Statements and a match arm that aren't compiled inside a function that is.
pub fn describe(sides: u32) -> String {
    let mut text = names::name(sides).to_owned();
    #[cfg(target_arch = "wasm32")]
    {
        text.push_str(" on the web");
    }
    #[cfg(windows)]
    text.push_str(" on Windows");
    #[cfg(not(windows))]
    text.push('.');
    match sides {
        #[cfg(target_os = "android")]
        0 => text.push('!'),
        1 => text.push('?'),
        _ => {}
    }
    text
}

#[cfg(test)]
mod tests {
    #[test]
    fn describes_a_triangle() {
        assert_eq!(super::describe(3), "triangle.");
        assert_eq!(super::describe(1), "polygon.?");
        assert_eq!(super::separator(), '/');
    }

    #[cfg(feature = "rounding")]
    #[test]
    fn rounds() {
        assert_eq!(super::rounded(1.6), 2.0);
    }
}
