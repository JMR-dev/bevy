//! Turns `ShaderCache` output into SPIR-V words, without touching the GPU.

use core::any::Any;
use std::thread;

use bevy_shader::{nesting::blank_comments, ShaderCacheError, ValidateShader};
use naga::back::spv::Capability;

use crate::adapter::ShaderSupport;
use crate::constant_values::check_constants;
use crate::shader_interface::EntryInterface;
use crate::shader_limits::{check_chains, check_size, Stack, STACKS};
use crate::shader_nesting::check_nesting;
use crate::short_numbers::{check_short_numbers, has_short_immediates};
use crate::spirv_lists::check_lists;
use crate::type_sizes::has_members_past_their_struct;

/// A shader entry point naga found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryPoint {
    /// The stage it runs in.
    pub stage: naga::ShaderStage,
    /// Its name.
    pub name: String,
    /// What it needs from the rest of its pipeline.
    pub interface: EntryInterface,
}

/// SPIR-V naga wrote, and its entry points.
#[derive(Debug)]
pub struct Translated {
    /// The SPIR-V words.
    pub words: Vec<u32>,
    /// Every entry point, in source order.
    pub entry_points: Vec<EntryPoint>,
}

/// Parses and validates WGSL with naga, then writes SPIR-V 1.3 for Vulkan
/// 1.3, using only what `support` allows.
///
/// [`ValidateShader::Enabled`] adds runtime bounds checks to the generated code,
/// except for indices into a `binding_array`, which are never checked.
/// naga's static validation always runs, whatever `validate` says.
///
/// A shader is refused if it is over 1 MiB, or nested so deeply that naga or a
/// driver could overflow its stack. So is one that makes naga panic, except in
/// builds that abort on panic. If the system can't provide the usual stack of
/// 768 MiB, a shader over 256 KiB gives
/// [`ShaderCacheError::CompilerUnavailable`], and so does every shader if there
/// is no room for one of 192 MiB either.
///
/// # Memory use
///
/// naga writes out each value of a constant it evaluates, and a line of WGSL can
/// stand for billions. So a shader is refused if its constants stand for over two
/// million values, counting each use of one. An array's zero, as in
/// `array<f32, SIZE>()`, counts with all elements, and `SIZE` must be a whole
/// number made of others with operators, `u32` or `i32`. At the limit, naga takes
/// a few hundred megabytes. There may be other ways to make it use a lot, so it is
/// still best not to translate WGSL from anyone you don't trust.
pub fn wgsl_to_spirv(
    source: &str,
    validate: &ValidateShader,
    support: &ShaderSupport,
) -> Result<Translated, ShaderCacheError> {
    wgsl_to_spirv_on(STACKS, source, validate, support)
}

/// [`wgsl_to_spirv`], on one of `stacks`.
pub(crate) fn wgsl_to_spirv_on(
    stacks: &[Stack],
    source: &str,
    validate: &ValidateShader,
    support: &ShaderSupport,
) -> Result<Translated, ShaderCacheError> {
    check_size(source.len(), 1).map_err(module_error)?;
    let code = blank_comments(source);
    check_chains(&code, 1).map_err(module_error)?;
    check_constants(&code).map_err(module_error)?;
    on_own_stack(stacks, |divisor| {
        check_size(source.len(), divisor).map_err(needs_larger_stack)?;
        check_chains(&code, divisor).map_err(needs_larger_stack)?;
        rewrite_wgsl(source, &code, validate, support)
    })
}

/// [`wgsl_to_spirv`], on the current stack. `code` is `source` without comments.
fn rewrite_wgsl(
    source: &str,
    code: &str,
    validate: &ValidateShader,
    support: &ShaderSupport,
) -> Result<Translated, ShaderCacheError> {
    let module = naga::front::wgsl::parse_str(code)
        .map_err(|error| module_error(error.emit_to_string(source)))?;
    check_nesting(&module).map_err(module_error)?;
    let info = validator(support)
        .validate(&module)
        .map_err(|error| module_error(error.emit_to_string(source)))?;
    write_spirv(&module, &info, &spirv_options(validate, support), support)
}

