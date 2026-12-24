//! Tests that shaders whose constants stand for too many values are refused, and
//! that ordinary ones with many constants aren't.

use std::time::Instant;

use bevy_shader::nesting::blank_comments;

use crate::constant_values::check_constants;
use crate::shader_limits::MAX_VALUES;

fn is_accepted(source: &str) -> bool {
    check_constants(&blank_comments(source)).is_ok()
}

/// `levels` constants, each an array of `copies` of the one before.
pub(crate) fn nested(copies: usize, levels: usize) -> String {
    let array = |of: &str| format!("array({})", vec![of; copies].join(", "));
    let mut source = format!("const a1 = {};", array("1"));
    for level in 2..=levels {
        let copy = format!("a{}", level - 1);
        source += &format!("const a{level} = {};", array(&copy));
    }
    source
}

#[test]
fn constants_that_hold_copies_of_others_multiply() {
    // 24^4 is 331,776.
    assert!(is_accepted(&nested(24, 4)));
    assert!(!is_accepted(&nested(24, 5)));
    assert!(!is_accepted(&nested(100, 30)));
    // The order doesn't matter.
    let constants = nested(24, 5);
    let reversed: Vec<&str> = constants.split_inclusive(';').rev().collect();
    assert!(!is_accepted(&reversed.concat()));
}

/// Functions can have constants with the same name. The largest counts, whatever
/// the order is.
#[test]
fn constants_that_share_a_name_all_count() {
    let large = format!("fn f() {{ {} const b = a4; }}", nested(24, 4));
    let small = "fn g() { const b = c; } const c = 1;";
    let uses = "fn h() { let x = array(b, b, b); }";
    for order in [
        [&large, small, uses],
        [small, &large, uses],
        [uses, small, &large],
    ] {
        assert!(!is_accepted(&order.concat()));
    }
    // `b` uses `a`, and what else is called `b` is found first.
    let circle = "fn f() { const b = 1; } fn g() { const b = a4; } const d = array(b, b, b, b);";
    assert!(!is_accepted(&format!("{circle} {}", nested(24, 4))));
}

#[test]
fn each_use_of_a_constant_counts() {
    let uses = |count: usize| {
        let values = vec!["1"; 1_000].join(",");
        let uses = "let b: array<f32, 1000> = a;".repeat(count);
        format!("const a = array({values}); fn f() {{ {uses} }}")
    };
    assert!(is_accepted(&uses(500)));
    assert!(!is_accepted(&uses(1_500)));
}

/// Tables are often read in many places. That copies only what is read.
#[test]
fn an_index_uses_one_element() {
    let row = format!("vec4({})", ["1.0"; 4].join(","));
    let rows = vec![row.as_str(); 1_000].join(",");
    let table = format!("const table = array<vec4<f32>, 1000>({rows});");
    let reads = "x += table[i].y;".repeat(10_000);
    assert!(is_accepted(&format!(
        "{table} fn f(i: u32) {{ var x = 0.0; {reads} }}"
    )));
    // An element can itself be too large.
    let copies = "const b = array(a4[0], a4[1]);".repeat(10);
    assert!(is_accepted(&format!("{} {copies}", nested(24, 4))));
    let copies = "const b = array(a4[0], a4[1]);".repeat(30);
    assert!(!is_accepted(&format!("{} {copies}", nested(24, 4))));
}

#[test]
fn zeros_of_large_arrays_are_refused() {
    let too_many = MAX_VALUES + 1;
    for type_of in [
        format!("array<bool, {too_many}>"),
        format!("array<bool, {too_many}u>"),
        format!("array\u{200e}<bool, {too_many}>"),
        "array<bool, 0xffffffff>".to_string(),
        "array<vec3<f32>, 1 << 30>".to_string(),
        "array<bool, 2 * (1000 + 2000) * 1000>".to_string(),
        "array<bool, -(-3000000)>".to_string(),
        "array<bool, (1 << 30 >> 8)>".to_string(),
        "array<bool, u32(LARGE) / 2>".to_string(),
        "array<array<bool, 2000>, 2000>".to_string(),
        "array<Alias, 2000>".to_string(),
        "Alias2".to_string(),
        "Struct".to_string(),
        // How large these are can't be told here.
        "array<bool, max(1, 2)>".to_string(),
        "array<bool, vec2(1, 2).x>".to_string(),
    ] {
        let source = |value: &str| {
            format!(
                "const LARGE = 10000000; alias Alias = array<bool, 2000>; \
                 alias Alias2 = array<Alias, 2000>; \
                 struct Struct {{ @size(16) a: f32, b: Alias2 }} \
                 fn f() {{ var x: {type_of}; {value} }}"
            )
        };
        assert!(is_accepted(&source("")), "{type_of}");
        let zero = format!("let y = {type_of}();");
        assert!(!is_accepted(&source(&zero)), "{type_of}");
    }
}

