//! Bind group layouts and samplers from `wgpu-types` to the RHI's
//! descriptions. Binding numbers pass through unchanged, as in wgpu-hal's
//! Vulkan backend, since Vulkan allows gaps between them.

use alloc::vec::Vec;

use ash::vk;
use bevy_vulkan_rhi::descriptor::{BindingDesc, SetLayoutDesc};
use bevy_vulkan_rhi::sampler::{BorderColor, SamplerDesc};
use wgpu_types as wgt;

use super::state::compare_op;
use super::AdapterError;
use bevy_vulkan_rhi::descriptor::SetBacking;

/// A set layout for `entries`. With `partially_bound`, array bindings may
/// leave elements unwritten, as wgpu allows with
/// `PARTIALLY_BOUND_BINDING_ARRAY`.
pub fn set_layout_desc(
    entries: &[wgt::BindGroupLayoutEntry],
    partially_bound: bool,
) -> Result<SetLayoutDesc, AdapterError> {
    let bindings = entries
        .iter()
        .map(|entry| {
            let count = entry.count.map_or(1, core::num::NonZeroU32::get);
            let binding = BindingDesc::new(
                entry.binding,
                descriptor_type(&entry.ty)?,
                count,
                shader_stages(entry.visibility),
            );
            Ok(match entry.count {
                Some(_) if partially_bound => {
                    binding.with_flags(vk::DescriptorBindingFlags::PARTIALLY_BOUND)
                }
                _ => binding,
            })
        })
        .collect::<Result<Vec<_>, AdapterError>>()?;
    Ok(SetLayoutDesc {
        bindings,
        backing: SetBacking::Pool,
    })
}

fn descriptor_type(ty: &wgt::BindingType) -> Result<vk::DescriptorType, AdapterError> {
    use wgt::BufferBindingType as Buffer;
    match *ty {
        wgt::BindingType::Buffer {
            ty: Buffer::Uniform,
            has_dynamic_offset: false,
            ..
        } => Ok(vk::DescriptorType::UNIFORM_BUFFER),
        wgt::BindingType::Buffer {
            ty: Buffer::Uniform,
            has_dynamic_offset: true,
            ..
        } => Ok(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC),
        wgt::BindingType::Buffer {
            ty: Buffer::Storage { .. },
            has_dynamic_offset: false,
            ..
        } => Ok(vk::DescriptorType::STORAGE_BUFFER),
        wgt::BindingType::Buffer {
            ty: Buffer::Storage { .. },
            has_dynamic_offset: true,
            ..
        } => Ok(vk::DescriptorType::STORAGE_BUFFER_DYNAMIC),
        wgt::BindingType::Sampler(_) => Ok(vk::DescriptorType::SAMPLER),
        wgt::BindingType::Texture { .. } => Ok(vk::DescriptorType::SAMPLED_IMAGE),
        wgt::BindingType::StorageTexture { .. } => Ok(vk::DescriptorType::STORAGE_IMAGE),
        wgt::BindingType::AccelerationStructure { .. } => {
            Err(AdapterError::Unsupported("acceleration structure bindings"))
        }
        wgt::BindingType::ExternalTexture => Err(AdapterError::Unsupported("external textures")),
    }
}

/// The Vulkan stages for wgpu's stage flags.
pub fn shader_stages(stages: wgt::ShaderStages) -> vk::ShaderStageFlags {
    let pairs = [
        (wgt::ShaderStages::VERTEX, vk::ShaderStageFlags::VERTEX),
        (wgt::ShaderStages::FRAGMENT, vk::ShaderStageFlags::FRAGMENT),
        (wgt::ShaderStages::COMPUTE, vk::ShaderStageFlags::COMPUTE),
        (wgt::ShaderStages::TASK, vk::ShaderStageFlags::TASK_EXT),
        (wgt::ShaderStages::MESH, vk::ShaderStageFlags::MESH_EXT),
        (
            wgt::ShaderStages::RAY_GENERATION,
            vk::ShaderStageFlags::RAYGEN_KHR,
        ),
        (wgt::ShaderStages::MISS, vk::ShaderStageFlags::MISS_KHR),
        (
            wgt::ShaderStages::ANY_HIT,
            vk::ShaderStageFlags::ANY_HIT_KHR,
        ),
        (
            wgt::ShaderStages::CLOSEST_HIT,
            vk::ShaderStageFlags::CLOSEST_HIT_KHR,
        ),
    ];
    pairs
        .iter()
        .filter(|(wgpu, _)| stages.contains(*wgpu))
        .fold(vk::ShaderStageFlags::empty(), |flags, (_, vulkan)| {
            flags | *vulkan
        })
}

/// A sampler description; Bevy's `ImageSamplerDescriptor::as_wgpu` gives
/// the input.
pub fn sampler_desc<L>(desc: &wgt::SamplerDescriptor<L>) -> SamplerDesc {
    let filter = |mode| match mode {
        wgt::FilterMode::Nearest => vk::Filter::NEAREST,
        wgt::FilterMode::Linear => vk::Filter::LINEAR,
    };
    SamplerDesc {
        mag_filter: filter(desc.mag_filter),
        min_filter: filter(desc.min_filter),
        mipmap_mode: match desc.mipmap_filter {
            wgt::MipmapFilterMode::Nearest => vk::SamplerMipmapMode::NEAREST,
            wgt::MipmapFilterMode::Linear => vk::SamplerMipmapMode::LINEAR,
        },
        address_modes: [
            desc.address_mode_u,
            desc.address_mode_v,
            desc.address_mode_w,
        ]
        .map(address_mode),
        max_anisotropy: (desc.anisotropy_clamp > 1).then_some(f32::from(desc.anisotropy_clamp)),
        compare: desc.compare.map(compare_op),
        min_lod: desc.lod_min_clamp,
        max_lod: desc.lod_max_clamp,
        border: BorderColor::Standard(
            desc.border_color
                .map_or(vk::BorderColor::FLOAT_TRANSPARENT_BLACK, border_color),
        ),
        ..SamplerDesc::default()
    }
}

fn address_mode(mode: wgt::AddressMode) -> vk::SamplerAddressMode {
    match mode {
        wgt::AddressMode::ClampToEdge => vk::SamplerAddressMode::CLAMP_TO_EDGE,
        wgt::AddressMode::Repeat => vk::SamplerAddressMode::REPEAT,
        wgt::AddressMode::MirrorRepeat => vk::SamplerAddressMode::MIRRORED_REPEAT,
        wgt::AddressMode::ClampToBorder => vk::SamplerAddressMode::CLAMP_TO_BORDER,
    }
}

fn border_color(color: wgt::SamplerBorderColor) -> vk::BorderColor {
    match color {
        wgt::SamplerBorderColor::TransparentBlack | wgt::SamplerBorderColor::Zero => {
            vk::BorderColor::FLOAT_TRANSPARENT_BLACK
        }
        wgt::SamplerBorderColor::OpaqueBlack => vk::BorderColor::FLOAT_OPAQUE_BLACK,
        wgt::SamplerBorderColor::OpaqueWhite => vk::BorderColor::FLOAT_OPAQUE_WHITE,
    }
}
