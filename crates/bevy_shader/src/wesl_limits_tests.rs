//! Tests that WESL nested too deeply for the compiler is refused before it
//! overflows a stack, and that long ordinary shaders are not.

use bevy_asset::{uuid::Uuid, AssetId};

use crate::wesl_limits::{check_nesting, Stack, Total, STACKS, UNOPTIMIZED_WEB_DIVISOR};
use crate::{Shader, ShaderCache, ShaderCacheError, ShaderCacheSource, ShaderDefVal, ShaderImport};

/// Compiles shaders of these sources, named `shaders/m0`, `shaders/m1` and so
/// on, and returns the WGSL of the first.
pub(crate) fn compile(sources: &[&str]) -> Result<String, ShaderCacheError> {
    let paths = (0..sources.len()).map(|index| format!("shaders/m{index}.wesl"));
    let shaders: Vec<_> = paths.zip(sources.iter().copied()).collect();
    compile_with(&shaders, &[])
}

/// Compiles shaders of these paths and sources, and returns the WGSL of the
/// first with `defs`.
pub(crate) fn compile_with(
    shaders: &[(String, &str)],
    defs: &[ShaderDefVal],
) -> Result<String, ShaderCacheError> {
    let mut cache = ShaderCache::new((), |(), source, _| match source {
        ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
        ShaderCacheSource::SpirV(_) => panic!("expected WGSL"),
    });
    let id = |index: usize| AssetId::Uuid {
        uuid: Uuid::from_u128(index as u128),
    };
    for (index, (path, source)) in shaders.iter().enumerate() {
        cache.set_shader(id(index), Shader::from_wesl(source.to_string(), path));
    }
    cache.get(0, id(0), defs).map(|wgsl| wgsl.to_string())
}

fn fragment(body: &str) -> String {
    format!("@fragment fn main() -> @location(0) f32 {{ var x = 1.0; {body} return x; }}")
}

#[track_caller]
pub(crate) fn assert_refused(sources: &[&str], reason: &str) {
    match compile(sources) {
        Err(ShaderCacheError::ProcessShaderError(message)) => {
            assert!(message.contains(reason), "{message:?} lacks {reason:?}");
        }
        other => panic!("expected {reason:?}, got {other:?}"),
    }
}

#[track_caller]
pub(crate) fn assert_accepted(sources: &[&str]) {
    if let Err(error) = compile(sources) {
        panic!("{error}");
    }
}

#[test]
fn long_operator_chains_are_refused() {
    let chains = [
        ("", "x", "+x"),
        ("-(", "x", ")"),
        ("abs(", "x", ")"),
        ("", "vec2(x)", ".xy"),
        ("", "x", "/* ; */ + x"),
    ];
    for (before, value, after) in chains {
        let chain = |links: usize| {
            let (before, after) = (before.repeat(links), after.repeat(links));
            fragment(&format!("_ = {before}{value}{after};"))
        };
        assert_accepted(&[&chain(500)]);
        assert_refused(&[&chain(20_000)], "chains over 1024 operators");
    }
}

#[test]
fn long_conditions_are_refused() {
    // Each `||` counts as two operators.
    let shader = |flags: usize| {
        let condition = "||A".repeat(flags);
        format!("@if(A{condition}) const c = 1; {}", fragment(""))
    };
    assert_accepted(&[&shader(500)]);
    assert_refused(&[&shader(20_000)], "chains over 1024 operators");
}

#[test]
fn deeply_nested_blocks_are_refused() {
    let shader = |blocks: usize| {
        let (open, close) = ("if x > 0.0 {".repeat(blocks), "}".repeat(blocks));
        fragment(&format!("{open}{close}"))
    };
    assert_accepted(&[&shader(126)]);
    assert_refused(&[&shader(127)], "over 127 blocks nested");
    assert_refused(&[&shader(20_000)], "over 127 blocks nested");
}

/// The compiler goes through what each loop holds twice.
#[test]
fn deeply_nested_loops_are_refused() {
    for (open, close) in [
        ("loop {", "}"),
        ("loop { if x > 0.0 {", "} }"),
        ("loop { continuing { loop {", "} } }"),
        ("\u{2028}loop {", "}"),
    ] {
        let shader =
            |levels: usize| fragment(&format!("{}{}", open.repeat(levels), close.repeat(levels)));
        assert_accepted(&[&shader(6)]);
        assert_refused(&[&shader(40)], "over 12 loops nested");
    }
    let in_a_row = "loop { break; }".repeat(1_000);
    assert_accepted(&[&fragment(&in_a_row)]);
}