/// Parses and validates SPIR-V with naga, then writes it again as
/// [`wgsl_to_spirv`] does, using only what `support` allows, so drivers never
/// see the bytes given. SPIR-V that uses what naga can't express is refused,
/// and so is loading texels from an array of textures, which it can't read.
///
/// Files over 1 MiB, deeply nested ones, and malformed ones that make naga
/// panic are refused as there, too.
///
/// # Memory use and time
///
/// naga writes out each element of an array that one is inserted into, and lists
/// every constant and variable again for every function. A file is refused if that
/// makes over two million values, which take naga a few hundred megabytes. As with
/// [`wgsl_to_spirv`], there may be other ways, so it is still best not to
/// translate files from anyone you don't trust.
///
/// Only the file's size limits the time. naga follows an access chain again for
/// each atomic load of it, so a file with a long chain and thousands of loads
/// can take seconds, or over a minute in a debug build.
pub fn translate_spirv(
    bytes: &[u8],
    validate: &ValidateShader,
    support: &ShaderSupport,
) -> Result<Translated, ShaderCacheError> {
    translate_spirv_on(STACKS, bytes, validate, support)
}

/// [`translate_spirv`], on one of `stacks`.
pub(crate) fn translate_spirv_on(
    stacks: &[Stack],
    bytes: &[u8],
    validate: &ValidateShader,
    support: &ShaderSupport,
) -> Result<Translated, ShaderCacheError> {
    check_size(bytes.len(), 1).map_err(module_error)?;
    check_lists(bytes).map_err(module_error)?;
    on_own_stack(stacks, |divisor| {
        check_size(bytes.len(), divisor).map_err(needs_larger_stack)?;
        rewrite_spirv(bytes, validate, support)
    })
}

/// Runs a translation on a thread with the first of `stacks` that one can start
/// with, and gives it that stack's divisor. Turns a panic into an error.
fn on_own_stack(
    stacks: &[Stack],
    translate: impl Fn(usize) -> Result<Translated, ShaderCacheError> + Sync,
) -> Result<Translated, ShaderCacheError> {
    let mut reason = "there is no stack to try".to_string();
    for stack in stacks {
        let result = thread::scope(|scope| {
            let translation = thread::Builder::new()
                .name("shader translation".to_string())
                .stack_size(stack.bytes)
                .spawn_scoped(scope, || translate(stack.divisor))?;
            Ok::<_, std::io::Error>(translation.join().unwrap_or_else(|panic| {
                let message = panic_message(panic.as_ref());
                Err(module_error(format!(
                    "naga panicked on the shader: {message}"
                )))
            }))
        });
        match result {
            Ok(translated) => return translated,
            Err(error) => reason = error.to_string(),
        }
    }
    Err(ShaderCacheError::CompilerUnavailable(reason))
}

/// The error for a shader that only the largest stack has room for, when there
/// was only a smaller one.
fn needs_larger_stack(reason: String) -> ShaderCacheError {
    ShaderCacheError::CompilerUnavailable(format!(
        "it needs a larger stack than there is room for: {reason}"
    ))
}

/// What a panic said, if it said it in words.
fn panic_message(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("no message")
}

/// [`translate_spirv`], on the current stack.
fn rewrite_spirv(
    bytes: &[u8],
    validate: &ValidateShader,
    support: &ShaderSupport,
) -> Result<Translated, ShaderCacheError> {
    let parsing = naga::front::spv::Options {
        adjust_coordinate_space: false,
        ..Default::default()
    };
    let module = naga::front::spv::parse_u8_slice(bytes, &parsing)
        .map_err(|error| module_error(format!("can't read the SPIR-V: {error}")))?;
    check_nesting(&module).map_err(module_error)?;
    let info = validator(support)
        .validate(&module)
        .map_err(|error| module_error(format!("invalid SPIR-V: {:?}", error.as_inner())))?;
    let mut options = spirv_options(validate, support);
    // The file already follows Vulkan's clip space.
    options
        .flags
        .remove(naga::back::spv::WriterFlags::ADJUST_COORDINATE_SPACE);
    write_spirv(&module, &info, &options, support)
}

fn validator(support: &ShaderSupport) -> naga::valid::Validator {
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), support.validation)
}

