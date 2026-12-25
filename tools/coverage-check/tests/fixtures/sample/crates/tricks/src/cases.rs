//! Tests in a file whose name doesn't match its module's.

use crate::{arms, macros, never, wrapped};

#[test]
fn runs_what_is_compiled() {
    assert_eq!(wrapped::port(wrapped::Source::Local), 0);
    assert_eq!(wrapped::values(), [5]);
    assert_eq!(wrapped::selected(), 5);
    assert_eq!(wrapped::added(1), 4);
    assert_eq!(wrapped::squared(3), 9);
    assert_eq!(wrapped::settings().size, 4);
    assert_eq!(wrapped::endings(), ["a"]);
    assert_eq!(wrapped::unsettled(), 3);
    assert_eq!(wrapped::branching(true), 3);
    wrapped::settles();
    assert_eq!(arms::NAME.as_str(), "other");
    assert_eq!(arms::counted(), 3);
    assert_eq!(macros::outer(), 1);
    assert_eq!(macros::Greeter.greet(), 2);
    assert!(macros::template().contains("generated"));
    assert_eq!(<! as never::Count>::name(), "never");
}

use macros::Greets;

#[test]
fn has_a_line_that_never_runs() {
    if wrapped::endings().is_empty() {
        panic!("so this file must not count as normal code");
    }
}
