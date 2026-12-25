use super::*;
use crate::condition::Facts;

/// Parses a file of the measured workspace.
macro_rules! sample {
    ($path:literal) => {
        Source::parse(
            concat!("crates/shapes/", $path),
            include_str!(concat!("../../tests/fixtures/sample/crates/shapes/", $path)),
        )
        .unwrap()
    };
}

/// Parses a few lines as the file `crates/a/src/lib.rs`.
fn parse(text: &str) -> Source {
    Source::parse("crates/a/src/lib.rs", text).unwrap()
}

fn piece_lines(source: &Source) -> Vec<(usize, usize)> {
    let pieces = source.pieces.iter();
    pieces
        .map(|piece| (piece.span.first, piece.span.last))
        .collect()
}

#[test]
fn constants_and_declarations_are_not_expected_in_a_report() {
    assert_eq!(piece_lines(&sample!("src/limits.rs")), []);
    assert_eq!(piece_lines(&sample!("src/lib.rs")), []);
}

#[test]
fn finds_functions_and_conditional_code_inside_them() {
    let source = sample!("src/conditional.rs");
    let expected = [
        (5, 7),
        (11, 13),
        (17, 19),
        (22, 39),
        (24, 27),
        (28, 29),
        (30, 31),
        (33, 34),
    ];
    assert_eq!(piece_lines(&source), expected);
}

#[test]
fn finds_functions_in_macros() {
    let source = sample!("src/generated.rs");
    assert_eq!(piece_lines(&source), [(11, 13), (16, 18), (35, 37)]);
    assert_eq!(source.place(12), "impl_sides!::sides");
    assert_eq!(source.place(35), "on_the_web!::window_sides");
}

#[test]
fn finds_the_arms_of_conditional_macros() {
    let source = sample!("src/platform.rs");
    // Not the arms of `import`, which have nothing to run.
    let expected = [(7, 26), (9, 11), (12, 14), (17, 19), (20, 22), (29, 37)];
    assert_eq!(piece_lines(&source)[..6], expected);
    assert_eq!(source.place(9), "canvas_title");
}

#[test]
fn finds_closures_outside_functions_but_not_constants() {
    let source = sample!("src/platform.rs");
    let expected = [(47, 56), (48, 51), (52, 55), (60, 60)];
    assert_eq!(piece_lines(&source)[6..], expected);
}

#[test]
fn functions_that_need_a_value_of_the_never_type_are_named_but_not_expected() {
    let source = sample!("src/platform.rs");
    assert_eq!(source.place(42), "<! as HasArea>::area");
    assert!(!piece_lines(&source).contains(&(41, 43)));
}

#[test]
fn an_arm_starts_with_its_condition() {
    let source = parse(
        "fn a() {
             cfg_select! {
                 windows => (),
                 all(
                     unix,
                 ) => { b() },
                 _ => { c() }
             }
         }",
    );
    assert_eq!(piece_lines(&source), [(1, 9), (4, 6), (7, 7)]);
}

#[test]
fn an_arm_needs_its_own_condition_and_none_of_the_earlier_ones() {
    let holds = |code: &str, facts: &[(&str, bool)]| -> Vec<Option<bool>> {
        let mut known = Facts::default();
        for (condition, value) in facts {
            known.learn(&Condition::read(condition.parse().unwrap()), *value);
        }
        // The first piece is the function itself.
        let source = parse(&format!("fn a() {{ {code} }}"));
        let arms = source.pieces.iter().skip(1);
        arms.map(|piece| known.holds(&piece.condition)).collect()
    };
    let (yes, no) = (Some(true), Some(false));

    let select = "cfg_select! { unix => { b() } feature = \"c\" => { d() } _ => { e() } }";
    assert_eq!(holds(select, &[("unix", true)]), [yes, no, no]);
    assert_eq!(holds(select, &[("unix", false)]), [no, None, None]);

    let chain = "cfg_if! { if #[cfg(unix)] { b() } else if #[cfg(windows)] { c() } else { d() } }";
    assert_eq!(
        holds(chain, &[("unix", false), ("windows", true)]),
        [no, yes, no]
    );
    assert_eq!(
        holds(chain, &[("any(unix, windows)", false)]),
        [no, no, yes]
    );

    let alias = "crate::cfg::std! { if { b() } else { c() } } cfg::std! { d() }";
    assert_eq!(holds(alias, &[("cfg::std", true)]), [yes, no, yes]);
    let switch = "cfg::switch! {{ #[cfg(unix)] => { b() } cfg::std => { c() } }}";
    let facts = [("unix", false), ("cfg::std", true)];
    assert_eq!(holds(switch, &facts), [no, yes]);
}

