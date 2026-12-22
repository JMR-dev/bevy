//! Turns `ShaderCache` output into SPIR-V words, without touching the GPU.

use bevy_shader::{ShaderCacheError, ValidateShader};

/// A shader entry point naga found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryPoint {
    /// The stage it runs in.
    pub stage: naga::ShaderStage,
    /// Its name.
    pub name: String,
}

/// SPIR-V naga wrote, and its entry points.
#[derive(Debug)]
pub struct Translated {
    /// The SPIR-V words.
    pub words: Vec<u32>,
    /// Every entry point, in source order.
    pub entry_points: Vec<EntryPoint>,
}

/// Parses and validates WGSL with naga against `capabilities`, then writes
/// SPIR-V 1.3 for Vulkan 1.3.
///
/// [`ValidateShader::Enabled`] adds runtime bounds checks to the generated code.
/// naga's static validation always runs, whatever `validate` says.
pub fn wgsl_to_spirv(
    source: &str,
    validate: &ValidateShader,
    capabilities: naga::valid::Capabilities,
) -> Result<Translated, ShaderCacheError> {
    let module = naga::front::wgsl::parse_str(source)
        .map_err(|error| module_error(error.emit_to_string(source)))?;
    let info = validator(capabilities)
        .validate(&module)
        .map_err(|error| module_error(error.emit_to_string(source)))?;
    write_spirv(&module, &info, &spirv_options(validate))
}

/// Parses and validates SPIR-V with naga against `capabilities`, then writes
/// it again as [`wgsl_to_spirv`] does, so drivers never see the bytes given.
/// SPIR-V that uses what naga can't express is refused.
pub fn translate_spirv(
    bytes: &[u8],
    validate: &ValidateShader,
    capabilities: naga::valid::Capabilities,
) -> Result<Translated, ShaderCacheError> {
    let parsing = naga::front::spv::Options {
        adjust_coordinate_space: false,
        ..Default::default()
    };
    let module = naga::front::spv::parse_u8_slice(bytes, &parsing)
        .map_err(|error| module_error(format!("can't read the SPIR-V: {error}")))?;
    let info = validator(capabilities)
        .validate(&module)
        .map_err(|error| module_error(format!("invalid SPIR-V: {:?}", error.as_inner())))?;
    let mut options = spirv_options(validate);
    // The file already follows Vulkan's clip space.
    options
        .flags
        .remove(naga::back::spv::WriterFlags::ADJUST_COORDINATE_SPACE);
    write_spirv(&module, &info, &options)
}

fn validator(capabilities: naga::valid::Capabilities) -> naga::valid::Validator {
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities)
}

fn write_spirv(
    module: &naga::Module,
    info: &naga::valid::ModuleInfo,
    options: &naga::back::spv::Options<'_>,
) -> Result<Translated, ShaderCacheError> {
    let words = naga::back::spv::write_vec(module, info, options, None)
        .map_err(|error| module_error(error.to_string()))?;
    let entry_points = module
        .entry_points
        .iter()
        .map(|entry| EntryPoint {
            stage: entry.stage,
            name: entry.name.clone(),
        })
        .collect();
    Ok(Translated {
        words,
        entry_points,
    })
}

/// naga's defaults, which also flip Y so clip space matches WGSL's convention,
/// raised to SPIR-V 1.3 and optionally with runtime bounds checks.
fn spirv_options(validate: &ValidateShader) -> naga::back::spv::Options<'static> {
    let mut options = naga::back::spv::Options {
        lang_version: (1, 3),
        ..Default::default()
    };
    if matches!(validate, ValidateShader::Enabled) {
        let restrict = naga::proc::BoundsCheckPolicy::Restrict;
        options.bounds_check_policies = naga::proc::BoundsCheckPolicies {
            index: restrict,
            buffer: restrict,
            image_load: restrict,
            binding_array: restrict,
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
    use crate::adapter::ALWAYS;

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
        let words = wgsl_to_spirv(TRIANGLE, &ValidateShader::Disabled, ALWAYS)
            .unwrap()
            .words;
        assert_eq!(words.first(), Some(&SPIRV_MAGIC));
    }

    #[test]
    fn bounds_checked_wgsl_becomes_spirv() {
        let words = wgsl_to_spirv(TRIANGLE, &ValidateShader::Enabled, ALWAYS)
            .unwrap()
            .words;
        assert_eq!(words.first(), Some(&SPIRV_MAGIC));
    }

    #[test]
    fn parse_error_carries_naga_message() {
        let result = wgsl_to_spirv("fn broken( {", &ValidateShader::Disabled, ALWAYS);
        assert_create_module_error_mentions(result, "expected");
    }

    #[test]
    fn validation_error_is_reported() {
        // Parses, but returning a bool from a function declared to return f32 fails validation.
        let source = "fn wrong() -> f32 { return true; }";
        let result = wgsl_to_spirv(source, &ValidateShader::Disabled, ALWAYS);
        assert_create_module_error_mentions(result, "wrong");
    }

    fn triangle_spirv() -> Vec<u8> {
        let words = wgsl_to_spirv(TRIANGLE, &ValidateShader::Disabled, ALWAYS)
            .unwrap()
            .words;
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    fn translated_spirv(bytes: &[u8]) -> Result<Translated, ShaderCacheError> {
        translate_spirv(bytes, &ValidateShader::Disabled, ALWAYS)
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

    #[test]
    fn entry_points_are_reported_by_stage() {
        let translated = wgsl_to_spirv(TRIANGLE, &ValidateShader::Disabled, ALWAYS).unwrap();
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
        let missing = wgsl_to_spirv(source, &ValidateShader::Disabled, ALWAYS);
        assert_create_module_error_mentions(missing, "FLOAT64");
        let enabled = ALWAYS | naga::valid::Capabilities::FLOAT64;
        let result = wgsl_to_spirv(source, &ValidateShader::Disabled, enabled);
        assert!(result.is_ok(), "{result:?}");
    }
}
