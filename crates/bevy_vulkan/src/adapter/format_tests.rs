//! Unit tests for format conversions, checked against wgpu's own format
//! metadata rather than a second copy of the table.

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::vec::Vec;

use ash::vk;
use bevy_vulkan_rhi::image::format::aspects;
use wgpu_types::{AstcBlock, AstcChannel, IndexFormat, TextureFormat as Tf, VertexFormat as Vf};

use super::format::{index_format, texture_format, vertex_format, DepthFormats};

const ALL_DEPTH: DepthFormats = DepthFormats {
    d24: true,
    d24_s8: true,
    s8: true,
};
const NO_DEPTH_EXTRAS: DepthFormats = DepthFormats {
    d24: false,
    d24_s8: false,
    s8: false,
};

/// Every format wgpu-types 31 defines.
fn every_texture_format() -> Vec<Tf> {
    let mut formats = vec![
        Tf::R8Unorm,
        Tf::R8Snorm,
        Tf::R8Uint,
        Tf::R8Sint,
        Tf::R16Uint,
        Tf::R16Sint,
        Tf::R16Unorm,
        Tf::R16Snorm,
        Tf::R16Float,
        Tf::Rg8Unorm,
        Tf::Rg8Snorm,
        Tf::Rg8Uint,
        Tf::Rg8Sint,
        Tf::R32Uint,
        Tf::R32Sint,
        Tf::R32Float,
        Tf::Rg16Uint,
        Tf::Rg16Sint,
        Tf::Rg16Unorm,
        Tf::Rg16Snorm,
        Tf::Rg16Float,
        Tf::Rgba8Unorm,
        Tf::Rgba8UnormSrgb,
        Tf::Rgba8Snorm,
        Tf::Rgba8Uint,
        Tf::Rgba8Sint,
        Tf::Bgra8Unorm,
        Tf::Bgra8UnormSrgb,
        Tf::Rgb9e5Ufloat,
        Tf::Rgb10a2Uint,
        Tf::Rgb10a2Unorm,
        Tf::Rg11b10Ufloat,
        Tf::R64Uint,
        Tf::Rg32Uint,
        Tf::Rg32Sint,
        Tf::Rg32Float,
        Tf::Rgba16Uint,
        Tf::Rgba16Sint,
        Tf::Rgba16Unorm,
        Tf::Rgba16Snorm,
        Tf::Rgba16Float,
        Tf::Rgba32Uint,
        Tf::Rgba32Sint,
        Tf::Rgba32Float,
        Tf::Stencil8,
        Tf::Depth16Unorm,
        Tf::Depth24Plus,
        Tf::Depth24PlusStencil8,
        Tf::Depth32Float,
        Tf::Depth32FloatStencil8,
        Tf::NV12,
        Tf::P010,
        Tf::Bc1RgbaUnorm,
        Tf::Bc1RgbaUnormSrgb,
        Tf::Bc2RgbaUnorm,
        Tf::Bc2RgbaUnormSrgb,
        Tf::Bc3RgbaUnorm,
        Tf::Bc3RgbaUnormSrgb,
        Tf::Bc4RUnorm,
        Tf::Bc4RSnorm,
        Tf::Bc5RgUnorm,
        Tf::Bc5RgSnorm,
        Tf::Bc6hRgbUfloat,
        Tf::Bc6hRgbFloat,
        Tf::Bc7RgbaUnorm,
        Tf::Bc7RgbaUnormSrgb,
        Tf::Etc2Rgb8Unorm,
        Tf::Etc2Rgb8UnormSrgb,
        Tf::Etc2Rgb8A1Unorm,
        Tf::Etc2Rgb8A1UnormSrgb,
        Tf::Etc2Rgba8Unorm,
        Tf::Etc2Rgba8UnormSrgb,
        Tf::EacR11Unorm,
        Tf::EacR11Snorm,
        Tf::EacRg11Unorm,
        Tf::EacRg11Snorm,
    ];
    let blocks = [
        AstcBlock::B4x4,
        AstcBlock::B5x4,
        AstcBlock::B5x5,
        AstcBlock::B6x5,
        AstcBlock::B6x6,
        AstcBlock::B8x5,
        AstcBlock::B8x6,
        AstcBlock::B8x8,
        AstcBlock::B10x5,
        AstcBlock::B10x6,
        AstcBlock::B10x8,
        AstcBlock::B10x10,
        AstcBlock::B12x10,
        AstcBlock::B12x12,
    ];
    for channel in [AstcChannel::Unorm, AstcChannel::UnormSrgb, AstcChannel::Hdr] {
        formats.extend(blocks.iter().map(|&block| Tf::Astc { block, channel }));
    }
    formats
}

