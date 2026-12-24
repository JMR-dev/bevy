//! Tests that names which modules import from each other don't make compiling
//! go on forever.

use crate::wesl_limits_tests::{assert_accepted, assert_refused};

const MAIN: &str = "@fragment fn main() -> @location(0) f32 { return x; }";

#[test]
fn names_imported_in_a_circle_are_refused() {
    let from_m1 = format!("import package::shaders::m1::x; {MAIN}");
    let circles: [&[&str]; 4] = [
        &[&from_m1, "import package::shaders::m0::x;"],
        &[&from_m1, "import package::shaders::m1::x;"],
        &[
            &from_m1,
            "import package::shaders::m2::x;",
            "import package::shaders::m1::x;",
        ],
        &[
            &from_m1,
            "import package::shaders::m2::y as x;",
            "import package::shaders::m1::x as y;",
        ],
    ];
    for sources in circles {
        assert_refused(sources, "is imported in a circle");
    }
}

#[test]
fn names_passed_on_by_modules_compile() {
    let from_m1 = format!("import package::shaders::m1::x; {MAIN}");
    assert_accepted(&[
        &from_m1,
        "import package::shaders::m2::x;",
        "import package::shaders::m3::y as x;",
        "const y = 1.0;",
    ]);
}

/// Two modules may import from each other, if no name ends up where it began.
#[test]
fn modules_that_import_from_each_other_compile() {
    let back_to_main =
        format!("import package::shaders::m1::a as x; import package::shaders::m2::c; {MAIN}");
    assert_accepted(&[
        &back_to_main,
        "import package::shaders::m0::c as a;",
        "const c = 1.0;",
    ]);

    let through_a_function = "import package::shaders::m1::f; \
        @fragment fn main() -> @location(0) f32 { return f(); }";
    assert_accepted(&[
        through_a_function,
        "import package::shaders::m2::a as x; import package::shaders::m3::c; \
         fn f() -> f32 { return x; }",
        "import package::shaders::m1::c as a;",
        "const c = 1.0;",
    ]);
}
