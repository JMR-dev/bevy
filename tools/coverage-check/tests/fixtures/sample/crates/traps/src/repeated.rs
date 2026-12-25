//! Lines that look the same, only one of which is never run.

/// Tests skip the first addition once, and the second one never.
pub fn adds(value: usize) -> usize {
    let mut sum = 0;
    if value > 1 {
        sum += value;
    }
    if value > 0 {
        sum += 1;
    }
    sum
}
