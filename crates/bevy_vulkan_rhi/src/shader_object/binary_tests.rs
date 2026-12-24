//! Unit tests for reading shader binaries into aligned storage.

use alloc::vec::Vec;

use ash::vk;

use super::ShaderBinary;

/// Writes `bytes` as a driver does: the size alone to a null `data`, or as
/// much as `size` has room for.
fn write(bytes: &[u8], size: &mut usize, data: *mut u8) -> vk::Result {
    if data.is_null() {
        *size = bytes.len();
        return vk::Result::SUCCESS;
    }
    let count = bytes.len().min(*size);
    // SAFETY: `read_with` gives `size` writable bytes, and `count` is no
    // more than that or than `bytes` holds.
    unsafe { data.copy_from_nonoverlapping(bytes.as_ptr(), count) };
    *size = count;
    if count < bytes.len() {
        vk::Result::INCOMPLETE
    } else {
        vk::Result::SUCCESS
    }
}

#[test]
fn binaries_are_written_on_a_16_byte_boundary() {
    for len in [1, 15, 16, 17, 100] {
        let bytes: Vec<u8> = (0..len).collect();
        let mut written_to = Vec::new();
        let binary = ShaderBinary::read_with(|size, data| {
            written_to.push(data.addr());
            write(&bytes, size, data)
        })
        .unwrap();
        assert_eq!(binary.bytes(), bytes);
        assert_eq!(written_to.len(), 2, "the size, then the bytes");
        assert_eq!(written_to[1] % 16, 0, "{len} bytes");
    }
}

#[test]
fn binaries_that_grow_are_read_again_a_few_times() {
    let bytes = [7; 40];
    let mut calls = 0;
    let binary = ShaderBinary::read_with(|size, data| {
        calls += 1;
        let made_so_far = if calls == 1 { &bytes[..20] } else { &bytes[..] };
        write(made_so_far, size, data)
    })
    .unwrap();
    assert_eq!(binary.bytes(), bytes);
    assert_eq!(calls, 4);

    let mut len = 0;
    let growing = ShaderBinary::read_with(|size, data| {
        len += 1;
        write(&bytes[..len], size, data)
    });
    assert_eq!(growing.err(), Some(vk::Result::INCOMPLETE));
}
