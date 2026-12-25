use crate::DebugName;
use alloc::{borrow::Cow, format, string::String, vec::Vec};

struct Sample;

/// What a name shows, which is only a hint without the `debug` feature.
fn shown(name: &'static str) -> &'static str {
    if DebugName::ENABLED {
        name
    } else {
        "<Enable the debug feature to see the name>"
    }
}

#[test]
fn every_constructor_keeps_the_name() {
    let names = [
        DebugName::borrowed("a::b"),
        DebugName::owned("a::b".into()),
        DebugName::from("a::b"),
        DebugName::from(String::from("a::b")),
        DebugName::from(Cow::Borrowed("a::b")),
    ];
    for name in names {
        assert_eq!(&*name, shown("a::b"));
        assert_eq!(format!("{name}"), shown("a::b"));
        assert_eq!(format!("{name:?}"), format!("{:?}", shown("a::b")));
        #[cfg(feature = "debug")]
        assert_eq!(name.as_string(), "a::b");
        assert_eq!(Cow::from(name), shown("a::b"));
    }
}

#[test]
fn types_are_named_with_their_path() {
    let path = concat!(module_path!(), "::Sample");
    assert_eq!(&*DebugName::type_name::<Sample>(), shown(path));
    assert_eq!(&*DebugName::type_name_of_val(&Sample), shown(path));
    assert_eq!(&*DebugName::type_name::<str>(), shown("str"));
}

#[test]
fn short_names_leave_the_paths_out() {
    let name = DebugName::type_name::<Vec<Option<Sample>>>();
    assert_eq!(
        format!("{}", name.shortname()),
        shown("Vec<Option<Sample>>")
    );
}
