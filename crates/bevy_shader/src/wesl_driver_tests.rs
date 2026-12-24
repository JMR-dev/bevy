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

/// The compiler says the first byte after the last symbol is where the end of
/// the file is, even if that is only a part of a character.
#[test]
fn errors_before_blanks_beyond_ascii_are_reported() {
    for blank in ["\u{85}", "\u{a0}", "\u{2028}", "\u{2029}", "\u{3000}"] {
        for after in ["", " ", "// a comment"] {
            let unfinished = format!("fn f() {{ _ = 1 +{blank}{after}");
            assert_refused(&[&unfinished], "unexpected end of file");
        }
    }
}

#[test]
fn errors_show_the_module_they_are_in() {
    let main = format!("import package::shaders::m1::x; {MAIN}");
    for mistake in [
        "const x = missing;",
        "const x = 1.0; const x = 2.0;",
        "const x = y; const y = x;",
        "@if(true) @if(true) const x = 1.0;",
        "const x = ;",
    ] {
        assert_refused(&[&main, mistake], "shaders/m1.wesl");
        // The mistake is in the main module here.
        assert_refused(&[&format!("{mistake} {MAIN}")], "shaders/m0.wesl");
    }
    // With what is wrong, the source around it is shown.
    assert_refused(&[&main, "const x = missing;"], "const x = missing;");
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

/// The compiler drops blocks outside functions that have no `@if`.
#[test]
fn imports_used_only_in_dropped_blocks_compile() {
    let main = "import package::shaders::m1::y; { const z = y; } const x = 1.0;";
    assert_accepted(&[&format!("{main} {MAIN}"), "const y = 1.0;"]);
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