/// In a debug build the lexer recurses for each character beyond ASCII.
#[test]
fn long_names_and_blanks_beyond_ascii_are_refused() {
    let name = |length: usize| format!("const {} = 1; {}", "éa".repeat(length), fragment(""));
    let blanks = |length: usize| format!("{}{}", " \u{2028}".repeat(length), fragment(""));
    let comment = |length: usize| format!("/* {} */ {}", "é ".repeat(length), fragment(""));
    assert_accepted(&[&name(4_000)]);
    assert_accepted(&[&blanks(4_000)]);
    assert_accepted(&[&comment(100_000)]);
    assert_refused(&[&name(100_000)], "over 4096 characters beyond ASCII");
    assert_refused(&[&blanks(100_000)], "over 4096 characters beyond ASCII");
}

/// The compiler follows declarations that use each other by recursion.
#[test]
fn too_many_declarations_are_refused() {
    let aliases = |count: usize| -> String {
        (0..count)
            .rev()
            .map(|i| format!("alias a{}=a{i};", i + 1))
            .collect()
    };
    let shader = format!("{} alias a0=f32; {}", aliases(20_000), fragment(""));
    assert_refused(&[&shader], "over 16384 declarations");
}

/// Each template list around the name of a declaration takes more stack.
#[test]
fn declarations_using_each_other_in_templates_are_refused() {
    let shader = |count: usize| {
        let aliases: String = (0..count)
            .rev()
            .map(|i| format!("alias a{}=array<array<array<array<a{i}>>>>;", i + 1))
            .collect();
        format!("{aliases} alias a0=f32; {}", fragment(""))
    };
    assert_accepted(&[&shader(100)]);
    assert_refused(&[&shader(6_000)], "over 16384 declarations");
}

/// Each `<` makes the compiler search for the end of a template list, and
/// repeat all searches that start inside it.
#[test]
fn template_lists_that_take_long_to_find_are_refused() {
    let lists = [
        ("array<", "f32", ">"),
        ("x<", "x", ""),
        ("x<x,", "x", ""),
        ("x<(", "x", ")"),
        ("x<x<x>>=1,", "1", ">"),
    ];
    for (before, value, after) in lists {
        let shader = |levels: usize| {
            let (before, after) = (before.repeat(levels), after.repeat(levels));
            fragment(&format!("_ = vec4({before}{value}{after});"))
        };
        assert_accepted(&[&shader(10)]);
        assert_refused(&[&shader(30)], REREAD);
        assert_refused(&[&shader(200)], REREAD);
    }
}

const REREAD: &str = "to find template lists";

#[test]
fn everything_read_to_find_template_lists_counts() {
    let nested = |after: &str| fragment(&format!("_ = {}x;{after}", "x<".repeat(10)));
    let comment = format!("/*{}*/", " ".repeat(10_000));
    assert_accepted(&[&nested("")]);
    assert_refused(&[&nested(&comment)], REREAD);
    assert_refused(&[&nested(&"\u{2028}".repeat(4_000))], REREAD);
    assert_refused(&[&nested(&comment.replace("*/", ""))], REREAD);

    // So do many lists, and those of other modules.
    let many = |lists: usize| format!("_ = {}x;", "x<".repeat(10)).repeat(lists);
    assert_refused(&[&fragment(&many(1_000))], REREAD);
    let module = |name: &str| format!("fn {name}(x: f32) -> f32 {{ {} return x; }}", many(15));
    let imports = "import package::shaders::m1::a; import package::shaders::m2::b;";
    let main = |body: &str| format!("{imports} {}", fragment(body));
    assert_accepted(&[&main("x = a(x);"), &module("a"), &module("b")]);
    assert_refused(&[&main("x = a(b(x));"), &module("a"), &module("b")], REREAD);
}

#[test]
fn long_conditions_with_comparisons_compile() {
    let condition = "&& x < 1.0 && x <= 2.0 ".repeat(100);
    assert_accepted(&[&fragment(&format!("if x < 0.0 {condition} {{ x = 1.0; }}"))]);
}

#[test]
fn declarations_in_conditional_blocks_count() {
    // The compiler ignores the module, so `fn::a` is the flag `a`.
    for condition in ["true", "!fn::a", "!struct::a"] {
        let shader = |count: usize| {
            let constants: String = (0..count).map(|i| format!("const c{i} = 1;")).collect();
            format!("@if({condition}) {{ {constants} }} {}", fragment(""))
        };
        assert_accepted(&[&shader(100)]);
        assert_refused(&[&shader(17_000)], "over 16384 declarations");
    }
}