fn write_spirv(
    module: &naga::Module,
    info: &naga::valid::ModuleInfo,
    options: &naga::back::spv::Options<'_>,
    support: &ShaderSupport,
) -> Result<Translated, ShaderCacheError> {
    // naga would declare the Linkage capability, which Vulkan doesn't have.
    if module.entry_points.is_empty() {
        return Err(module_error("the shader has no entry points".to_string()));
    }
    // naga's own sizes are wrong for these, unless it was built to check for
    // overflow and refused them.
    if has_members_past_their_struct(module) {
        return Err(module_error("a struct's offsets overflow".to_string()));
    }
    check_short_numbers(module, support).map_err(module_error)?;
    let unsized_arrays = has_unsized_binding_array(module);
    if unsized_arrays && !support.spirv.contains(&Capability::RuntimeDescriptorArray) {
        return Err(module_error(
            "an unsized binding_array needs the runtimeDescriptorArray feature".to_string(),
        ));
    }
    let mut words = naga::back::spv::write_vec(module, info, options, None)
        .map_err(|error| module_error(error.to_string()))?;
    if unsized_arrays {
        declare_runtime_descriptor_arrays(&mut words);
    }
    if has_short_immediates(module) {
        // naga leaves this out, but declares the extension it comes from.
        declare_capability(&mut words, Capability::StoragePushConstant16);
    }
    let entry_points = module
        .entry_points
        .iter()
        .enumerate()
        .map(|(index, entry)| EntryPoint {
            stage: entry.stage,
            name: entry.name.clone(),
            interface: EntryInterface::of(module, info, index),
        })
        .collect();
    Ok(Translated {
        words,
        entry_points,
    })
}

/// Whether `module` has a `binding_array` that names no size.
fn has_unsized_binding_array(module: &naga::Module) -> bool {
    module.global_variables.iter().any(|(_, global)| {
        matches!(
            module.types[global.ty].inner,
            naga::TypeInner::BindingArray {
                size: naga::ArraySize::Dynamic,
                ..
            }
        )
    })
}

/// Adds the capability and extension unsized binding arrays need to naga's
/// SPIR-V. naga leaves them out, since it expects sizes from the layout, which
/// isn't known when a shader is translated here.
fn declare_runtime_descriptor_arrays(words: &mut Vec<u32>) {
    const OP_EXTENSION: u32 = (8 << 16) | 10;
    const EXTENSION: &[u8; 28] = b"SPV_EXT_descriptor_indexing\0";

    let end = declare_capability(words, Capability::RuntimeDescriptorArray);
    let (name, _) = EXTENSION.as_chunks::<4>();
    let name = name.iter().map(|chunk| u32::from_le_bytes(*chunk));
    // Extensions come right after the capabilities.
    words.splice(end..end, core::iter::once(OP_EXTENSION).chain(name));
}

/// Adds `capability` after those naga's SPIR-V already declares, and returns
/// where they all end.
fn declare_capability(words: &mut Vec<u32>, capability: Capability) -> usize {
    const HEADER_WORDS: usize = 5;
    // An instruction's first word is its length in words, then its opcode.
    const OP_CAPABILITY: u32 = (2 << 16) | 17;

    let (instructions, _) = words[HEADER_WORDS..].as_chunks::<2>();
    let capabilities = instructions
        .iter()
        .take_while(|instruction| instruction[0] == OP_CAPABILITY)
        .count();
    let end = HEADER_WORDS + 2 * capabilities;
    words.splice(end..end, [OP_CAPABILITY, capability as u32]);
    end + 2
}

/// naga's defaults, which also flip Y so clip space matches WGSL's convention,
/// raised to SPIR-V 1.3, limited to what the device allows, and optionally
/// with runtime bounds checks.
fn spirv_options(
    validate: &ValidateShader,
    support: &ShaderSupport,
) -> naga::back::spv::Options<'static> {
    let mut options = naga::back::spv::Options {
        lang_version: (1, 3),
        capabilities: Some(support.spirv.clone()),
        use_storage_input_output_16: support.storage_input_output_16,
        ..Default::default()
    };
    // WGSL has no point size, and Vulkan needs one to draw points.
    options.flags |= naga::back::spv::WriterFlags::FORCE_POINT_SIZE;
    if matches!(validate, ValidateShader::Enabled) {
        let restrict = naga::proc::BoundsCheckPolicy::Restrict;
        options.bounds_check_policies = naga::proc::BoundsCheckPolicies {
            index: restrict,
            buffer: restrict,
            image_load: restrict,
            // naga would need the array's size, which only the layout has.
            binding_array: naga::proc::BoundsCheckPolicy::Unchecked,
        };
    }
    options
}