/// A constant in a function can have the name of an override.
#[test]
fn an_override_does_not_hide_a_constant() {
    let shader = |size: u32| {
        format!("override N = 1; fn f() {{ const N = {size}; let x = array<bool, N>(); }}")
    };
    assert!(is_accepted(&shader(1_000)));
    assert!(!is_accepted(&shader(2_000_000_000)));
}

#[test]
fn functions_can_have_sizes_of_the_same_name() {
    let functions = |uses: &str, sizes: [u32; 2]| {
        sizes.map(|size| {
            format!("fn f{size}() {{ const N = {size}; let x = array<f32, {uses}>(); }}")
        })
    };
    assert!(is_accepted(&functions("N", [4, 8]).concat()));
    assert!(!is_accepted(&functions("N", [4, 5_000_000]).concat()));
    assert!(!is_accepted(&functions("N", [5_000_000, 4]).concat()));
    // The smaller one makes this large, so the largest isn't enough to tell.
    assert!(!is_accepted(
        &functions("5000001 - N", [1, 5_000_000]).concat()
    ));
}

/// naga calculates with 32 bits, and goes on with what is left of numbers that
/// don't fit.
#[test]
fn sizes_that_wrap_around_are_refused() {
    for size in [
        "u32(-1i) / 8u",
        "(0u - 1u) / 8u",
        "(ZERO - 1) / 8",
        "(ALIASED - 1) / 8",
        "0 - (1i << 20u) * 3072",
        "(2147483647i + 2i) / -8i",
        "-(i32(4294967288u) * 1000000)",
        "(u32(-1i) & 16777215u)",
    ] {
        let source = format!(
            "alias U = u32; const ZERO: u32 = 0; const ALIASED: U = 0; \
             fn f() {{ let x = array<bool, {size}>(); }}"
        );
        assert!(!is_accepted(&source), "{size}");
    }
    for size in [
        "u32(8i) - 1u",
        "u32(N) + 1u",
        "i32(8u) - 9 + 2",
        "4294967295u / 1073741824u",
        "SIZE * 2 - 1",
        "10 + OFFSET",
        "-8 / -2",
    ] {
        let source = format!(
            "const N = 7; const SIZE: u32 = 8; const OFFSET: i32 = -3; \
             fn f() {{ let x = array<bool, {size}>(); }}"
        );
        assert!(is_accepted(&source), "{size}");
    }
}

#[test]
fn ordinary_zeros_are_accepted() {
    for source in [
        "var<private> a = array<vec4<f32>, 4096>();",
        "const N = 16u; const M = N * 4 - 1; var<private> a = array<f32, M>();",
        "const HALF = 64u >> 1u; fn f() { var a = array<f32, HALF>(); }",
        "fn f() { var a = array<f32, (1 << 30 >> 20) + 1>(); }",
        "override N = 16; var<workgroup> a: array<f32, N * 100000000>;",
        "struct S { a: array<f32, 8>, b: vec2<f32> } fn f() { let s = S(); let t = S().a; }",
        "struct Big { a: array<u32, 100000000> } @group(0) @binding(0) var<storage> b: Big;",
        "fn f() { let a = b < c; let d = array(a, b < c, d > e)[0]; }",
    ] {
        assert!(is_accepted(source), "{source}");
    }
}

/// naga refuses these. This only has to come to an end, and quickly.
#[test]
fn nonsense_does_not_stop_the_check() {
    let nested_arrays = "array<".repeat(150_000);
    let closed_arrays = format!("{nested_arrays}{}()", ">".repeat(150_000));
    let brackets = format!("const a = {};", "(".repeat(300_000));
    let minuses = format!("const a = array<f32, {}1>();", "-".repeat(300_000));
    let chain: String = (0..30_000)
        .map(|i| format!("const c{i} = c{};", i + 1))
        .collect();
    let one_name = "fn f() { const b = b; }".repeat(40_000);
    let without_end = "const a ".repeat(130_000);
    let in_each_other = format!("{};", "const a = ".repeat(100_000));
    let open_structs = "struct a { ".repeat(90_000);
    let sizes = format!("{}1{}", "array<bool, ".repeat(60_000), ">()".repeat(60_000));
    let start = Instant::now();
    for source in [
        "const a = a; const b = c + b; const c = b;",
        "const",
        "const a",
        "const a =",
        "const = ; alias ; struct } override",
        "array<",
        "const a = array<f32, >(); const b = array<>();",
        "struct A { a: A } const a = A();",
        &nested_arrays,
        &closed_arrays,
        &brackets,
        &minuses,
        &one_name,
        &chain,
        &without_end,
        &in_each_other,
        &open_structs,
        &sizes,
    ] {
        let _ = check_constants(source);
    }
    // All of them take a few seconds without optimizations.
    let seconds = start.elapsed().as_secs();
    assert!(seconds < 40, "took {seconds} seconds");
}
