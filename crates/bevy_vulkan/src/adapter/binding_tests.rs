//! Unit tests for bind group layout and sampler conversions.

use core::num::NonZeroU32;

use ash::vk;
use bevy_vulkan_rhi::sampler::BorderColor;
use wgpu_types as wgt;

use super::binding::{sampler_desc, set_layout_desc, shader_stages};
use super::AdapterError;
use bevy_vulkan_rhi::descriptor::SetBacking;

fn entry(
    binding: u32,
    visibility: wgt::ShaderStages,
    ty: wgt::BindingType,
) -> wgt::BindGroupLayoutEntry {
    wgt::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
}

fn buffer(ty: wgt::BufferBindingType, has_dynamic_offset: bool) -> wgt::BindingType {
    wgt::BindingType::Buffer {
        ty,
        has_dynamic_offset,
        min_binding_size: None,
    }
}

#[test]
fn binding_types_map_to_descriptor_types() {
    let storage = wgt::BufferBindingType::Storage { read_only: true };
    let texture = wgt::BindingType::Texture {
        sample_type: wgt::TextureSampleType::Float { filterable: true },
        view_dimension: wgt::TextureViewDimension::D2,
        multisampled: false,
    };
    let storage_texture = wgt::BindingType::StorageTexture {
        access: wgt::StorageTextureAccess::WriteOnly,
        format: wgt::TextureFormat::Rgba8Unorm,
        view_dimension: wgt::TextureViewDimension::D2,
    };
    let cases = [
        (
            buffer(wgt::BufferBindingType::Uniform, false),
            vk::DescriptorType::UNIFORM_BUFFER,
        ),
        (
            buffer(wgt::BufferBindingType::Uniform, true),
            vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC,
        ),
        (buffer(storage, false), vk::DescriptorType::STORAGE_BUFFER),
        (
            buffer(storage, true),
            vk::DescriptorType::STORAGE_BUFFER_DYNAMIC,
        ),
        (
            wgt::BindingType::Sampler(wgt::SamplerBindingType::Filtering),
            vk::DescriptorType::SAMPLER,
        ),
        (texture, vk::DescriptorType::SAMPLED_IMAGE),
        (storage_texture, vk::DescriptorType::STORAGE_IMAGE),
    ];
    for (binding, (ty, expected)) in (0..).zip(cases) {
        let desc =
            set_layout_desc(&[entry(binding, wgt::ShaderStages::FRAGMENT, ty)], false).unwrap();
        assert_eq!(desc.bindings[0].kind, expected, "{ty:?}");
        assert_eq!(
            desc.bindings[0].binding, binding,
            "binding numbers pass through"
        );
        assert_eq!(desc.backing, SetBacking::Pool);
    }
}

#[test]
fn arrays_keep_their_count_and_can_be_partially_bound() {
    let mut array = entry(
        3,
        wgt::ShaderStages::COMPUTE,
        buffer(wgt::BufferBindingType::Uniform, false),
    );
    array.count = NonZeroU32::new(8);
    let desc = set_layout_desc(&[array], true).unwrap();
    assert_eq!(desc.bindings[0].count, 8);
    assert_eq!(
        desc.bindings[0].flags,
        vk::DescriptorBindingFlags::PARTIALLY_BOUND
    );
    let single = entry(
        0,
        wgt::ShaderStages::COMPUTE,
        buffer(wgt::BufferBindingType::Uniform, false),
    );
    let desc = set_layout_desc(&[single], true).unwrap();
    assert_eq!(
        (desc.bindings[0].count, desc.bindings[0].flags),
        (1, vk::DescriptorBindingFlags::empty())
    );
}

#[test]
fn unsupported_binding_types_are_refused() {
    let external = entry(
        0,
        wgt::ShaderStages::FRAGMENT,
        wgt::BindingType::ExternalTexture,
    );
    assert!(matches!(
        set_layout_desc(&[external], false),
        Err(AdapterError::Unsupported(_))
    ));
    let acceleration = entry(
        0,
        wgt::ShaderStages::FRAGMENT,
        wgt::BindingType::AccelerationStructure {
            vertex_return: false,
        },
    );
    assert!(matches!(
        set_layout_desc(&[acceleration], false),
        Err(AdapterError::Unsupported(_))
    ));
}

#[test]
fn shader_stages_map_bit_by_bit() {
    let stages = shader_stages(wgt::ShaderStages::VERTEX_FRAGMENT | wgt::ShaderStages::COMPUTE);
    assert_eq!(
        stages,
        vk::ShaderStageFlags::VERTEX
            | vk::ShaderStageFlags::FRAGMENT
            | vk::ShaderStageFlags::COMPUTE
    );
    assert_eq!(
        shader_stages(wgt::ShaderStages::TASK | wgt::ShaderStages::MESH),
        vk::ShaderStageFlags::TASK_EXT | vk::ShaderStageFlags::MESH_EXT
    );
}

#[test]
fn sampler_descriptors_map_filters_addressing_and_comparison() {
    let wgpu = wgt::SamplerDescriptor::<Option<&str>> {
        label: None,
        address_mode_u: wgt::AddressMode::ClampToEdge,
        address_mode_v: wgt::AddressMode::MirrorRepeat,
        address_mode_w: wgt::AddressMode::ClampToBorder,
        mag_filter: wgt::FilterMode::Linear,
        min_filter: wgt::FilterMode::Nearest,
        mipmap_filter: wgt::MipmapFilterMode::Linear,
        lod_min_clamp: 1.0,
        lod_max_clamp: 8.0,
        compare: Some(wgt::CompareFunction::Less),
        anisotropy_clamp: 16,
        border_color: Some(wgt::SamplerBorderColor::OpaqueWhite),
    };
    let desc = sampler_desc(&wgpu);
    assert_eq!(
        (desc.mag_filter, desc.min_filter, desc.mipmap_mode),
        (
            vk::Filter::LINEAR,
            vk::Filter::NEAREST,
            vk::SamplerMipmapMode::LINEAR
        )
    );
    assert_eq!(
        desc.address_modes,
        [
            vk::SamplerAddressMode::CLAMP_TO_EDGE,
            vk::SamplerAddressMode::MIRRORED_REPEAT,
            vk::SamplerAddressMode::CLAMP_TO_BORDER
        ]
    );
    assert_eq!((desc.min_lod, desc.max_lod), (1.0, 8.0));
    assert_eq!(desc.compare, Some(vk::CompareOp::LESS));
    assert_eq!(desc.max_anisotropy, Some(16.0));
    assert_eq!(
        desc.border,
        BorderColor::Standard(vk::BorderColor::FLOAT_OPAQUE_WHITE)
    );

    let plain = sampler_desc(&wgt::SamplerDescriptor::<Option<&str>>::default());
    assert_eq!(plain.max_anisotropy, None, "a clamp of 1 is no anisotropy");
    assert_eq!(
        plain.border,
        BorderColor::Standard(vk::BorderColor::FLOAT_TRANSPARENT_BLACK)
    );
}
