//! Converts object names to the NUL-terminated strings `VK_EXT_debug_utils` takes.

use alloc::ffi::CString;
use core::ffi::CStr;

/// Names shorter than this are converted on the stack; most object names are.
pub const STACK_NAME_BYTES: usize = 64;

/// Calls `use_name` with `name` as a C string. A name containing NUL stops there.
pub fn with_c_name<R>(name: &str, use_name: impl FnOnce(&CStr) -> R) -> R {
    let name = name.split('\0').next().unwrap_or_default();
    if name.len() < STACK_NAME_BYTES {
        let mut buffer = [0_u8; STACK_NAME_BYTES];
        buffer[..name.len()].copy_from_slice(name.as_bytes());
        let c_name = CStr::from_bytes_until_nul(&buffer)
            .expect("the buffer is longer than the name, so it ends in NUL");
        use_name(c_name)
    } else {
        let c_name = CString::new(name).expect("everything from the first NUL was cut");
        use_name(&c_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn converted(name: &str) -> Vec<u8> {
        with_c_name(name, |c_name| c_name.to_bytes().to_vec())
    }

    #[test]
    fn short_names_round_trip() {
        assert_eq!(converted("vertex buffer"), b"vertex buffer");
    }

    #[test]
    fn names_at_and_past_the_stack_buffer_round_trip() {
        for length in [STACK_NAME_BYTES - 1, STACK_NAME_BYTES, 200] {
            let name = "n".repeat(length);
            assert_eq!(converted(&name), name.as_bytes(), "length {length}");
        }
    }

    #[test]
    fn an_empty_name_is_empty() {
        assert_eq!(converted(""), b"");
    }

    #[test]
    fn names_stop_at_an_interior_nul() {
        assert_eq!(converted("before\0after"), b"before");
        let long = format!("{}\0tail", "n".repeat(100));
        assert_eq!(converted(&long), "n".repeat(100).as_bytes());
    }
}
