//! A test-only `GDeflate` 1.0 encoder for memory decompression tests. It
//! writes one final static-Huffman block of literals, which is enough to
//! check the GPU decodes a real stream; nothing else on the machine
//! encodes `GDeflate`.
//!
//! `GDeflate` splits a DEFLATE block's bits over 32 sub-streams: the header
//! goes to sub-stream 0 and literals go round-robin from sub-stream 0. The
//! stream is the sub-streams' 32-bit words in the order the reference
//! decoder (NVIDIA's libdeflate fork) loads them, so this replays its
//! reads: each sub-stream loads a word whenever it holds under 32 bits,
//! first at the start, then after each symbol it decodes.

use alloc::vec::Vec;

const STREAMS: usize = 32;
const WORD_BITS: usize = 32;
/// BFINAL = 1 then BTYPE = 01 (static Huffman), lowest bit first.
const FINAL_STATIC_HEADER: [bool; 3] = [true, true, false];
/// The end-of-block symbol's static code: seven zero bits.
const END_OF_BLOCK: (u32, usize) = (0, 7);

/// The `GDeflate` stream of `data` as one final block of literals.
pub(crate) fn encode_literals(data: &[u8]) -> Vec<u8> {
    let mut streams: Vec<Vec<bool>> = alloc::vec![Vec::new(); STREAMS];
    streams[0].extend(FINAL_STATIC_HEADER);
    for (index, &byte) in data.iter().enumerate() {
        push_code(&mut streams[index % STREAMS], literal_code(byte));
    }
    let end_stream = data.len() % STREAMS;
    push_code(&mut streams[end_stream], END_OF_BLOCK);

    let mut reads = Reads::new(streams);
    for stream in 0..STREAMS {
        reads.ensure(stream);
    }
    reads.consume(0, FINAL_STATIC_HEADER.len());
    reads.ensure(0);
    for (index, &byte) in data.iter().enumerate() {
        let stream = index % STREAMS;
        reads.consume(stream, literal_code(byte).1);
        reads.ensure(stream);
    }
    reads.consume(end_stream, END_OF_BLOCK.1);
    for offset in 0..STREAMS {
        reads.ensure((end_stream + offset) % STREAMS);
    }
    reads.out
}

/// A literal's static Huffman code and its length in bits.
fn literal_code(byte: u8) -> (u32, usize) {
    if byte < 144 {
        (0x30 + u32::from(byte), 8)
    } else {
        (0x190 + u32::from(byte - 144), 9)
    }
}

/// Appends a Huffman code highest bit first, as DEFLATE packs codes.
fn push_code(stream: &mut Vec<bool>, (code, length): (u32, usize)) {
    for bit in (0..length).rev() {
        stream.push(code >> bit & 1 == 1);
    }
}

/// The decoder's view of each sub-stream: bits loaded and used so far.
struct Reads {
    streams: Vec<Vec<bool>>,
    loaded: [usize; STREAMS],
    consumed: [usize; STREAMS],
    out: Vec<u8>,
}

impl Reads {
    fn new(streams: Vec<Vec<bool>>) -> Self {
        Self {
            streams,
            loaded: [0; STREAMS],
            consumed: [0; STREAMS],
            out: Vec::new(),
        }
    }

    fn consume(&mut self, stream: usize, bits: usize) {
        self.consumed[stream] += bits;
        assert!(self.consumed[stream] <= self.loaded[stream]);
    }

    /// Loads `stream`'s next word, zero past its end, when it holds under
    /// 32 bits, as the decoder's refill does.
    fn ensure(&mut self, stream: usize) {
        if self.loaded[stream] - self.consumed[stream] >= WORD_BITS {
            return;
        }
        let start = self.loaded[stream];
        let mut word = 0_u32;
        for bit in 0..WORD_BITS {
            if self.streams[stream].get(start + bit) == Some(&true) {
                word |= 1 << bit;
            }
        }
        self.out.extend(word.to_le_bytes());
        self.loaded[stream] += WORD_BITS;
    }
}
