//! Headless GPU smoke test: instance, device, shader module and pipeline, with no window.
//!
//! Ignored by default because CI machines have no GPU. Run it with
//! `cargo test -p bevy_vulkan -- --ignored`.

use ash::vk;
use bevy_shader::{ShaderCacheSource, ValidateShader};

use crate::pipeline::TrianglePipeline;
use crate::shader::{load_module, ShaderContext};
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::device_request::DeviceRequest;
use bevy_vulkan_rhi::instance::{InstanceOptions, InstanceShared};

const TRIANGLE_WGSL: &str = r#"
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

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn builds_a_pipeline_headless() {
    let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
    let log = instance.validation_log().clone();
    let device = DeviceShared::new(&instance, &DeviceRequest::default(), None).expect("device");
    let source = ShaderCacheSource::Wgsl(TRIANGLE_WGSL.to_string());
    let module = load_module(
        &ShaderContext::new(&device),
        source,
        &ValidateShader::Disabled,
    )
    .expect("shader module");
    let pipeline = TrianglePipeline::new(&device, module.module.raw(), vk::Format::B8G8R8A8_SRGB)
        .expect("pipeline");

    drop((pipeline, module, device, instance));
    assert_eq!(log.error_count(), 0, "{:?}", log.recent_error_ids());
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn loads_a_spirv_file() {
    let vertex = include_bytes!("../../bevy_vulkan_rhi/src/test_shaders/triangle.vert.spv");
    let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
    let log = instance.validation_log().clone();
    let device = DeviceShared::new(&instance, &DeviceRequest::default(), None).expect("device");
    let module = load_module(
        &ShaderContext::new(&device),
        ShaderCacheSource::SpirV(vertex),
        &ValidateShader::Disabled,
    )
    .expect("shader module");
    let entry = module.entry_point(naga::ShaderStage::Vertex, None);
    assert_eq!(entry.unwrap().name.as_c_str(), c"main");

    drop((module, device, instance));
    assert_eq!(log.error_count(), 0, "{:?}", log.recent_error_ids());
}