#[test]
fn declarations_of_imported_modules_count() {
    let constants = |module: usize| -> String {
        (0..9_000)
            .map(|i| format!("const m{module}_{i} = 1.0;"))
            .collect()
    };
    let imports = "import package::shaders::m1::m1_0; import package::shaders::m2::m2_0;";
    let root = format!("{imports} {}", fragment("x = m1_0 + m2_0;"));
    assert_refused(
        &[&root, &constants(1), &constants(2)],
        "over 16384 declarations",
    );
}

/// A module is also parsed when it is loaded, to find its imports.
#[test]
fn imports_of_a_refused_shader_are_not_read() {
    let import = "import package::shaders::colors::red;";
    let shader = |links: usize| {
        let body = fragment(&format!("_ = x{};", "+x".repeat(links)));
        Shader::from_wesl(format!("{import} {body}"), "shaders/root.wesl")
    };
    let colors = ShaderImport::AssetPath("/shaders/colors".to_string());
    assert!(shader(500).imports.contains(&colors));
    assert!(shader(20_000).imports.is_empty());
}

/// More stack than there are addresses, so that no thread can have it.
pub(crate) const TOO_LARGE: Stack = Stack {
    bytes: usize::MAX / 4,
    divisor: 1,
};

/// The stacks to try when there is only room for the smaller one.
pub(crate) const ONLY_SMALLER: &[Stack] = &[TOO_LARGE, STACKS[1]];

#[test]
fn imports_are_not_lost_when_no_thread_can_start() {
    let source = format!("import package::shaders::colors::red; {}", fragment(""));
    let mut shader = Shader::with_unread_imports(source, "shaders/root.wesl");
    assert!(shader.read_imports(&[TOO_LARGE]).is_err());
    // A smaller stack does, if the shader doesn't need more.
    shader.read_imports(ONLY_SMALLER).unwrap();
    let colors = ShaderImport::AssetPath("/shaders/colors".to_string());
    assert!(shader.imports.contains(&colors));

    let nested = fragment(&format!("_ = x{};", "+x".repeat(500)));
    let mut shader = Shader::with_unread_imports(nested, "shaders/root.wesl");
    assert!(shader.read_imports(ONLY_SMALLER).is_err());
    shader.read_imports(STACKS).unwrap();
}

#[test]
fn chains_of_each_operator_are_refused() {
    for operator in [
        "+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "==", "!=", "<=", ">=", "&&", "||",
    ] {
        let chain = format!("{operator} x ").repeat(20_000);
        assert_refused(
            &[&fragment(&format!("_ = x {chain};"))],
            "chains over 1024 operators",
        );
    }
}

#[test]
fn chains_in_nested_brackets_add_up() {
    let more = "+x".repeat(500);
    for (open, close) in [
        ("(", format!("{more})")),
        ("max(", format!("{more}, 1.0)")),
        ("max(1.0, ", format!("{more})")),
        ("x[", format!("{more}]")),
    ] {
        let nested = format!("{}x{}", open.repeat(60), close.repeat(60));
        assert_refused(
            &[&fragment(&format!("_ = {nested};"))],
            "chains over 1024 operators",
        );
    }
}

#[test]
fn chains_of_brackets_and_signs_are_refused() {
    for (open, close) in [("x[", "]"), ("(", ")"), ("!", ""), ("~", ""), ("-", " ")] {
        let chain = format!("{}x{}", open.repeat(20_000), close.repeat(20_000));
        assert_refused(
            &[&fragment(&format!("_ = {chain};"))],
            "chains over 1024 operators",
        );
    }
}

/// Neither `<<` nor `<=` can start a template list.
#[test]
fn many_shifts_and_comparisons_compile() {
    for item in ["1u << 2u, ", "x <= 2.0, "] {
        let list = item.repeat(40);
        assert_accepted(&[&fragment(&format!("_ = array({list});"))]);
    }
}

/// The comments hold a `;`, which would end the chain.
#[test]
fn chains_after_each_kind_of_line_end_are_refused() {
    for end in [
        "\n", "\u{b}", "\u{c}", "\r", "\u{85}", "\u{2028}", "\u{2029}",
    ] {
        let chain = format!("+ // ;{end} x ").repeat(20_000);
        assert_refused(
            &[&fragment(&format!("_ = x {chain};"))],
            "chains over 1024 operators",
        );
    }
}

