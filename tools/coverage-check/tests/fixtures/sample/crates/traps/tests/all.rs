//! Makes Cargo build the library without its tests too.

#[test]
fn uses_the_library() {
    assert_eq!(traps::sometimes::port(traps::sometimes::Source::Local), 0);
    assert_eq!(traps::local::with_items(), 3);
}
