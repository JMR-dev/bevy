//! Tests that shaders too deeply nested for naga or a driver are refused
//! before either overflows a stack, and that long ordinary ones are not.

use bevy_shader::{nesting::blank_comments, ShaderCacheError, ValidateShader};
use bevy_vulkan_rhi::device_request::baseline_features;

use crate::adapter::ShaderSupport;
use crate::shader_limits::{Stack, MAX_SOURCE_BYTES, STACKS};
use crate::shader_translation::{translate_spirv, translate_spirv_on, wgsl_to_spirv, Translated};

const NESTED_BLOCKS: &str = "over 255 blocks nested";

fn translate(source: &str) -> Result<Translated, ShaderCacheError> {
    let support = ShaderSupport::new(&baseline_features());
    wgsl_to_spirv(source, &ValidateShader::Enabled, &support)
}

fn compute(body: &str) -> String {
    format!("@compute @workgroup_size(1) fn main() {{ var x = 1u; var b = true; {body} }}")
}

#[track_caller]
fn assert_refused(result: Result<Translated, ShaderCacheError>, reason: &str) {
    match result {
        Err(ShaderCacheError::CreateShaderModule(message)) => {
            assert!(message.contains(reason), "{message:?} lacks {reason:?}");
        }
        other => panic!("expected {reason:?}, got {other:?}"),
    }
}

#[track_caller]
fn assert_accepted(source: &str) {
    if let Err(error) = translate(source) {
        panic!("{error}");
    }
}

/// Without a limit, each of these takes naga a few hundred megabytes, and a bit
/// more text takes all there is.
#[test]
fn constants_that_stand_for_many_values_are_refused() {
    const REASON: &str = "constants stand for over";
    let entry = compute("");
    let converted = |levels: usize| {
        let constants = crate::constant_values_tests::nested(128, levels);
        format!("{constants} var<private> v = a{levels}; {entry}")
    };
    assert_accepted(&converted(2));
    assert_refused(translate(&converted(3)), REASON);
    let zeros = |count: u32| format!("fn f() {{ _ = all(array<bool, {count}>()); }} {entry}");
    assert_refused(translate(&zeros(3_000_000)), REASON);
}

/// Without a limit, this file of a few hundred bytes takes naga gigabytes.
#[test]
fn spirv_that_inserts_into_a_large_array_is_refused() {
    const REASON: &str = "naga would list over";
    let with_array_of = |size: u32| {
        let source = format!(
            "var<private> values: array<u32, {size}>;
             @compute @workgroup_size(1) fn main() {{ let all = values; values = all; }}"
        );
        let mut words = translate(&source).unwrap().words;
        insert_into_loaded(&mut words);
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        let support = ShaderSupport::new(&baseline_features());
        translate_spirv(&bytes, &ValidateShader::Enabled, &support)
    };
    with_array_of(100).unwrap();
    assert_refused(with_array_of(3_000_000), REASON);
}

/// Adds an `OpCompositeInsert` after the first `OpLoad`, which puts a constant in
/// the first element of what is loaded.
fn insert_into_loaded(words: &mut Vec<u32>) {
    const LOAD: u32 = 61;
    const CONSTANT: u32 = 43;
    const COMPOSITE_INSERT: u32 = 6 << 16 | 82;
    let find = |words: &[u32], opcode: u32| {
        let mut at = 5;
        while words[at] & 0xffff != opcode {
            at += (words[at] >> 16) as usize;
        }
        at
    };
    let constant = words[find(words, CONSTANT) + 2];
    let load = find(words, LOAD);
    let (array, loaded) = (words[load + 1], words[load + 2]);
    let result = words[3];
    words[3] += 1;
    let end = load + (words[load] >> 16) as usize;
    let insert = [COMPOSITE_INSERT, array, result, constant, loaded, 0];
    words.splice(end..end, insert);
}

