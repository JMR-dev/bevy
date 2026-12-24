//! Tests that bindings are compared with all that Bevy's layouts say of them.

use core::num::NonZeroU64;

use bevy_material::descriptor::BindGroupLayoutDescriptor;
use naga::ShaderStage;
use wgpu_types::{
    BindGroupLayoutEntry, BindingType, BufferBindingType, SamplerBindingType, ShaderStages,
    StorageTextureAccess, TextureFormat, TextureSampleType, TextureViewDimension,
};

use crate::binding_check::check_bindings;
use crate::interface_check::InterfaceError;
use crate::interface_check_tests::interface;

/// What is wrong with a binding that a compute shader declares and uses like
/// this, if the layout has `ty` for it.
fn problem(declared: &str, used: &str, ty: BindingType) -> Option<&'static str> {
    let source = format!(
        "@group(0) @binding(0) var{declared};
        @group(1) @binding(0) var nearest: sampler;
        @compute @workgroup_size(1) fn main() {{ {used} }}"
    );
    let entry = BindGroupLayoutEntry {
        binding: 0,
        visibility: ShaderStages::COMPUTE,
        ty,
        count: None,
    };
    let layout = BindGroupLayoutDescriptor::new("group", &[entry]);
    let shader = interface(&source, ShaderStage::Compute);
    match check_bindings(ShaderStage::Compute, &shader, &[layout]) {
        Ok(()) => None,
        Err(InterfaceError::Resource {
            group: 0,
            binding: 0,
            problem,
            ..
        }) => Some(problem),
        Err(other) => panic!("{other}"),
    }
}

fn buffer(ty: BufferBindingType, smallest: u64) -> BindingType {
    BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: NonZeroU64::new(smallest),
    }
}

#[test]
fn buffers_are_large_enough_and_written_only_if_allowed() {
    let uniform = BufferBindingType::Uniform;
    let [read, write] = [true, false].map(|read_only| BufferBindingType::Storage { read_only });
    let too_large = Some("is larger than the layout's smallest size");
    let read_only = Some("is read-only in the layout");
    let vector = "<uniform> v: vec4<f32>";
    let read_array = "<storage, read> v: array<vec2<f32>>";
    let written = "<storage, read_write> v: array<u32, 3>";
    for (declared, used, ty, expected) in [
        (vector, "_ = v;", buffer(uniform, 16), None),
        (vector, "_ = v;", buffer(uniform, 64), None),
        (vector, "_ = v;", buffer(uniform, 12), too_large),
        // Without a size, wgpu checks what is bound.
        (vector, "_ = v;", buffer(uniform, 0), None),
        (read_array, "_ = v[0];", buffer(read, 8), None),
        (read_array, "_ = v[0];", buffer(read, 4), too_large),
        (read_array, "_ = v[0];", buffer(write, 8), None),
        (written, "v[0] = 1;", buffer(write, 12), None),
        (written, "v[0] = 1;", buffer(read, 12), read_only),
    ] {
        assert_eq!(problem(declared, used, ty), expected, "{declared} {ty:?}");
    }
}

#[test]
fn samplers_compare_in_both_or_neither() {
    let differs = Some("compares in only one of the shader and the layout");
    let filtering = BindingType::Sampler(SamplerBindingType::Filtering);
    let nearest = BindingType::Sampler(SamplerBindingType::NonFiltering);
    let comparing = BindingType::Sampler(SamplerBindingType::Comparison);
    for (declared, ty, expected) in [
        (" s: sampler", filtering, None),
        (" s: sampler", nearest, None),
        (" s: sampler", comparing, differs),
        (" s: sampler_comparison", comparing, None),
        (" s: sampler_comparison", filtering, differs),
    ] {
        assert_eq!(
            problem(declared, "_ = s;", ty),
            expected,
            "{declared} {ty:?}"
        );
    }
}

#[test]
fn textures_have_the_layouts_dimension_and_samples() {
    use TextureSampleType as Sample;
    use TextureViewDimension as View;
    let dimension = Some("has another dimension in the layout");
    let samples = Some("holds other samples in the layout");
    let float = Sample::Float { filterable: true };
    for (declared, sample_type, view_dimension, multisampled, expected) in [
        ("texture_2d<f32>", float, View::D2, false, None),
        ("texture_2d<f32>", float, View::D2Array, false, dimension),
        ("texture_2d_array<f32>", float, View::D2Array, false, None),
        ("texture_cube<f32>", float, View::Cube, false, None),
        ("texture_cube<f32>", float, View::D2, false, dimension),
        (
            "texture_cube_array<f32>",
            float,
            View::CubeArray,
            false,
            None,
        ),
        ("texture_3d<f32>", float, View::D3, false, None),
        ("texture_1d<f32>", float, View::D1, false, None),
        ("texture_2d<u32>", Sample::Uint, View::D2, false, None),
        ("texture_2d<u32>", float, View::D2, false, samples),
        ("texture_2d<i32>", Sample::Uint, View::D2, false, samples),
        ("texture_depth_2d", Sample::Depth, View::D2, false, None),
        ("texture_depth_2d", float, View::D2, false, samples),
        ("texture_multisampled_2d<f32>", float, View::D2, true, None),
        (
            "texture_multisampled_2d<f32>",
            float,
            View::D2,
            false,
            samples,
        ),
        ("texture_2d<f32>", float, View::D2, true, samples),
    ] {
        let ty = BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled,
        };
        let declared = format!(" t: {declared}");
        let found = problem(&declared, "_ = textureDimensions(t);", ty);
        assert_eq!(found, expected, "{declared} {ty:?}");
    }
}

#[test]
fn storage_textures_have_the_layouts_format_and_access() {
    use StorageTextureAccess as Access;
    use TextureFormat as Format;
    let format = Some("has another format in the layout");
    let access = Some("is accessed in a way the layout doesn't allow");
    let dimension = Some("has another dimension in the layout");
    let (flat, layered) = (TextureViewDimension::D2, TextureViewDimension::D2Array);
    for (declared, access_allowed, layout, view_dimension, expected) in [
        (
            "r32uint, write",
            Access::WriteOnly,
            Format::R32Uint,
            flat,
            None,
        ),
        (
            "r32uint, write",
            Access::ReadWrite,
            Format::R32Uint,
            flat,
            None,
        ),
        (
            "r32uint, read",
            Access::ReadOnly,
            Format::R32Uint,
            flat,
            None,
        ),
        (
            "r32uint, read",
            Access::WriteOnly,
            Format::R32Uint,
            flat,
            access,
        ),
        (
            "r32uint, write",
            Access::ReadOnly,
            Format::R32Uint,
            flat,
            access,
        ),
        (
            "r32uint, read_write",
            Access::ReadOnly,
            Format::R32Uint,
            flat,
            access,
        ),
        (
            "r32uint, write",
            Access::WriteOnly,
            Format::R32Float,
            flat,
            format,
        ),
        (
            "rgba8unorm, write",
            Access::WriteOnly,
            Format::Rgba8Unorm,
            flat,
            None,
        ),
        (
            "rgba8unorm, write",
            Access::WriteOnly,
            Format::Bgra8Unorm,
            flat,
            format,
        ),
        (
            "r32uint, write",
            Access::WriteOnly,
            Format::R32Uint,
            layered,
            dimension,
        ),
    ] {
        let ty = BindingType::StorageTexture {
            access: access_allowed,
            format: layout,
            view_dimension,
        };
        let declared = format!(" t: texture_storage_2d<{declared}>");
        let found = problem(&declared, "_ = textureDimensions(t);", ty);
        assert_eq!(found, expected, "{declared} {ty:?}");
    }
}
