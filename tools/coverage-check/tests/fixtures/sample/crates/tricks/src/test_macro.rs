//! Tests that a macro writes, outside of any test module.

macro_rules! test_sum {
    ($name:ident, $sum:expr) => {
        #[test]
        fn $name() {
            if $sum > 100 {
                panic!("this line of a test is never run");
            }
        }
    };
}

test_sum!(adds, 1 + 2);
