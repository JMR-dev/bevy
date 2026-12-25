//! Tests that SPIR-V for which naga would list too many values is refused.

use crate::shader_limits::MAX_VALUES;
use crate::spirv_lists::check_lists;

const HEADER: [u32; 5] = [0x0723_0203, 0x0001_0300, 0, 1_000, 0];

/// An instruction with this `opcode`.
fn instruction(opcode: u32, operands: &[u32]) -> Vec<u32> {
    let length = u32::try_from(operands.len() + 1).unwrap();
    let mut words = vec![length << 16 | opcode];
    words.extend(operands);
    words
}

fn is_accepted(instructions: &[Vec<u32>]) -> bool {
    let words = HEADER.into_iter().chain(instructions.concat());
    let bytes: Vec<u8> = words.flat_map(u32::to_le_bytes).collect();
    check_lists(&bytes).is_ok()
}

/// Inserts at `indices` into a struct with an array of `size` pairs, `times` times.
fn inserts(size: u32, indices: &[u32], times: usize) -> Vec<Vec<u32>> {
    let (float, uint, count, pair, array, structure) = (1, 2, 3, 4, 5, 6);
    let mut instructions = vec![
        instruction(22, &[float, 32]),
        instruction(21, &[uint, 32, 0]),
        instruction(43, &[uint, count, size]),
        instruction(23, &[pair, float, 2]),
        instruction(28, &[array, pair, count]),
        instruction(30, &[structure, float, array]),
        instruction(54, &[]),
    ];
    let mut operands = vec![structure, 10, 11, 12];
    operands.extend(indices);
    instructions.extend(vec![instruction(82, &operands); times]);
    instructions
}

#[test]
fn inserts_into_large_arrays_are_refused() {
    let most = u32::try_from(MAX_VALUES).unwrap();
    // The struct, the array and a pair have 2 + size + 2 parts, and the constant
    // is listed for the function.
    assert!(is_accepted(&inserts(most - 5, &[1, 7, 0], 1)));
    assert!(!is_accepted(&inserts(most - 4, &[1, 7, 0], 1)));
    assert!(!is_accepted(&inserts(u32::MAX, &[1, 7, 0], 1)));
    // This one replaces the whole array, or another member.
    assert!(is_accepted(&inserts(u32::MAX, &[1], 1)));
    assert!(is_accepted(&inserts(u32::MAX, &[0], 1)));
    // Each insert counts.
    assert!(is_accepted(&inserts(1_000, &[1, 7], 2_000)));
    assert!(!is_accepted(&inserts(1_000, &[1, 7], 2_200)));
}

#[test]
fn many_constants_and_functions_are_refused() {
    let file = |constants: usize, functions: usize| {
        let mut instructions = vec![instruction(43, &[1, 2, 3]); constants];
        instructions.extend(vec![instruction(54, &[]); functions]);
        instructions
    };
    assert!(is_accepted(&file(2_000, 1_000)));
    assert!(!is_accepted(&file(2_100, 1_000)));
    assert!(!is_accepted(&file(1_000, 2_100)));
}

#[test]
fn malformed_files_do_not_stop_the_check() {
    for words in [
        vec![],
        vec![0; 100],
        vec![u32::MAX; 100],
        instruction(82, &[]),
        instruction(82, &[1, 2, 3, 4, 5]),
        instruction(28, &[1]),
        [
            instruction(30, &[1, 1]),
            instruction(82, &[1, 2, 3, 4, 0, 0, 0, 9]),
        ]
        .concat(),
    ] {
        assert!(is_accepted(&[words]));
    }
    assert!(check_lists(&[1, 2, 3]).is_ok());
}