#[test]
fn long_operator_chains_are_refused() {
    const REASON: &str = "a statement chains over 1024 operators";
    let element = "+ array<u32, 2>(1, 2)[0]";
    let chains = [
        ("~", "x", ""),
        ("!", "b", ""),
        ("", "x", "+ x"),
        ("", "b", "&& b"),
        ("", "vec2(x)", ".xy"),
        ("", "x", element),
        ("", "max(x", element),
        ("", "x", "+ min(x, 1)"),
        ("", "x", "/* ; */ + x"),
        ("", "x", "+ // ;\u{2028} x"),
    ];
    for (before, value, after) in chains {
        let close = if value.starts_with("max") { ", 1)" } else { "" };
        let chain = |links: usize| {
            let (before, after) = (before.repeat(links), after.repeat(links));
            compute(&format!("_ = {before}{value}{after}{close};"))
        };
        assert_accepted(&chain(100));
        assert_refused(translate(&chain(5000)), REASON);
    }
    assert_accepted(&compute(&format!("_ = {}x;", "~".repeat(1000))));
}

#[test]
fn long_else_if_chains_are_refused() {
    let chain = |links: usize| compute(&format!("if b {{}} {}", "else if b {}".repeat(links)));
    assert_accepted(&chain(200));
    assert_refused(translate(&chain(4000)), NESTED_BLOCKS);
    assert_refused(translate(&chain(5000)), "over 4096 else branches");
}

/// Drivers inline functions, so blocks nest through calls.
#[test]
fn blocks_nested_through_calls_are_refused() {
    let shader = |functions: usize| {
        let link = |i: usize| format!("fn f{}(b: bool) {{ if b {{ f{i}(b); }} }}", i + 1);
        let chain: String = (0..functions).map(link).collect();
        let call = compute(&format!("f{functions}(b);"));
        format!("fn f0(b: bool) {{}} {chain} {call}")
    };
    assert_accepted(&shader(100));
    assert_refused(translate(&shader(200)), NESTED_BLOCKS);
}

/// Drivers recurse through branches in a row, and nest what follows an exit.
#[test]
fn too_many_branches_are_refused() {
    let row = |calls: usize| {
        let branches = "if b { return; }".repeat(100);
        let called = format!("fn f(b: bool) {{ {branches} }}");
        format!("{called} {}", compute(&"f(b);".repeat(calls)))
    };
    assert_accepted(&row(81));
    assert_refused(translate(&row(82)), "over 16384 blocks and calls");

    let exits = |count: usize| {
        let returns = "if b { return; }".repeat(count);
        let jumps = "if b { break; } if !b { continue; }".repeat(count);
        let called = format!("fn f(b: bool) {{ loop {{ {jumps} }} }}");
        format!("{called} {}", compute(&format!("{returns} f(b);")))
    };
    assert_accepted(&exits(50));
    assert_refused(translate(&exits(400)), "over 1024 early returns and jumps");
}

/// Each function here doubles what a driver inlines.
#[test]
fn calls_that_multiply_are_refused() {
    let shader = |functions: usize| {
        let link = |i: usize| format!("fn f{}() {{ f{i}(); f{i}(); }}", i + 1);
        let chain: String = (0..functions).map(link).collect();
        format!(
            "fn f0() {{}} {chain} {}",
            compute(&format!("f{functions}();"))
        )
    };
    assert_accepted(&shader(12));
    for functions in [14, 100] {
        assert_refused(translate(&shader(functions)), "over 16384 blocks and calls");
    }
}

#[test]
fn deeply_nested_types_are_refused() {
    let shader = |structs: usize| {
        let link = |i: usize| format!("struct S{} {{ inner: S{i} }}", i + 1);
        let chain: String = (0..structs).map(link).collect();
        let main = compute(&format!("var s: S{structs};"));
        format!("struct S0 {{ value: u32 }} {chain} {main}")
    };
    assert_accepted(&shader(200));
    assert_refused(translate(&shader(300)), "over 255 types nested");
}

#[test]
fn long_lists_and_shaders_are_accepted() {
    let table = "vec2<f32>(-0.5, 1.0 / 3.0),".repeat(2000);
    let members: String = (0..500)
        .map(|i| format!("m{i}: array<vec4<f32>, 4>,"))
        .collect();
    let branches = "if b { x += 1 << 2; } else { x = max(x, 3); }".repeat(200);
    let body = format!("var table = array<vec2<f32>, 2000>({table}); {branches}");
    assert_accepted(&format!("struct Large {{ {members} }} {}", compute(&body)));
}

