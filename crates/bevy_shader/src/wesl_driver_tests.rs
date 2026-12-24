//! Tests that modules are put together as wesl does it, and that names they
//! import from each other don't make compiling go on forever.

use wesl::resolver::VirtualResolver;
use wesl::syntax::TranslationUnit;
use wesl::CompileOptions;

use crate::wesl_limits_tests::{assert_accepted, assert_refused, compile, compile_with};
use crate::{wesl_driver, ShaderDefVal};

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

/// The WESL compiler reads their exponents as powers of 16.
#[test]
fn hexadecimal_floats_keep_their_values() {
    let main = format!("import package::shaders::m1::y; const x = 0x1p4 + y; {MAIN}");
    let wgsl = compile(&[&main, "const y = 0x1.8p-1f + 0x0p999;"]).unwrap();
    assert!(wgsl.contains("= 16.0 +"), "{wgsl}");
    assert!(wgsl.contains("= 0.75f + 0.0;"), "{wgsl}");
    let too_large = "const y = 0x1p99999999999;";
    assert_refused(&[&main, too_large], "`0x1p99999999999` is too large");
    assert_refused(&[&main, too_large], "shaders/m1.wesl");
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
    let too_long = format!("const x = 1.0{};", "+1.0".repeat(2_000));
    assert_refused(&[&main, &too_long], "shaders/m1.wesl");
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

/// The new name can be that of something else in the module the import is from.
/// Modules are visited in a random order, which decided whether that mattered.
#[test]
fn renamed_imports_are_not_mistaken_for_what_has_their_new_name() {
    let main = "import package::shaders::m1::scale; import package::shaders::m2::f; \
        @fragment fn main() -> @location(0) f32 { return scale + f(); }";
    let both = "const scale = 2.0; const offset = 3.0;";
    let renamed = "import package::shaders::m1::offset as scale;";
    let renames = format!("{renamed} fn f() -> f32 {{ return scale; }}");
    let one_later = "import package::shaders::m3::g; fn f() -> f32 { return g(); }";
    let renames_later = format!("{renamed} fn g() -> f32 {{ return scale; }}");
    let passes_on = "import package::shaders::m4::offset; const scale = 2.0;";
    let cases: [&[&str]; 3] = [
        &[main, both, &renames],
        &[main, both, one_later, &renames_later],
        &[
            main,
            passes_on,
            one_later,
            &renames_later,
            "const offset = 3.0;",
        ],
    ];
    for sources in cases {
        for _ in 0..20 {
            let wgsl = compile(sources).unwrap();
            for declared in ["= 2.0;", "= 3.0;"] {
                assert!(wgsl.contains(declared), "lacks {declared:?}: {wgsl}");
            }
        }
    }
}

/// The compiler drops blocks outside functions that have no `@if`.
#[test]
fn imports_used_only_in_dropped_blocks_compile() {
    let main = "import package::shaders::m1::y; { const z = y; } const x = 1.0;";
    assert_accepted(&[&format!("{main} {MAIN}"), "const y = 1.0;"]);
}

#[test]
fn names_passed_on_between_libraries_compile() {
    let main = format!("import bevy_a::values::x; {MAIN}");
    let shaders = [
        ("shaders/main.wesl", main.as_str()),
        ("embedded://bevy_a/values.wesl", "import bevy_b::values::x;"),
        ("embedded://bevy_b/values.wesl", "const x = 7.0;"),
    ];
    let wgsl = compile_with(
        &shaders.map(|(path, source)| (path.to_string(), source)),
        &[],
    );
    assert!(wgsl.unwrap().contains("= 7.0;"));
}

#[test]
fn shader_defs_choose_what_compiles() {
    let main = format!("@if(CHOSEN) const x = 1.0; @else const x = 2.0; {MAIN}");
    let shaders = [("shaders/main.wesl".to_string(), main.as_str())];
    for (def, value) in [
        (ShaderDefVal::Bool("CHOSEN".into(), true), "= 1.0;"),
        (ShaderDefVal::Bool("CHOSEN".into(), false), "= 2.0;"),
        (ShaderDefVal::Int("CHOSEN".into(), 3), "= 1.0;"),
        (ShaderDefVal::UInt("CHOSEN".into(), 3), "= 1.0;"),
    ] {
        let wgsl = compile_with(&shaders, &[def]).unwrap();
        assert!(wgsl.contains(value), "{wgsl}");
    }
}

/// The modules use the same names for different things, pass names on, and hold
/// declarations that nothing uses.
#[test]
fn shaders_compile_to_what_wesl_makes_of_them() {
    let modules = [
        "import package::m1::{a, T as U}; import package::m2::again;
         const helper = 1.0; const unused = 2.0;
         fn dead() -> f32 { return package::nowhere::x; }
         const_assert helper < 2.0;
         @fragment fn main() -> @location(0) f32 {
             var u: U;
             return a() + package::m1::b(helper) + again + u.x;
         }",
        "import package::m2::deep; import super::m2::limit;
         struct T { x: f32 }
         const helper = 3.0; const unused = 4.0;
         const_assert limit < 10.0;
         fn a() -> f32 { return helper + deep; }
         fn b(helper: f32) -> f32 { return helper; }",
        "import package::m3::c as again; const deep = 5.0; const limit = 6.0;
         const helper = 7.0;",
        "const c = helper; const helper = 8.0;",
    ];
    assert_same_as_wesl(&modules);
}

/// Names of constants, a type and parameters are used again for variables. Only
/// the constants and the type are renamed when their module is imported.
#[test]
fn local_names_hide_those_of_declarations_as_in_wesl() {
    let hides = "const a = 1.0; const b = 2.0; const c = 3; alias T = vec2<f32>;
        struct S { @align(c) a: T, b: array<T, c> }
        @workgroup_size(c) fn sized() {}
        fn f(a: f32, d: T) -> T {
            let e = array<T, c>(T(a, b), d, T(b));
            let b = a + b;
            { let a = b; let c = a; _ = T(a, f32(c)); }
            _ = f32(c) + a;
            if b > a { let a = c; _ = a; }
            else if f32(c) > a { let c = a; _ = c; }
            else { let b = c; _ = b; }
            switch c { case c, 7: { let c = b; _ = c; } default: { _ = c; } }
            for (var c = c; c < 9; c++) { let a = c; let c = a; _ = c; }
            for (var i = c; i < c; i += c) { let c = i; let i = c; _ = i; }
            while f32(c) < a { let a = c; let c = a; _ = c; }
            loop {
                let a = b;
                let c = c;
                if a > b { break; }
                continuing { let b = a; let a = c; break if f32(a) > b; }
            }
            var c = c;
            c++;
            c += c;
            let T = T(f32(c), a);
            const_assert a < b;
            g(&c, T);
            return T;
        }
        fn g(c: ptr<function, i32>, a: T) { *c = i32(a.x + b) + i32(sized == sized); }";
    let main = "import package::m1::{f, S}; var<private> s: S;
        @fragment fn main() -> @location(0) vec2<f32> { return f(s.a.x, s.b[0]); }";
    assert_same_as_wesl(&[main, hides]);
}

/// Going through all names in scope for each one used takes over 30 seconds for
/// these in a debug build. It ends with the names that are built in.
#[test]
fn many_names_in_scope_compile() {
    let constants: String = (0..15_000).map(|i| format!("const c{i} = 1;")).collect();
    let uses = "_ = f32(1);".repeat(30_000);
    assert_accepted(&[&format!(
        "{constants} @fragment fn main() -> @location(0) f32 {{ {uses} return 1.0; }}"
    )]);
}

/// As above, for imports, with paths that start with one of them.
#[test]
fn many_imports_in_scope_compile() {
    let imports: String = (0..15_000)
        .map(|i| format!("import package::shaders::m1::c{i};"))
        .collect();
    let uses = "_ = module::c0;".repeat(30_000);
    let main = format!(
        "{imports} import package::shaders::m1 as module; \
         @fragment fn main() -> @location(0) f32 {{ {uses} return module::c1; }}"
    );
    assert_accepted(&[&main, "const c0 = 1.0; const c1 = 2.0;"]);
}

/// Checks that `modules`, called `m0`, `m1` and so on, compile to the same as with
/// `wesl::compile`.
fn assert_same_as_wesl(modules: &[&str]) {
    let mut resolver = VirtualResolver::new();
    for (index, &source) in modules.iter().enumerate() {
        let path = format!("package::m{index}").parse().unwrap();
        resolver.add_module(path, source.into());
    }
    let main = "package::m0".parse().unwrap();
    let options = CompileOptions {
        visibility: false,
        ..Default::default()
    };
    let ours = wesl_driver::compile(&main, &options.features, &resolver).unwrap();
    let theirs = wesl::compile(&main, &options, &resolver).unwrap();
    // Modules are in a random order.
    let sorted = |shader: &TranslationUnit| {
        let mut declarations: Vec<_> = shader
            .global_declarations
            .iter()
            .map(ToString::to_string)
            .collect();
        declarations.sort();
        declarations
    };
    assert_eq!(sorted(&ours.syntax), sorted(&theirs.syntax));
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