#[test]
fn macros_that_only_ask_for_a_condition_have_no_arms() {
    let source = parse(
        "fn a() {
             if crate::cfg::std!() {
                 crate::cfg::std! { b() }
             }
         }",
    );
    assert_eq!(piece_lines(&source), [(1, 5), (3, 3)]);
}

#[test]
fn conditional_macros_in_impls_and_traits_are_walked() {
    let source = parse(
        "impl A {
             cfg::alloc! { fn b(&self) { #[cfg(unix)] c(); } }
         }
         trait D {
             cfg::std! { if { fn e() {} } else { fn e(); } }
         }",
    );
    assert_eq!(piece_lines(&source), [(2, 2), (2, 2), (5, 5)]);
    assert_eq!(source.place(5), "D::cfg::std!::e");
}

#[test]
fn arms_need_no_braces() {
    let source = parse(
        "fn a() {
             cfg_select! {
                 windows => b(1, 2),
                 unix => { c() }
                 _ => d()
             }
         }",
    );
    assert_eq!(piece_lines(&source), [(1, 7), (3, 3), (4, 4), (5, 5)]);
}

#[test]
fn finds_the_arms_of_bevys_own_conditional_macros() {
    let source = parse(
        "fn a() {
             crate::cfg::std! {
                 if {
                     b();
                 } else {
                     c();
                 }
             }
             bevy_platform::cfg::switch! {{
                 #[cfg(unix)] => {
                     d();
                 }
                 _ => { e() }
             }}
             other! {
                 _ => { f() }
             }
         }",
    );
    let expected = [(1, 18), (3, 5), (5, 7), (10, 12), (13, 13)];
    assert_eq!(piece_lines(&source), expected);
}

#[test]
fn names_the_innermost_item() {
    let source = sample!("src/area.rs");
    let expected = [
        (3, ""),
        (6, "Rectangle"),
        (17, "Rectangle::square"),
        (44, "UNIT"),
        (48, "<Rectangle as HasArea>::area"),
        (54, "<Rectangle as From<(f32, f32)>>::from"),
        (60, "<(f32, f32) as From<Rectangle>>::from"),
        (67, "larger"),
    ];
    for (line, name) in expected {
        assert_eq!(source.place(line), name, "line {line}");
    }
}

#[test]
fn names_nested_items_by_their_path() {
    let source = parse(
        "mod inner {
             impl<'a, T: Send> Guard<'a, dyn Fn(&'a mut T) -> u8> {
                 fn outer() {
                     fn nested() {}
                 }
             }
             trait Shape { fn sides(&self) -> u32 { 4 } }
         }",
    );
    assert_eq!(
        source.place(4),
        "inner::Guard<'a, dyn Fn(&'a mut T)->u8>::outer::nested"
    );
    assert_eq!(source.place(7), "inner::Shape::sides");
    assert_eq!(piece_lines(&source), [(3, 5), (4, 4), (7, 7)]);
}

#[test]
fn test_code_is_set_apart() {
    let source = sample!("src/area.rs");
    assert!(!source.is_test(71));
    assert!(source.is_test(79));
}

#[test]
fn only_conditions_that_need_a_test_mean_test_code() {
    let cases = [
        ("#[test]", true),
        ("#[cfg(test)]", true),
        ("#[cfg(doctest)]", true),
        ("#[cfg(all(unix, all(feature = \"a\", test)))]", true),
        ("#[cfg(any(test, feature = \"a\"))]", false),
        ("#[cfg(not(test))]", false),
        ("#[cfg(feature = \"test\")]", false),
        ("#[cfg_attr(test, inline)]", false),
    ];
    for (attribute, expected) in cases {
        let source = parse(&format!("{attribute}\nfn a() {{}}"));
        assert_eq!(source.is_test(2), expected, "{attribute}");
    }
    assert!(parse("#![cfg(test)]\nfn a() {}").is_test(2));
}

#[test]
fn finds_modules_where_rust_looks_for_them() {
    // By the reference: https://doc.rust-lang.org/reference/items/modules.html
    let text = "mod c; #[path = \"d.rs\"] mod e; mod inner { mod f; #[path = \"g.rs\"] mod h; }";
    let cases = [
        (
            "a/lib.rs",
            ["a/c.rs", "a/d.rs", "a/inner/f.rs", "a/inner/g.rs"],
        ),
        (
            "a/b/mod.rs",
            ["a/b/c.rs", "a/b/d.rs", "a/b/inner/f.rs", "a/b/inner/g.rs"],
        ),
        (
            "a/b.rs",
            ["a/b/c.rs", "a/d.rs", "a/b/inner/f.rs", "a/b/inner/g.rs"],
        ),
    ];
    for (path, expected) in cases {
        let source = Source::parse(path, text).unwrap();
        let first_choices: Vec<_> = source
            .modules
            .iter()
            .map(|module| &module.files[0])
            .collect();
        assert_eq!(first_choices, expected);
        assert!(source.modules[0].files[1].ends_with("/c/mod.rs"));
    }
}

