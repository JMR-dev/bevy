//! Tests which mistakes in WESL are reported before a shader is translated, and
//! that looking for them doesn't take long.

use crate::wesl_limits_tests::{assert_accepted, assert_refused};

/// A shader of these declarations, which returns `value`.
fn shader(declarations: &str, value: &str) -> String {
    format!("{declarations} @fragment fn main() -> @location(0) f32 {{ return {value}; }}")
}

/// With wesl's own checks, each of these takes over a minute in a debug build.
#[test]
fn long_chains_of_declarations_compile() {
    const LENGTH: usize = 2_000;
    let chain = |link: &dyn Fn(usize) -> String| (0..LENGTH).map(link).collect::<String>();
    let constants = chain(&|i| format!("const c{i} = c{};", i + 1));
    let reversed = chain(&|i| format!("const c{} = c{i};", i + 1));
    let aliases = chain(&|i| format!("alias a{i} = a{};", i + 1));
    let functions = chain(&|i| format!("fn g{i}() -> f32 {{ return g{}(); }}", i + 1));
    let structs = chain(&|i| format!("struct S{i} {{ a: S{} }}", i + 1));
    for (declarations, value) in [
        (format!("{constants} const c{LENGTH} = 1.0;"), "c0"),
        (format!("const c0 = 1.0; {reversed}"), "c2000"),
        (format!("{aliases} alias a{LENGTH} = f32;"), "a0(1.0)"),
        (
            format!("{functions} fn g{LENGTH}() -> f32 {{ return 1.0; }}"),
            "g0()",
        ),
        (
            format!("{structs} struct S{LENGTH} {{ a: f32 }} var<private> s: S0;"),
            "f32(all(s.a == s.a))",
        ),
    ] {
        assert_accepted(&[&shader(&declarations, value)]);
    }
}

#[test]
fn declarations_that_use_themselves_are_refused() {
    for declarations in [
        "const a = a;",
        "const a = b; const b = a;",
        "const a = b + 1.0; const b = c; const c = vec2(a).x;",
        "alias a = array<b, 2>; alias b = a;",
        "struct a { b: b } struct b { a: array<a, 2> }",
        "fn a() -> f32 { return b(); } fn b() -> f32 { if true { return a(); } return 1.0; }",
        "const unused = 1.0; const a = b; const b = a;",
    ] {
        assert_refused(&[&shader(declarations, "1.0")], "is cyclic via");
    }
    let named = shader("const a = b; const b = a;", "1.0");
    assert_refused(&[&named], "declaration of `a` is cyclic via `b`");
    // These share what they use, and a local name hides that of a declaration.
    let shared = "const a = b + c; const b = d; const c = d; const d = 1.0;";
    assert_accepted(&[&shader(shared, "a + b")]);
    let hidden = "fn f() -> f32 { return g(1.0); } fn g(f: f32) -> f32 { return f; }";
    assert_accepted(&[&shader(hidden, "f()")]);
}

#[test]
fn declarations_that_use_themselves_through_modules_are_refused() {
    let imports = "import package::shaders::m1::b;";
    let main = format!("{imports} {}", shader("const a = b;", "a"));
    let other = "import package::shaders::m0::a; const b = a;";
    assert_refused(&[&main, other], "is cyclic via");
}

#[test]
fn names_declared_twice_are_refused() {
    let import = "import package::shaders::m1::a;";
    for (imports, declarations) in [
        ("", "const a = 1.0; const a = 2.0;"),
        ("", "const a = 1.0; fn a() {}"),
        (import, "const a = 1.0;"),
        ("import package::shaders::m1::{a, b::{c, a}};", ""),
        ("import package::shaders::m1::{a, b as a};", ""),
    ] {
        let main = format!("{imports} {}", shader(declarations, "1.0"));
        assert_refused(&[&main, "const a = 1.0;"], "duplicate declaration of `a`");
    }
    let chosen = "@if(true) const a = 1.0; @else const a = 2.0;";
    assert_accepted(&[&shader(chosen, "a")]);
}

#[test]
fn names_that_nothing_declares_are_refused() {
    for (declarations, value) in [
        ("", "missing"),
        ("", "abs(missing)"),
        ("const a: array<missing, 2> = 1;", "1.0"),
        ("fn unused(a: missing) {}", "1.0"),
        ("struct S { a: missing }", "1.0"),
    ] {
        let reason = "cannot find declaration of `missing`";
        assert_refused(&[&shader(declarations, value)], reason);
    }
}

#[test]
fn calls_are_checked() {
    let declarations = "fn one(a: f32) -> f32 { return a; } struct Two { a: f32, b: f32 } \
        alias Same = Two; alias Again = Same; alias Real = f32; alias Pair = vec2<f32>; \
        const number = 1.0;";
    for (value, reason) in [
        ("one()", "arguments to `one`, expected `1`, got `0`"),
        ("one(1.0, 2.0)", "arguments to `one`, expected `1`, got `2`"),
        ("Two(1.0).a", "arguments to `Two`, expected `2`, got `1`"),
        ("Again(1.0).a", "arguments to `Two`, expected `2`, got `1`"),
        ("number()", "`number` is not callable"),
    ] {
        // Only calls that aren't part of another expression are checked.
        let call = value.trim_end_matches(".a");
        let body = format!("{declarations} fn f() {{ let a = {call}; }}");
        assert_refused(&[&shader(&body, "1.0 + f32(f())")], reason);
    }
    // The call is shown.
    let shown = format!("{declarations} fn f() {{ let a = one(); }}");
    assert_refused(
        &[&shader(&shown, "1.0 + f32(f())")],
        "^^^^^ incorrect number",
    );
    let local = format!("{declarations} fn f() {{ let g = 1.0; let h = g(); }}");
    assert_refused(&[&shader(&local, "1.0 + f32(f())")], "`g` is not callable");

    let valid = "one(1.0) + Two(1.0, 2.0).a + Two().b + Again(1.0, 2.0).a + Real(number) \
        + Pair(1.0, 2.0).x + max(1.0, 2.0) + vec2<f32>(1.0).x";
    let calls: String = valid
        .split(" + ")
        .enumerate()
        .map(|(i, call)| {
            format!(
                "let v{i} = {};",
                call.trim_end_matches(['.', 'a', 'b', 'x',])
            )
        })
        .collect();
    let body = format!("{declarations} fn f() -> f32 {{ {calls} return {valid}; }}");
    assert_accepted(&[&shader(&body, "f()")]);
}
