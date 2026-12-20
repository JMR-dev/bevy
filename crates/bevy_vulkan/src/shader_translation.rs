//! Turns `ShaderCache` output into SPIR-V words, without touching the GPU.

use bevy_shader::{ShaderCacheError, ValidateShader};

/// First word of every SPIR-V module.
pub const SPIRV_MAGIC: u32 = 0x0723_0203;

/// Parses and validates WGSL with naga, then writes SPIR-V 1.3 for Vulkan 1.3.
///
/// [`ValidateShader::Enabled`] adds runtime bounds checks to the generated code.
/// naga's static validation always runs, whatever `validate` says.
pub fn wgsl_to_spirv(
    source: &str,
    validate: &ValidateShader,
) -> Result<Vec<u32>, ShaderCacheError> {
    let module = naga::front::wgsl::parse_str(source)
        .map_err(|error| module_error(error.emit_to_string(source)))?;

    // The spike accepts every capability. A real backend must derive these from
    // the device's enabled features, as wgpu does.
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .map_err(|error| module_error(error.emit_to_string(source)))?;

    let options = spirv_options(validate);
    naga::back::spv::write_vec(&module, &info, &options, None)
        .map_err(|error| module_error(error.to_string()))
}

/// Reinterprets a SPIR-V byte blob as little-endian words and checks its magic number.
pub fn spirv_bytes_to_words(bytes: &[u8]) -> Result<Vec<u32>, ShaderCacheError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(module_error(format!(
            "SPIR-V length {} is not a multiple of 4",
            bytes.len()
        )));
    }
    // The length check above leaves no remainder.
    let (chunks, _remainder) = bytes.as_chunks::<4>();
    let words: Vec<u32> = chunks
        .iter()
        .map(|chunk| u32::from_le_bytes(*chunk))
        .collect();
    if words.first() != Some(&SPIRV_MAGIC) {
        return Err(module_error("SPIR-V magic number is missing".to_string()));
    }
    Ok(words)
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

    fn assert_create_module_error_mentions(result: Result<Vec<u32>, ShaderCacheError>, text: &str) {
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
        let words = wgsl_to_spirv(TRIANGLE, &ValidateShader::Disabled).unwrap();
        assert_eq!(words.first(), Some(&SPIRV_MAGIC));
    }

    #[test]
    fn bounds_checked_wgsl_becomes_spirv() {
        let words = wgsl_to_spirv(TRIANGLE, &ValidateShader::Enabled).unwrap();
        assert_eq!(words.first(), Some(&SPIRV_MAGIC));
    }

    #[test]
    fn parse_error_carries_naga_message() {
        let result = wgsl_to_spirv("fn broken( {", &ValidateShader::Disabled);
        assert_create_module_error_mentions(result, "expected");
    }

    #[test]
    fn validation_error_is_reported() {
        // Parses, but returning a bool from a function declared to return f32 fails validation.
        let source = "fn wrong() -> f32 { return true; }";
        let result = wgsl_to_spirv(source, &ValidateShader::Disabled);
        assert_create_module_error_mentions(result, "wrong");
    }

    #[test]
    fn spirv_bytes_round_trip_to_words() {
        let words = wgsl_to_spirv(TRIANGLE, &ValidateShader::Disabled).unwrap();
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        assert_eq!(spirv_bytes_to_words(&bytes).unwrap(), words);
    }

    #[test]
    fn spirv_bytes_with_partial_word_are_rejected() {
        let mut bytes = SPIRV_MAGIC.to_le_bytes().to_vec();
        bytes.push(0);
        assert_create_module_error_mentions(spirv_bytes_to_words(&bytes), "multiple of 4");
    }

    #[test]
    fn spirv_bytes_without_magic_are_rejected() {
        let bytes = [0_u8; 8];
        assert_create_module_error_mentions(spirv_bytes_to_words(&bytes), "magic");
    }
}
