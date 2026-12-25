//! Limits how much memory naga takes to read SPIR-V.
//!
//! naga writes out each element of an array that one is inserted into, and lists
//! all constants and variables of a file again for each function. So this adds up
//! both before naga reads the file.

use std::collections::HashMap;

use crate::shader_limits::MAX_VALUES;

/// Refuses SPIR-V for which naga would list too many values. Files that are cut
/// short or malformed pass, since naga refuses them.
pub(crate) fn check_lists(bytes: &[u8]) -> Result<(), String> {
    const HEADER_WORDS: usize = 5;
    let (words, _) = bytes.as_chunks::<4>();
    let words: Vec<u32> = words.iter().map(|word| u32::from_le_bytes(*word)).collect();
    let mut rest = words.get(HEADER_WORDS..).unwrap_or(&[]);
    let mut lists = Lists::default();
    while let Some(&first) = rest.first() {
        // An instruction's first word is its length in words, then its opcode.
        let length = (first >> 16) as usize;
        if length == 0 || length > rest.len() {
            break;
        }
        let (instruction, after) = rest.split_at(length);
        lists.read(first & 0xffff, &instruction[1..]);
        rest = after;
    }
    if lists.listed > MAX_VALUES {
        return Err(format!(
            "the file inserts into arrays that are too large, or has too many functions \
             and constants: naga would list over {MAX_VALUES} values"
        ));
    }
    Ok(())
}

/// A type that has parts.
enum Composite {
    /// So many parts of the type with this id.
    Same(u64, u32),
    /// Parts of the types with these ids.
    Struct(Vec<u32>),
}

#[derive(Default)]
struct Lists {
    composites: HashMap<u32, Composite>,
    /// The constants that can be the size of an array.
    numbers: HashMap<u32, u32>,
    /// How many constants and variables come before the functions.
    globals: u64,
    functions: u64,
    /// How many values naga lists for the instructions so far.
    listed: u64,
}

impl Lists {
    /// Reads one instruction. Ones with too few operands are passed over.
    fn read(&mut self, opcode: u32, operands: &[u32]) {
        const TYPE_VECTOR: u32 = 23;
        const TYPE_MATRIX: u32 = 24;
        const TYPE_ARRAY: u32 = 28;
        const TYPE_STRUCT: u32 = 30;
        const FIRST_CONSTANT: u32 = 41;
        const CONSTANT: u32 = 43;
        const LAST_CONSTANT: u32 = 52;
        const FUNCTION: u32 = 54;
        const VARIABLE: u32 = 59;
        const COMPOSITE_INSERT: u32 = 82;
        const UNDEFINED: u32 = 1;

        match (opcode, operands) {
            (TYPE_VECTOR | TYPE_MATRIX, &[id, base, count, ..]) => {
                self.composites
                    .insert(id, Composite::Same(count.into(), base));
            }
            (TYPE_ARRAY, &[id, base, size, ..]) => {
                let size = self.numbers.get(&size).copied().unwrap_or(0);
                self.composites
                    .insert(id, Composite::Same(size.into(), base));
            }
            (TYPE_STRUCT, [id, members @ ..]) => {
                self.composites
                    .insert(*id, Composite::Struct(members.to_vec()));
            }
            (FIRST_CONSTANT..=LAST_CONSTANT | VARIABLE | UNDEFINED, _) if self.functions == 0 => {
                self.globals += 1;
                if let (CONSTANT, &[_, id, value, ..]) = (opcode, operands) {
                    self.numbers.insert(id, value);
                }
            }
            (FUNCTION, _) => {
                self.functions += 1;
                self.listed = self.listed.saturating_add(self.globals);
            }
            (COMPOSITE_INSERT, &[type_id, _, _, _, ref indices @ ..]) => {
                let parts = self.parts_listed(type_id, indices);
                self.listed = self.listed.saturating_add(parts);
            }
            _ => {}
        }
    }

    /// How many parts naga lists to insert into the type with this id at `indices`:
    /// all of each composite on the way.
    fn parts_listed(&self, mut type_id: u32, indices: &[u32]) -> u64 {
        let mut listed: u64 = 0;
        for &index in indices {
            match self.composites.get(&type_id) {
                Some(&Composite::Same(count, base)) => {
                    listed = listed.saturating_add(count);
                    type_id = base;
                }
                Some(Composite::Struct(members)) => {
                    listed = listed.saturating_add(members.len() as u64);
                    let Some(&member) = members.get(index as usize) else {
                        break;
                    };
                    type_id = member;
                }
                None => break,
            }
        }
        listed
    }
}