fn module_error(message: String) -> ShaderCacheError {
    ShaderCacheError::CreateShaderModule(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ash::vk;
    use bevy_vulkan_rhi::capabilities::feature_set::FeatureSet;
    use bevy_vulkan_rhi::device_request::baseline_features;

    /// First word of every SPIR-V module.
    const SPIRV_MAGIC: u32 = 0x0723_0203;

    const TRIANGLE: &str = r#"
        @vertex
        fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
            let x = f32(i32(index) - 1);
            return vec4<f32>(x, 0.0, 0.0, 1.0);
        }

        @fragment
        fn fragment() -> @location(0) vec4<f32> {
            return vec4<f32>(1.0, 0.0, 0.0, 1.0);
        }
    "#;

    fn baseline() -> ShaderSupport {
        ShaderSupport::new(&baseline_features())
    }

    /// Whether the SPIR-V in `words` has `OpCapability capability`.
    fn declares(words: &[u32], capability: Capability) -> bool {
        let instruction = [0x0002_0011, capability as u32];
        words.windows(2).any(|pair| pair == instruction)
    }

    fn assert_create_module_error_mentions<T: core::fmt::Debug>(
        result: Result<T, ShaderCacheError>,
        text: &str,
    ) {
        match result {
            Err(ShaderCacheError::CreateShaderModule(message)) => {
                assert!(
                    message.contains(text),
                    "{message:?} should mention {text:?}"
                );
            }
            other => panic!("expected CreateShaderModule error, got {other:?}"),
        }
    }

    #[test]
    fn valid_wgsl_becomes_spirv() {
        let words = wgsl_to_spirv(TRIANGLE, &ValidateShader::Disabled, &baseline())
            .unwrap()
            .words;
        assert_eq!(words.first(), Some(&SPIRV_MAGIC));
    }

    #[test]
    fn bounds_checked_wgsl_becomes_spirv() {
        let words = wgsl_to_spirv(TRIANGLE, &ValidateShader::Enabled, &baseline())
            .unwrap()
            .words;
        assert_eq!(words.first(), Some(&SPIRV_MAGIC));
    }

    #[test]
    fn parse_error_carries_naga_message() {
        let result = wgsl_to_spirv("fn broken( {", &ValidateShader::Disabled, &baseline());
        assert_create_module_error_mentions(result, "expected");
    }

    #[test]
    fn a_shader_without_entry_points_is_refused() {
        for source in ["", "fn double(x: f32) -> f32 { return 2.0 * x; }"] {
            let result = wgsl_to_spirv(source, &ValidateShader::Disabled, &baseline());
            assert_create_module_error_mentions(result, "no entry points");
        }
    }

    #[test]
    fn validation_error_is_reported() {
        // Parses, but returning a bool from a function declared to return f32 fails validation.
        let source = "fn wrong() -> f32 { return true; }";
        let result = wgsl_to_spirv(source, &ValidateShader::Disabled, &baseline());
        assert_create_module_error_mentions(result, "wrong");
    }

    fn spirv_bytes(source: &str, support: &ShaderSupport) -> Vec<u8> {
        let words = wgsl_to_spirv(source, &ValidateShader::Disabled, support)
            .unwrap()
            .words;
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    fn triangle_spirv() -> Vec<u8> {
        spirv_bytes(TRIANGLE, &baseline())
    }

    #[test]
    fn spirv_files_declare_unsized_arrays_only_where_enabled() {
        let source = "enable wgpu_binding_array;
            @group(0) @binding(0) var t: binding_array<texture_2d<f32>>;
            @group(0) @binding(1) var s: sampler;
            @fragment fn main() -> @location(0) vec4<f32> {
                return textureSample(t[1], s, vec2<f32>(0.5, 0.5));
            }";
        let mut features = baseline_features();
        features.enable_core(|f| f.shader_sampled_image_array_dynamic_indexing(true));
        let without = ShaderSupport::new(&features);
        features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.runtime_descriptor_array(true));
        let with = ShaderSupport::new(&features);
        let bytes = spirv_bytes(source, &with);
        let translated = translate_spirv(&bytes, &ValidateShader::Disabled, &with).unwrap();
        assert!(declares(
            &translated.words,
            Capability::RuntimeDescriptorArray
        ));
        let refused = translate_spirv(&bytes, &ValidateShader::Disabled, &without);
        assert_create_module_error_mentions(refused, "runtimeDescriptorArray");
    }

    fn translated_spirv(bytes: &[u8]) -> Result<Translated, ShaderCacheError> {
        translate_spirv(bytes, &ValidateShader::Disabled, &baseline())
    }

    #[test]
    fn spirv_files_keep_their_entry_points() {
        let translated = translated_spirv(&triangle_spirv()).unwrap();
        assert_eq!(translated.words.first(), Some(&SPIRV_MAGIC));
        let names: Vec<_> = translated
            .entry_points
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["vertex", "fragment"]);
    }

    #[test]
    fn spirv_with_nonsense_after_its_header_is_refused() {
        let mut bytes = triangle_spirv();
        bytes.truncate(20);
        bytes.extend_from_slice(&[0xff; 64]);
        assert_create_module_error_mentions(translated_spirv(&bytes), "instruction");
    }

    #[test]
    fn spirv_cut_short_is_refused() {
        let mut bytes = triangle_spirv();
        bytes.truncate(bytes.len() - 8);
        assert_create_module_error_mentions(translated_spirv(&bytes), "SPIR-V");
    }

    #[test]
    fn spirv_bytes_with_partial_word_are_rejected() {
        let mut bytes = triangle_spirv();
        bytes.push(0);
        assert_create_module_error_mentions(translated_spirv(&bytes), "SPIR-V");
    }

    #[test]
    fn spirv_bytes_without_magic_are_rejected() {
        assert_create_module_error_mentions(translated_spirv(&[0; 20]), "SPIR-V");
    }

    /// Where the instruction with `opcode` starts in `words`.
    fn find_instruction(words: &[u32], opcode: u32) -> usize {
        let mut at = 5;
        while words[at] & 0xffff != opcode {
            at += (words[at] >> 16) as usize;
        }
        at
    }

    #[test]
    fn spirv_that_makes_naga_panic_is_refused() {
        const OP_SWITCH: u32 = 251;
        let source = "@group(0) @binding(0) var<storage, read_write> v: u32;
            @compute @workgroup_size(1) fn main() {
                switch v { case 1u: { v = 2u; } default: { v = 3u; } }
            }";
        let translated = wgsl_to_spirv(source, &ValidateShader::Disabled, &baseline());
        let mut words = translated.unwrap().words;
        let undefined = words[3];
        let switch = find_instruction(&words, OP_SWITCH);
        words[switch + 1] = undefined;
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        assert_create_module_error_mentions(translated_spirv(&bytes), "naga panicked");
    }

    /// A struct that ends past 2^32 is refused by a panic where naga checks
    /// for overflow, and by this crate where it doesn't.
    #[test]
    fn spirv_offsets_past_32_bits_are_refused() {
        const OP_MEMBER_DECORATE: u32 = 72;
        const OFFSET: u32 = 35;
        let source = "struct Push { value: vec4<f32> }
            var<immediate> push: Push;
            var<workgroup> kept: vec4<f32>;
            @compute @workgroup_size(1) fn main() { kept = push.value; }";
        let translated = wgsl_to_spirv(source, &ValidateShader::Disabled, &baseline());
        let mut words = translated.unwrap().words;
        let decoration = find_instruction(&words, OP_MEMBER_DECORATE);
        assert_eq!(words[decoration + 3], OFFSET);
        words[decoration + 4] = 0_u32.wrapping_sub(16);
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        assert_create_module_error_mentions(translated_spirv(&bytes), "overflow");
    }

    #[test]
    fn wgsl_that_makes_naga_panic_is_refused() {
        let source = "enable wgpu_binding_array;
            struct Item { x: u32 }
            fn pick(items: binding_array<Item, 4>, i: u32) -> u32 { return items[i].x; }
            @compute @workgroup_size(1) fn main() {}";
        let result = wgsl_to_spirv(source, &ValidateShader::Enabled, &baseline());
        assert_create_module_error_mentions(result, "naga panicked");
    }

    #[test]
    fn a_thread_that_cannot_start_is_not_blamed_on_the_shader() {
        let translate = |stacks: &[Stack], source: &str| {
            wgsl_to_spirv_on(stacks, source, &ValidateShader::Enabled, &baseline())
        };
        // More address space than any 64-bit system gives a process.
        let too_large = Stack {
            bytes: isize::MAX as usize / 2,
            divisor: 1,
        };
        assert!(matches!(
            translate(&[too_large], TRIANGLE),
            Err(ShaderCacheError::CompilerUnavailable(_))
        ));

        // A smaller stack does, if the shader doesn't need more.
        let stacks = [too_large, STACKS[1]];
        translate(&stacks, TRIANGLE).unwrap();
        let padding = " ".repeat(crate::shader_limits::MAX_SOURCE_BYTES / 2);
        let long = format!("{TRIANGLE}{padding}");
        translate(STACKS, &long).unwrap();
        assert!(matches!(
            translate(&stacks, &long),
            Err(ShaderCacheError::CompilerUnavailable(_))
        ));
    }

    #[test]
    fn entry_points_are_reported_by_stage() {
        let translated = wgsl_to_spirv(TRIANGLE, &ValidateShader::Disabled, &baseline()).unwrap();
        let found: Vec<_> = translated
            .entry_points
            .iter()
            .map(|entry| (entry.stage, entry.name.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (naga::ShaderStage::Vertex, "vertex"),
                (naga::ShaderStage::Fragment, "fragment")
            ]
        );
    }

    #[test]
    fn capabilities_the_device_lacks_fail_validation() {
        let source =
            "enable wgpu_f64; @compute @workgroup_size(1) fn main() { var x: f64 = 1.0lf; }";
        let missing = wgsl_to_spirv(source, &ValidateShader::Disabled, &baseline());
        assert_create_module_error_mentions(missing, "FLOAT64");
        let mut features = FeatureSet::default();
        features.enable_core(|f| f.shader_float64(true));
        let enabled = ShaderSupport::new(&features);
        let result = wgsl_to_spirv(source, &ValidateShader::Disabled, &enabled);
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn packed_dot_products_use_the_instruction_only_where_enabled() {
        let source = "@group(0) @binding(0) var<storage, read_write> v: array<u32>;
            @compute @workgroup_size(1) fn main() { v[0] = dot4U8Packed(v[1], v[2]); }";
        let mut features = baseline_features();
        for enabled in [false, true] {
            features.enable(|f: vk::PhysicalDeviceVulkan13Features| {
                f.shader_integer_dot_product(enabled)
            });
            let support = ShaderSupport::new(&features);
            let translated = wgsl_to_spirv(source, &ValidateShader::Enabled, &support);
            assert_eq!(
                declares(&translated.unwrap().words, Capability::DotProduct),
                enabled
            );
        }
    }

    #[test]
    fn half_float_inputs_are_16_bit_only_where_enabled() {
        let source = "enable f16;
            @fragment fn main(@location(0) x: f16) -> @location(0) vec4<f32> {
                return vec4<f32>(f32(x));
            }";
        let mut features = baseline_features();
        features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.shader_float16(true));
        for enabled in [false, true] {
            features.enable(|f: vk::PhysicalDeviceVulkan11Features| {
                f.storage_buffer16_bit_access(true)
                    .uniform_and_storage_buffer16_bit_access(true)
                    .storage_input_output16(enabled)
            });
            let support = ShaderSupport::new(&features);
            let translated = wgsl_to_spirv(source, &ValidateShader::Enabled, &support);
            assert_eq!(
                declares(&translated.unwrap().words, Capability::StorageInputOutput16),
                enabled
            );
        }
    }
}