#[test]
fn every_texture_format_maps_to_a_distinct_defined_format() {
    let mapped: Vec<_> = every_texture_format()
        .into_iter()
        .map(|f| texture_format(f, &ALL_DEPTH))
        .collect();
    assert!(mapped.iter().all(|&f| f != vk::Format::UNDEFINED));
    assert_eq!(
        mapped
            .iter()
            .map(|f| f.as_raw())
            .collect::<BTreeSet<_>>()
            .len(),
        mapped.len()
    );
}

#[test]
fn aspects_srgb_and_blocks_agree_with_wgpu() {
    for format in every_texture_format() {
        for depth in [ALL_DEPTH, NO_DEPTH_EXTRAS] {
            let mapped = texture_format(format, &depth);
            let name = format!("{mapped:?}");
            if !format.is_multi_planar_format() {
                let aspect = aspects(mapped);
                assert_eq!(
                    aspect.contains(vk::ImageAspectFlags::DEPTH),
                    format.has_depth_aspect() || (format == Tf::Stencil8 && !depth.s8),
                    "{format:?}"
                );
                assert_eq!(
                    aspect.contains(vk::ImageAspectFlags::STENCIL),
                    format.has_stencil_aspect(),
                    "{format:?}"
                );
            }
            assert_eq!(
                name.contains("SRGB"),
                format.remove_srgb_suffix() != format,
                "{format:?} -> {name}"
            );
            if let Tf::Astc { .. } = format {
                let (width, height) = format.block_dimensions();
                assert!(
                    name.contains(&format!("_{width}X{height}_")),
                    "{format:?} -> {name}"
                );
            }
        }
    }
}

#[test]
fn depth_formats_fall_back_when_the_device_lacks_them() {
    assert_eq!(
        texture_format(Tf::Depth24Plus, &ALL_DEPTH),
        vk::Format::X8_D24_UNORM_PACK32
    );
    assert_eq!(
        texture_format(Tf::Depth24Plus, &NO_DEPTH_EXTRAS),
        vk::Format::D32_SFLOAT
    );
    assert_eq!(
        texture_format(Tf::Depth24PlusStencil8, &NO_DEPTH_EXTRAS),
        vk::Format::D32_SFLOAT_S8_UINT
    );
    let only_d24_s8 = DepthFormats {
        d24_s8: true,
        ..NO_DEPTH_EXTRAS
    };
    assert_eq!(
        texture_format(Tf::Stencil8, &only_d24_s8),
        vk::Format::D24_UNORM_S8_UINT
    );
    assert_eq!(
        texture_format(Tf::Stencil8, &ALL_DEPTH),
        vk::Format::S8_UINT
    );
}

#[test]
fn vertex_formats_map_to_distinct_formats_of_the_same_size() {
    let formats = [
        Vf::Uint8,
        Vf::Uint8x2,
        Vf::Uint8x4,
        Vf::Sint8,
        Vf::Sint8x2,
        Vf::Sint8x4,
        Vf::Unorm8,
        Vf::Unorm8x2,
        Vf::Unorm8x4,
        Vf::Snorm8,
        Vf::Snorm8x2,
        Vf::Snorm8x4,
        Vf::Uint16,
        Vf::Uint16x2,
        Vf::Uint16x4,
        Vf::Sint16,
        Vf::Sint16x2,
        Vf::Sint16x4,
        Vf::Unorm16,
        Vf::Unorm16x2,
        Vf::Unorm16x4,
        Vf::Snorm16,
        Vf::Snorm16x2,
        Vf::Snorm16x4,
        Vf::Float16,
        Vf::Float16x2,
        Vf::Float16x4,
        Vf::Float32,
        Vf::Float32x2,
        Vf::Float32x3,
        Vf::Float32x4,
        Vf::Uint32,
        Vf::Uint32x2,
        Vf::Uint32x3,
        Vf::Uint32x4,
        Vf::Sint32,
        Vf::Sint32x2,
        Vf::Sint32x3,
        Vf::Sint32x4,
        Vf::Float64,
        Vf::Float64x2,
        Vf::Float64x3,
        Vf::Float64x4,
        Vf::Unorm10_10_10_2,
        Vf::Snorm10_10_10_2,
        Vf::Unorm8x4Bgra,
    ];
    let mapped: BTreeSet<_> = formats.iter().map(|&f| vertex_format(f).as_raw()).collect();
    assert_eq!(mapped.len(), formats.len());
    assert_eq!(vertex_format(Vf::Float32x3), vk::Format::R32G32B32_SFLOAT);
    assert_eq!(vertex_format(Vf::Unorm8x4Bgra), vk::Format::B8G8R8A8_UNORM);
    assert_eq!(
        index_format(IndexFormat::Uint16),
        bevy_vulkan_rhi::commands::IndexType::U16
    );
}
