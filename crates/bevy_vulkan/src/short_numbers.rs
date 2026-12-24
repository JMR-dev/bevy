//! Where a shader keeps 16-bit numbers. Vulkan has a feature for each place,
//! and naga checks only those for buffers.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use naga::back::spv::Capability;
use naga::{AddressSpace, Module, Scalar, ScalarKind, TypeInner};

use crate::adapter::ShaderSupport;

/// Refuses 16-bit integers that go into or out of a shader's entry points,
/// and 16-bit numbers in its immediates, unless `support` allows them there.
/// naga widens only 16-bit floats, and only between stages. It must have
/// validated `module`, so that its types are made only of earlier ones.
pub(crate) fn check_short_numbers(module: &Module, support: &ShaderSupport) -> Result<(), String> {
    if !support.storage_input_output_16 && passes_short_integers(module) {
        return Err(
            "a 16-bit integer shader input or output needs the storageInputOutput16 feature"
                .to_string(),
        );
    }
    let short_immediates = support.spirv.contains(&Capability::StoragePushConstant16);
    if !short_immediates && has_short_immediates(module) {
        return Err(
            "a 16-bit number in a shader's immediates needs the storagePushConstant16 feature"
                .to_string(),
        );
    }
    Ok(())
}

/// Whether `module`'s immediates hold a 16-bit number. naga must have
/// validated it, as for [`check_short_numbers`].
pub(crate) fn has_short_immediates(module: &Module) -> bool {
    let short = types_holding(module, |scalar| scalar.width == 2);
    module
        .global_variables
        .iter()
        .any(|(_, global)| global.space == AddressSpace::Immediate && short[global.ty.index()])
}

/// Whether an entry point takes or returns a 16-bit integer.
fn passes_short_integers(module: &Module) -> bool {
    let short = types_holding(module, |scalar| {
        scalar.width == 2 && matches!(scalar.kind, ScalarKind::Sint | ScalarKind::Uint)
    });
    module.entry_points.iter().any(|entry| {
        let function = &entry.function;
        let arguments = function.arguments.iter().map(|argument| argument.ty);
        let result = function.result.iter().map(|result| result.ty);
        arguments.chain(result).any(|ty| short[ty.index()])
    })
}

/// Whether each type of `module`, by its index, holds a number `wanted` picks.
fn types_holding(module: &Module, wanted: impl Fn(Scalar) -> bool) -> Vec<bool> {
    let mut holding: Vec<bool> = Vec::with_capacity(module.types.len());
    for (_, ty) in module.types.iter() {
        let holds = match ty.inner {
            TypeInner::Struct { ref members, .. } => {
                members.iter().any(|member| holding[member.ty.index()])
            }
            TypeInner::Array { base, .. } => holding[base.index()],
            ref plain => plain.scalar().is_some_and(&wanted),
        };
        holding.push(holds);
    }
    holding
}

#[cfg(test)]
mod tests {
    use ash::vk;
    use bevy_shader::{ShaderCacheError, ValidateShader};
    use bevy_vulkan_rhi::capabilities::feature_set::FeatureSet;
    use bevy_vulkan_rhi::device_request::baseline_features;

    use super::*;
    use crate::shader_translation::{translate_spirv, wgsl_to_spirv, Translated};

    const FRAGMENT_INPUT: &str = "enable wgpu_int16;
        @fragment fn main(@location(0) @interpolate(flat) x: u16) -> @location(0) vec4<f32> {
            return vec4<f32>(f32(x));
        }";
    const VERTEX_OUTPUT: &str = "enable wgpu_int16;
        struct Out {
            @builtin(position) position: vec4<f32>,
            @location(0) @interpolate(flat) x: i16,
        }
        @vertex fn main(@builtin(vertex_index) index: u32) -> Out {
            return Out(vec4<f32>(0.0, 0.0, 0.0, 1.0), i16(index));
        }";
    const VERTEX_ATTRIBUTE: &str = "enable wgpu_int16;
        @vertex fn main(@location(0) x: vec2<i16>) -> @builtin(position) vec4<f32> {
            return vec4<f32>(f32(x.x), f32(x.y), 0.0, 1.0);
        }";

