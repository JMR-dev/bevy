#![allow(
    clippy::doc_markdown,
    unfulfilled_lint_expectations,
    reason = "the macro is written for types that a crate exports"
)]

use crate::define_atomic_id;
use core::num::NonZero;

define_atomic_id!(TestId);

#[test]
fn identifiers_are_unique_and_convertible() {
    let [first, second] = [TestId::new(), TestId::new()];
    assert_ne!(first, second);
    assert!(first < second);

    let number = NonZero::<u32>::from(second);
    assert_eq!(TestId::from(number), second);
    let chosen = NonZero::new(77).unwrap();
    assert_eq!(NonZero::from(TestId::from(chosen)), chosen);
}