#[test]
fn comments_are_blanked_where_naga_ends_them() {
    let cases = [
        ("a // b\nc", "a     \nc"),
        ("a // é\u{2028}c", "a      \u{2028}c"),
        ("a /* /* b */ */ c", "a               c"),
        ("a /*/ b */ c / d", "a          c / d"),
        (r#""//\"/*" // b"#, r#""//\"/*"     "#),
        ("a /* b", "a /* b"),
        (r#"a "b // c"#, r#"a "b // c"#),
    ];
    for (source, code) in cases {
        assert_eq!(blank_comments(source), code);
    }
}

/// naga reports errors by position, so blanked comments must not move them.
#[test]
fn errors_after_comments_name_the_right_line() {
    let source = "// é\n/* two\nlines */ fn broken() -> f32 { return true; }";
    assert_refused(translate(source), "wgsl:3:");
}

#[test]
fn shaders_past_the_size_limit_are_refused() {
    let limit = format!("the limit is {MAX_SOURCE_BYTES}");
    let source = compute("");
    let padding = " ".repeat(MAX_SOURCE_BYTES - source.len());
    assert_accepted(&format!("{source}{padding}"));
    assert_refused(translate(&format!("{source}{padding} ")), &limit);
    let support = ShaderSupport::new(&baseline_features());
    let bytes = vec![0; MAX_SOURCE_BYTES + 4];
    let result = translate_spirv(&bytes, &ValidateShader::Enabled, &support);
    assert_refused(result, &limit);
}

/// Appends one SPIR-V instruction.
fn push(words: &mut Vec<u32>, opcode: u32, operands: &[u32]) {
    words.push((u32::try_from(operands.len()).unwrap() + 1) << 16 | opcode);
    words.extend_from_slice(operands);
}

/// A compute shader with `count` loops, each in a switch in the one before,
/// in as few bytes as naga reads.
fn nested_spirv(count: u32) -> Vec<u8> {
    let mut words = vec![0x0723_0203, 0x0001_0300, 0, count + 20, 0];
    push(&mut words, 17, &[1]); // OpCapability Shader
    push(&mut words, 14, &[0, 1]); // OpMemoryModel Logical GLSL450
    push(&mut words, 15, &[5, 5, u32::from_le_bytes(*b"main"), 0]); // OpEntryPoint
    push(&mut words, 16, &[5, 17, 1, 1, 1]); // OpExecutionMode LocalSize
    push(&mut words, 19, &[1]); // OpTypeVoid
    push(&mut words, 33, &[2, 1]); // OpTypeFunction
    push(&mut words, 21, &[6, 32, 0]); // OpTypeInt
    push(&mut words, 43, &[6, 7, 0]); // OpConstant
    push(&mut words, 54, &[1, 5, 0, 2]); // OpFunction
    let last = 10 + count;
    for level in 10..last {
        push(&mut words, 248, &[level]); // OpLabel
        push(&mut words, 246, &[last, last, 0]); // OpLoopMerge
        push(&mut words, 251, &[7, level + 1]); // OpSwitch
    }
    push(&mut words, 248, &[last]);
    push(&mut words, 253, &[]); // OpReturn
    push(&mut words, 56, &[]); // OpFunctionEnd
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

#[test]
fn deeply_nested_spirv_is_refused() {
    let support = ShaderSupport::new(&baseline_features());
    let bytes = nested_spirv(29_000);
    let result = translate_spirv(&bytes, &ValidateShader::Enabled, &support);
    assert_refused(result, NESTED_BLOCKS);
}

/// The start of a compute shader whose ids are below `bound`. `u32` is `%20`,
/// and `%7` is the constant 1.
fn atomic_spirv_start(bound: u32) -> Vec<u32> {
    let mut words = vec![0x0723_0203, 0x0001_0300, 0, bound, 0];
    push(&mut words, 17, &[1]); // OpCapability Shader
    push(&mut words, 14, &[0, 1]); // OpMemoryModel Logical GLSL450
    push(&mut words, 15, &[5, 5, u32::from_le_bytes(*b"main"), 0]); // OpEntryPoint
    push(&mut words, 16, &[5, 17, 1, 1, 1]); // OpExecutionMode LocalSize
    push(&mut words, 19, &[1]); // OpTypeVoid
    push(&mut words, 33, &[2, 1]); // OpTypeFunction
    push(&mut words, 21, &[20, 32, 0]); // OpTypeInt
    push(&mut words, 43, &[20, 7, 1]); // OpConstant
    words
}

/// Appends an atomic load from `pointer`, the end of the shader, and returns
/// its bytes.
fn atomic_spirv_end(mut words: Vec<u32>, pointer: u32) -> Vec<u8> {
    push(&mut words, 227, &[20, 9, pointer, 7, 7]); // OpAtomicLoad
    push(&mut words, 253, &[]); // OpReturn
    push(&mut words, 56, &[]); // OpFunctionEnd
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// A compute shader with an atomic load from a variable that nests `count`
/// arrays, in as few bytes as naga reads.
fn nested_spirv_types(count: u32) -> Vec<u8> {
    let last = 20 + count;
    let mut words = atomic_spirv_start(last + 10);
    for level in 20..last {
        push(&mut words, 29, &[level + 1, level]); // OpTypeRuntimeArray
    }
    let (pointer, variable) = (last + 1, last + 2);
    push(&mut words, 32, &[pointer, 12, last]); // OpTypePointer StorageBuffer
    push(&mut words, 59, &[pointer, variable, 12]); // OpVariable
    push(&mut words, 54, &[1, 5, 0, 2]); // OpFunction
    push(&mut words, 248, &[8]); // OpLabel
    atomic_spirv_end(words, variable)
}

/// naga rebuilds a type that is used atomically by recursion, before this
/// crate can see how deep it nests.
#[test]
fn deeply_nested_spirv_types_are_refused() {
    let support = ShaderSupport::new(&baseline_features());
    let bytes = nested_spirv_types(10_000);
    let result = translate_spirv(&bytes, &ValidateShader::Enabled, &support);
    assert_refused(result, "over 255 types nested");
}

/// A compute shader of `size` bytes with an atomic load through one long access
/// chain, which takes 4 bytes a step.
fn longest_access_chain(size: usize) -> Vec<u8> {
    // An instruction has at most 65,535 words, and 4 of these aren't steps.
    const MOST_STEPS: usize = 0xffff - 4;
    let mut words = atomic_spirv_start(100);
    push(&mut words, 29, &[30, 20]); // OpTypeRuntimeArray
    push(&mut words, 29, &[31, 30]);
    // naga lets a second %30 replace the first, so the arrays never end.
    push(&mut words, 29, &[30, 31]);
    push(&mut words, 32, &[40, 12, 31]); // OpTypePointer StorageBuffer
    push(&mut words, 59, &[40, 41, 12]); // OpVariable
    push(&mut words, 54, &[1, 5, 0, 2]); // OpFunction
    push(&mut words, 248, &[8]); // OpLabel
    let end = atomic_spirv_end(Vec::new(), 0).len();
    let mut pointer = 41;
    while let Some(steps) = steps_left(&words, size - end) {
        let mut operands = vec![40, pointer + 1, pointer];
        operands.resize(3 + steps.min(MOST_STEPS), 7);
        push(&mut words, 65, &operands); // OpAccessChain
        pointer += 1;
    }
    atomic_spirv_end(words, pointer)
}

/// How many steps an access chain after `words` can have, if any, for both to
/// take `size` bytes.
fn steps_left(words: &[u32], size: usize) -> Option<usize> {
    let left = size / 4 - words.len();
    left.checked_sub(4).filter(|steps| *steps > 0)
}

/// naga follows the chain by recursion while it reads the file. No file nests
/// anything deeper, so this is what each stack must hold, twice over.
#[test]
fn the_longest_access_chain_fits_the_stack() {
    let support = ShaderSupport::new(&baseline_features());
    for stack in STACKS {
        let half = Stack {
            bytes: stack.bytes / 2,
            ..*stack
        };
        let bytes = longest_access_chain(MAX_SOURCE_BYTES / stack.divisor);
        assert_eq!(bytes.len(), MAX_SOURCE_BYTES / stack.divisor);
        let result = translate_spirv_on(&[half], &bytes, &ValidateShader::Enabled, &support);
        assert_refused(result, "only work for arrays");
    }
}