#[test]
fn modules_inside_test_modules_are_for_tests() {
    let source = parse("mod a; #[cfg(all(test, unix))] mod b; #[cfg(test)] mod c { mod d; }");
    let is_test: Vec<_> = source.modules.iter().map(|module| module.is_test).collect();
    assert_eq!(is_test, [false, true, true]);
}

#[test]
fn conditional_statements_of_every_kind_are_found() {
    let source = parse(
        "fn a(mut b: u32) {
             #[cfg(unix)]
             let c = 1;
             #[cfg(unix)]
             let d;
             #[cfg(unix)]
             b += 1;
             #[cfg(unix)]
             b.pow(2).min(3);
             #[cfg(unix)]
             println!(\"b\");
             #[cfg(unix)]
             use std::fs;
             #[cfg(test)]
             b.pow(3);
         }",
    );
    let expected = [(1, 16), (2, 3), (6, 7), (8, 9), (10, 11)];
    assert_eq!(piece_lines(&source), expected);
    assert!(source.is_test(15));
}

#[test]
fn macro_tokens_that_only_look_like_functions_are_passed_over() {
    let source = parse(
        "macro_rules! make {
             ($name:ident, $body:block, $kind:ty) => {
                 type Callback = fn(u32) -> $kind;
                 extern \"C\" { fn outside(); }
                 fn $name() $body
                 fn $name() { 1 }
             };
         }",
    );
    assert_eq!(piece_lines(&source), [(6, 6)]);
    assert_eq!(source.place(6), "make!::$name");
}

#[test]
fn functions_that_a_macro_only_quotes_are_passed_over() {
    let source = parse(
        "fn a() {
             quote! { fn b() {} };
             syn::parse_quote! { fn c() {} };
             other! { { quote_spanned! { span => fn d() {} } } fn e() {} }
         }",
    );
    assert_eq!(piece_lines(&source), [(1, 5), (4, 4)]);
    assert_eq!(source.place(4), "a::other!::e");
}

#[test]
fn attributes_in_macros_decide_what_is_a_test() {
    let source = parse(
        "macro_rules! make {
             () => {
                 fn a() {}
                 #[test]
                 #[should_panic(expected = \"b\")]
                 pub(crate) async fn b() {}
                 #[cfg(all(test, unix))]
                 unsafe extern \"C\" fn c() {}
                 #[inline]
                 fn d() {}
             };
         }",
    );
    let are_tests: Vec<_> = [3, 6, 8, 10].map(|line| source.is_test(line)).into();
    assert_eq!(are_tests, [false, true, true, false]);
    assert_eq!(piece_lines(&source), [(3, 3), (10, 10)]);
}

#[test]
fn an_arm_that_cannot_be_read_is_an_error_with_its_line() {
    let cases = [
        ("cfg_select! {\n windows => {\n let = 1;\n }\n }", 4),
        // The error is at the end of the arm, which has no place of its own.
        ("cfg_select! {\n windows => {\n let a =\n }\n }", 3),
    ];
    for (code, line) in cases {
        let text = format!("fn a() {{\n{code}\n}}");
        let error = Source::parse("crates/a/src/lib.rs", &text).unwrap_err();
        let error = error.to_string();
        let expected = format!("crates/a/src/lib.rs:{line}: `cfg_select!`: ");
        assert!(error.starts_with(&expected), "{error}");
    }
}

#[test]
fn nesting_is_followed_up_to_a_limit() {
    let nested = |depth: usize| {
        let (open, close) = ("(".repeat(depth), ")".repeat(depth));
        Source::parse(
            "crates/a/src/lib.rs",
            &format!("fn a() -> u8 {{\n    {open}1{close}\n}}"),
        )
    };
    // The function's own braces count too.
    assert!(nested(MOST_NESTED - 1).is_ok());
    let error = nested(MOST_NESTED).unwrap_err().to_string();
    assert!(error.starts_with("crates/a/src/lib.rs:2: "), "{error}");
    assert!(nested(100_000).is_err());
}

#[test]
fn a_file_that_is_not_rust_is_named_with_the_line() {
    let error = Source::parse("crates/a/src/lib.rs", "fn a() {}\nfn {").unwrap_err();
    let error = error.to_string();
    assert!(error.starts_with("crates/a/src/lib.rs:2: "), "{error}");
}