    /// Features for 16-bit numbers in buffers, but nowhere else.
    fn short_buffer_features() -> FeatureSet {
        let mut features = baseline_features();
        features.enable_core(|f| f.shader_int16(true));
        features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.shader_float16(true));
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| {
            f.storage_buffer16_bit_access(true)
                .uniform_and_storage_buffer16_bit_access(true)
        });
        features
    }

    fn short_varying_features() -> FeatureSet {
        let mut features = short_buffer_features();
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.storage_input_output16(true));
        features
    }

    fn translate(source: &str, features: &FeatureSet) -> Result<Translated, ShaderCacheError> {
        let support = ShaderSupport::new(features);
        wgsl_to_spirv(source, &ValidateShader::Enabled, &support)
    }

    fn declares(words: &[u32], capability: Capability) -> bool {
        let instruction = [0x0002_0011, capability as u32];
        words.windows(2).any(|pair| pair == instruction)
    }

    fn assert_refused_for(result: Result<Translated, ShaderCacheError>, feature: &str) {
        match result {
            Err(ShaderCacheError::CreateShaderModule(message)) => {
                assert!(message.contains(feature), "{message:?}");
            }
            other => panic!("expected a refusal naming {feature}, got {other:?}"),
        }
    }

    #[test]
    fn short_integers_pass_between_stages_only_where_enabled() {
        for source in [FRAGMENT_INPUT, VERTEX_OUTPUT, VERTEX_ATTRIBUTE] {
            assert_refused_for(
                translate(source, &short_buffer_features()),
                "storageInputOutput16",
            );
            let translated = translate(source, &short_varying_features()).unwrap();
            assert!(declares(
                &translated.words,
                Capability::StorageInputOutput16
            ));
        }
    }

    #[test]
    fn short_integers_in_buffers_need_no_input_output_feature() {
        let source = "enable wgpu_int16;
            struct Item { a: i16, b: array<u16, 3> }
            @group(0) @binding(0) var<storage, read_write> v: array<Item>;
            @compute @workgroup_size(1) fn main() { v[0].a = v[1].a; }";
        translate(source, &short_buffer_features()).unwrap();
    }

    #[test]
    fn half_floats_are_immediates_only_where_enabled() {
        let plain = "enable f16;
            var<immediate> scale: f16;
            @group(0) @binding(0) var<storage, read_write> v: array<f32>;
            @compute @workgroup_size(1) fn main() { v[0] = f32(scale); }";
        let nested = "enable f16;
            struct Inner { scales: vec2<f16> }
            struct Push { offset: u32, inner: Inner }
            var<immediate> push: Push;
            @group(0) @binding(0) var<storage, read_write> v: array<f32>;
            @compute @workgroup_size(1) fn main() { v[0] = f32(push.inner.scales.x); }";
        let mut enabled = short_buffer_features();
        enabled.enable(|f: vk::PhysicalDeviceVulkan11Features| f.storage_push_constant16(true));
        for source in [plain, nested] {
            assert_refused_for(
                translate(source, &short_buffer_features()),
                "storagePushConstant16",
            );
            let translated = translate(source, &enabled).unwrap();
            assert!(declares(
                &translated.words,
                Capability::StoragePushConstant16
            ));
        }
    }

    #[test]
    fn half_floats_in_buffers_need_no_immediate_feature() {
        let source = "enable f16;
            var<immediate> index: u32;
            @group(0) @binding(0) var<storage, read_write> v: array<f16>;
            @compute @workgroup_size(1) fn main() { v[0] = v[index]; }";
        let translated = translate(source, &short_buffer_features()).unwrap();
        assert!(!declares(
            &translated.words,
            Capability::StoragePushConstant16
        ));
    }

    /// What naga writes for `source`, less the `StorageInputOutput16`
    /// capability, which naga refuses to read.
    fn spirv_without_input_output_capability(source: &str) -> Vec<u8> {
        let support = ShaderSupport::new(&short_varying_features());
        let flags = naga::valid::ValidationFlags::all();
        let module = naga::front::wgsl::parse_str(source).unwrap();
        let info = naga::valid::Validator::new(flags, support.validation)
            .validate(&module)
            .unwrap();
        let options = naga::back::spv::Options {
            use_storage_input_output_16: false,
            ..Default::default()
        };
        let words = naga::back::spv::write_vec(&module, &info, &options, None).unwrap();
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    #[test]
    fn spirv_files_pass_short_integers_only_where_enabled() {
        let bytes = spirv_without_input_output_capability(FRAGMENT_INPUT);
        let read = |features: &FeatureSet| {
            let support = ShaderSupport::new(features);
            translate_spirv(&bytes, &ValidateShader::Enabled, &support)
        };
        assert_refused_for(read(&short_buffer_features()), "storageInputOutput16");
        let translated = read(&short_varying_features()).unwrap();
        assert!(declares(
            &translated.words,
            Capability::StorageInputOutput16
        ));
    }
}
