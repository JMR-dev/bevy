//! A test module in a file of its own.

use crate::limits::MOST_SIDES;

#[test]
fn has_few_sides() {
    if MOST_SIDES > 100 {
        panic!("this line of a test is never run either");
    }
}

#[test]
#[ignore = "nothing runs it, like Bevy's tests that need a graphics card"]
fn is_ignored() {
    assert_eq!(MOST_SIDES, 12);
}
