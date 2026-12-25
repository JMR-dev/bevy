use super::*;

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

fn is_test(source: &Source, line: usize) -> bool {
    source.tests.iter().any(|span| span.contains(line))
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
    assert_eq!(piece_lines(&source)[7..], expected);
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
fn long_code_has_a_hash_of_its_trimmed_lines() {
    let span = |first, last| Span { first, last };
    // The value for "abc" is a well-known one.
    assert_eq!(
        hash(&["  abc\t"]),
        "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
    );
    assert_eq!(hash(&["a", " b "]), blake3::hash(b"a\nb").to_string());
    let long = parse(&"fn a() {}\n".repeat(31));
    assert_eq!(long.hash(span(1, 30)), None);
    assert_eq!(long.hash(span(1, 31)), Some(hash(&["fn a() {}"; 31])));
}

/// The conditions of all pieces in a function with this code.
fn conditions(code: &str) -> Vec<String> {
    let source = parse(&format!("fn a() {{ {code} }}"));
    // The first piece is the function itself.
    let inner = source.pieces.iter().skip(1);
    inner.map(|piece| piece.condition.to_string()).collect()
}

#[test]
fn an_arm_needs_its_own_condition_and_none_of_the_earlier_ones() {
    let select = "cfg_select! { unix => { b() } feature = \"c\" => { d() } _ => { e() } }";
    let expected = [
        "unix",
        "all(not(unix), feature = \"c\")",
        "all(not(unix), not(feature = \"c\"))",
    ];
    assert_eq!(conditions(select), expected);
    let chain = "cfg_if! { if #[cfg(unix)] { b() } else if #[cfg(c)] { d() } else { e() } }";
    let expected = ["unix", "all(not(unix), c)", "all(not(unix), not(c))"];
    assert_eq!(conditions(chain), expected);
    let alias = "crate::cfg::std! { if { b() } else { c() } } cfg::web! { d() }";
    let expected = ["crate::cfg::std", "not(crate::cfg::std)", "cfg::web"];
    assert_eq!(conditions(alias), expected);
    let switch = "cfg::switch! {{ #[cfg(unix)] => { b() } cfg::std => { c() } }}";
    assert_eq!(conditions(switch), ["unix", "all(not(unix), cfg::std)"]);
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
                 windows => HashMap::<u8, u8>::new(),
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
    // The nested function is compiled whenever the one around it is.
    assert_eq!(piece_lines(&source), [(3, 5), (7, 7)]);
}

#[test]
fn test_code_is_set_apart() {
    let source = sample!("src/area.rs");
    assert!(!is_test(&source, 71));
    assert!(is_test(&source, 79));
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
        assert_eq!(is_test(&source, 2), expected, "{attribute}");
    }
    assert!(is_test(&parse("#![cfg(test)]\nfn a() {}"), 2));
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
fn modules_need_what_the_modules_around_them_need() {
    let source = parse("mod a; #[cfg(all(test, unix))] mod b; #[cfg(test)] mod c { mod d; }");
    let modules = source.modules.iter();
    let conditions: Vec<_> = modules.map(|module| module.condition.to_string()).collect();
    assert_eq!(conditions, ["all()", "all(test, unix)", "test"]);
}

#[test]
fn constants_in_impls_and_traits_can_have_conditions() {
    let source = parse(
        "impl A { #[cfg(unix)] const B: fn() = || c(); }
         trait D { #[cfg(windows)] const E: fn() = || f(); }",
    );
    let pieces = source.pieces.iter();
    let conditions: Vec<_> = pieces.map(|piece| piece.condition.to_string()).collect();
    assert_eq!(conditions, ["unix", "windows"]);
    assert_eq!(source.place(1), "A::B");
}

#[test]
fn attributes_of_the_crate_are_no_conditions() {
    let source = parse(
        "#![cfg_attr(docsrs, feature(doc_cfg))]
         #![cfg_attr(not(feature = \"std\"), no_std)]
         fn a() {}",
    );
    assert_eq!(source.pieces[0].condition, Condition::ALWAYS);
}

#[test]
fn conditions_come_from_everything_around_the_code() {
    let source = parse(
        "#[cfg(unix)] impl A {
             #[cfg_attr(b, cfg(c), inline)] fn d() {
                 #[cfg(e)] #[cfg(f)] g();
             }
             #[inline] #[custom] fn h() {}
             #[coverage(off)] fn i() {}
             #[cfg_attr(b, custom)] fn j() {}
         }",
    );
    let pieces = source.pieces.iter();
    let conditions: Vec<_> = pieces.map(|piece| piece.condition.to_string()).collect();
    let expected = [
        "all(unix, any(not(b), c))",
        "all(unix, any(not(b), c), e, f)",
        "all(unix, ?)",
        "all(unix, ?)",
        "all(unix, any(not(b), ?))",
    ];
    assert_eq!(conditions, expected);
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
    assert!(is_test(&source, 15));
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
    let are_tests: Vec<_> = [3, 6, 8, 10].map(|line| is_test(&source, line)).into();
    assert_eq!(are_tests, [false, true, true, false]);
    assert_eq!(piece_lines(&source), [(3, 3), (10, 10)]);
}

#[test]
fn an_arm_that_cannot_be_read_is_an_error_with_its_line() {
    let cases = [
        ("cfg_select! {\n windows => {\n let = 1;\n }\n }", 4),
        // At the end of the arm, which has no place of its own.
        ("cfg_select! {\n windows => {\n let a =\n }\n }", 2),
    ];
    for (code, line) in cases {
        let text = format!("fn a() {{\n{code}\n}}");
        let error = Source::parse("crates/a/src/lib.rs", &text).unwrap_err();
        let error = error.to_string();
        let expected = format!("crates/a/src/lib.rs:{line}: ");
        assert!(error.starts_with(&expected), "{error}");
    }
}

#[test]
fn code_nested_too_deep_is_refused() {
    let nested = |depth: usize| {
        let (open, close) = ("(".repeat(depth), ")".repeat(depth));
        Source::parse(
            "crates/a/src/lib.rs",
            &format!("fn a() -> u8 {{\n    {open}1{close}\n}}"),
        )
    };
    // The function's own braces count too. Code just below the limit needs nearly all of the stack
    // that a test has, so `nested_code_fits_on_the_stack_of_every_system` runs the tool on it.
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