#[test]
fn declarations_in_blocks_after_functions_count() {
    let constants: String = (0..17_000).map(|i| format!("const c{i} = 1;")).collect();
    for before in ["fn f() {}", "struct S { a: f32 }"] {
        let shader = format!("{before} @if(true) {{ {constants} }} {}", fragment(""));
        assert_refused(&[&shader], "over 16384 declarations");
    }
}

#[test]
fn limits_are_where_they_say() {
    // The `=` counts, too.
    let operators = |links: usize| fragment(&format!("_ = x{};", "+x".repeat(links)));
    assert_accepted(&[&operators(1_023)]);
    assert_refused(&[&operators(1_024)], "chains over 1024 operators");

    let loops = |levels: usize| {
        let (open, close) = ("\u{200e}loop {".repeat(levels), "}".repeat(levels));
        fragment(&format!("{open}{close}"))
    };
    assert_accepted(&[&loops(12)]);
    assert_refused(&[&loops(13)], "over 12 loops nested");

    let name = |length: usize| format!("const {} = 1; {}", "é".repeat(length), fragment(""));
    assert_accepted(&[&name(4_096)]);
    assert_refused(&[&name(4_097)], "over 4096 characters beyond ASCII");

    // Each of these counts as four declarations. `main` and `b` are two more.
    let lists = |more: &str| {
        let lists: String = (0..4_095)
            .map(|i| format!("alias a{i}=vec2<f32>;"))
            .collect();
        format!("{lists} const b=1; {more} {}", fragment(""))
    };
    assert_accepted(&[&lists("const c=1; const d=1;")]);
    assert_refused(
        &[&lists("const c=1; const d=1; const e=1;")],
        "over 16384 declarations",
    );
}

/// Parsing some of these panics if they aren't rewritten.
#[test]
fn imports_beside_hexadecimal_floats_are_read() {
    let source = |number: &str| {
        let shader = format!("import package::shaders::colors::red; const x = {number};");
        Shader::from_wesl(shader, "shaders/root.wesl")
    };
    assert!(!source("0x0p999").imports.is_empty());
    // Compiling this one reports why it is refused.
    assert!(source("0x1p99999999999").imports.is_empty());
}

#[test]
fn reading_imports_is_tried_until_a_thread_starts() {
    let source = format!("import package::shaders::colors::red; {}", fragment(""));
    let mut shader = Shader::with_unread_imports(source, "shaders/root.wesl");
    let mut tried = 0;
    let read = shader.read_imports_with_retries(|| {
        tried += 1;
        if tried < 3 {
            &[TOO_LARGE]
        } else {
            STACKS
        }
    });
    assert!(read.is_ok());
    assert_eq!(tried, 3);
    assert!(!shader.imports.is_empty());

    let mut tried = 0;
    let read = shader.read_imports_with_retries(|| {
        tried += 1;
        &[TOO_LARGE]
    });
    assert!(read.is_err());
    assert_eq!(tried, 4);
}

#[test]
fn deeply_nested_imports_are_refused() {
    let shader = |levels: usize| {
        let (open, close) = ("a::{".repeat(levels), "}".repeat(levels));
        format!("import {open}b{close}; {}", fragment(""))
    };
    assert_accepted(&[&shader(100)]);
    assert_refused(&[&shader(20_000)], "over 127 blocks nested");
}

/// An unoptimized web build overflows at 55 of these blocks, 297 of these
/// conditions, 762 operators, and 1,130 characters beyond ASCII. Tests don't run
/// on the web, so this only keeps the limits below half of that.
#[test]
fn unoptimized_web_builds_have_room_for_what_is_allowed() {
    let refused =
        |shader: String| check_nesting(&shader, Total::default(), UNOPTIMIZED_WEB_DIVISOR).is_err();
    let blocks = |levels: usize| {
        let (open, close) = ("if x > 0.0 {".repeat(levels), "}".repeat(levels));
        fragment(&format!("{open}{close}"))
    };
    let condition = |flags: usize| format!("@if(A{}) const c = 1;", "||A".repeat(flags));
    let operators = |links: usize| fragment(&format!("_ = x{};", "+x".repeat(links)));
    let name = |length: usize| format!("const {} = 1;", "é".repeat(length));
    assert!(refused(blocks(27)));
    assert!(refused(condition(148)));
    assert!(refused(operators(381)));
    assert!(refused(name(565)));
    // Ordinary shaders need far less than this.
    assert!(!refused(blocks(12)));
    assert!(!refused(operators(100)));
}
