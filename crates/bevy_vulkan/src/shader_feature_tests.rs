//! Device tests that WGSL becomes SPIR-V using only the features a device
//! enabled, as the validation layer sees it.
//!
//! Ignored by default because CI machines have no GPU. Run them with
//! `cargo test -p bevy_vulkan -- --ignored`.

use ash::vk;
use bevy_shader::{ShaderCacheError, ShaderCacheSource, ValidateShader};
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::device_request::DeviceRequest;
use bevy_vulkan_rhi::instance::{InstanceOptions, InstanceShared};

use crate::shader::{load_module, ShaderContext};

/// Makes a module from `wgsl` on a device opened with `request`, and fails
/// if the validation layer objects to anything.
fn load(wgsl: &str, request: &DeviceRequest) -> Result<(), ShaderCacheError> {
    let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
    assert!(
        instance.validation_enabled(),
        "the validation layer is missing"
    );
    let log = instance.validation_log().clone();
    let device = DeviceShared::new(&instance, request, None).expect("device");
    let source = ShaderCacheSource::Wgsl(wgsl.to_string());
    let context = ShaderContext::new(&device);
    let loaded = load_module(&context, source, &ValidateShader::Enabled).map(drop);
    drop((context, device, instance));
    assert_eq!(log.error_count(), 0, "{:?}", log.recent_error_ids());
    loaded
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn packed_dot_products_load_on_the_baseline() {
    let wgsl = "@group(0) @binding(0) var<storage, read_write> v: array<u32>;
        @compute @workgroup_size(1) fn main() { v[0] = dot4U8Packed(v[1], v[2]); }";
    load(wgsl, &DeviceRequest::default()).unwrap();
}

#[test]
#[ignore = "requires shaderFloat16 and 16-bit storage"]
fn half_float_inputs_load_without_storage_input_output_16() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.shader_float16(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| {
            f.storage_buffer16_bit_access(true)
                .uniform_and_storage_buffer16_bit_access(true)
        });
    let wgsl = "enable f16;
        @fragment fn main(@location(0) x: f16) -> @location(0) vec4<f32> {
            return vec4<f32>(f32(x));
        }";
    load(wgsl, &request).unwrap();
}

/// Asserts that naga refused a shader for want of `capability`.
fn assert_refused(loaded: Result<(), ShaderCacheError>, capability: &str) {
    match loaded {
        Err(ShaderCacheError::CreateShaderModule(message)) => {
            assert!(message.contains(capability), "{message}");
        }
        other => panic!("expected a refusal naming {capability}, got {other:?}"),
    }
}

#[test]
#[ignore = "requires shaderInt16 and 16-bit storage"]
fn short_integers_load_only_with_16_bit_storage() {
    let wgsl = "enable wgpu_int16;
        @group(0) @binding(0) var<storage, read_write> v: array<i16>;
        @compute @workgroup_size(1) fn main() { v[0] = v[1]; }";
    let mut request = DeviceRequest::default();
    request.features.enable_core(|f| f.shader_int16(true));
    assert_refused(load(wgsl, &request), "SHADER_INT16");
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| {
            f.storage_buffer16_bit_access(true)
                .uniform_and_storage_buffer16_bit_access(true)
        });
    load(wgsl, &request).unwrap();
}

#[test]
#[ignore = "requires shaderInt16 and 16-bit storage"]
fn short_integer_inputs_are_refused_without_storage_input_output_16() {
    let wgsl = "enable wgpu_int16;
        @fragment fn main(@location(0) @interpolate(flat) x: u16) -> @location(0) vec4<f32> {
            return vec4<f32>(f32(x));
        }";
    let mut request = DeviceRequest::default();
    request.features.enable_core(|f| f.shader_int16(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| {
            f.storage_buffer16_bit_access(true)
                .uniform_and_storage_buffer16_bit_access(true)
        });
    assert_refused(load(wgsl, &request), "storageInputOutput16");
}

#[test]
#[ignore = "requires shaderFloat16, 16-bit storage and storagePushConstant16"]
fn half_float_immediates_load_only_with_storage_push_constant_16() {
    let wgsl = "enable f16;
        var<immediate> scale: vec2<f16>;
        @group(0) @binding(0) var<storage, read_write> v: array<f32>;
        @compute @workgroup_size(1) fn main() { v[0] = f32(scale.x); }";
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.shader_float16(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| {
            f.storage_buffer16_bit_access(true)
                .uniform_and_storage_buffer16_bit_access(true)
        });
    assert_refused(load(wgsl, &request), "storagePushConstant16");
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.storage_push_constant16(true));
    load(wgsl, &request).unwrap();
}

#[test]
#[ignore = "requires shaderInt64 and 64-bit atomics"]
fn long_workgroup_atomics_load_only_with_shared_atomics() {
    let wgsl = "var<workgroup> v: atomic<u64>;
        @compute @workgroup_size(1) fn main() { atomicAdd(&v, 1lu); }";
    let mut request = DeviceRequest::default();
    request.features.enable_core(|f| f.shader_int64(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.shader_buffer_int64_atomics(true));
    assert_refused(load(wgsl, &request), "SHADER_INT64_ATOMIC");
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.shader_shared_int64_atomics(true));
    load(wgsl, &request).unwrap();
}

#[test]
#[ignore = "requires runtimeDescriptorArray"]
fn unsized_binding_arrays_load_with_bounds_checks() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable_core(|f| f.shader_sampled_image_array_dynamic_indexing(true));
    let wgsl = "enable wgpu_binding_array;
        @group(0) @binding(0) var t: binding_array<texture_2d<f32>>;
        @group(0) @binding(1) var<storage, read_write> v: array<f32>;
        @compute @workgroup_size(1) fn main() {
            v[0] = textureLoad(t[1], vec2<i32>(0, 0), 0).x;
        }";
    assert_refused(load(wgsl, &request), "runtimeDescriptorArray");
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.runtime_descriptor_array(true));
    load(wgsl, &request).unwrap();
}
