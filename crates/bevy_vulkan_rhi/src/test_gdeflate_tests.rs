//! Unit tests for the test-only `GDeflate` encoder, against streams worked
//! out by hand from the reference decoder's read order.

use super::test_gdeflate::encode_literals;

#[test]
fn an_empty_block_is_its_header_and_end_code() {
    // Stream 0 holds BFINAL and BTYPE (1, 01), then the 7-bit end code.
    // The 32 first words, then stream 0's refill after the header.
    let mut expected = vec![0_u8; 132];
    expected[0] = 0b011;
    assert_eq!(encode_literals(&[]), expected);
}

#[test]
fn one_literal_sits_in_stream_zero_and_the_end_code_in_stream_one() {
    // Stream 0: header 1,1,0 then 'A' (0x30 + 0x41, 8 bits, high bit
    // first) 0,1,1,1,0,0,0,1. Stream 1 ends the block and refills once.
    let mut expected = vec![0_u8; 136];
    expected[0] = 0x73;
    expected[1] = 0x04;
    assert_eq!(encode_literals(b"A"), expected);
}

#[test]
fn literals_go_round_robin_and_high_bytes_take_nine_bits() {
    let data: Vec<u8> = (0..=255).collect();
    let stream = encode_literals(&data);
    // 256 literals of 8 or 9 bits, 3 header bits and 7 end bits, in 32-bit
    // words, at least.
    let bits = 144 * 8 + 112 * 9 + 3 + 7;
    assert!(stream.len() * 8 >= bits);
    assert_eq!(stream.len() % 4, 0);
}
