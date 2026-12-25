//! Makes Cargo build the library without its tests too.

#[test]
fn uses_the_library() {
    assert_eq!(traps::sometimes::port(traps::sometimes::Source::Local), 0);
}
