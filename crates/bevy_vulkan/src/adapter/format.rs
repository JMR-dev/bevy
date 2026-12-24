//! Texture, vertex and index formats from `wgpu-types` to Vulkan. The
//! table follows wgpu-hal 31's `vulkan/conv.rs` (MIT or Apache-2.0).

use ash::vk;
use bevy_vulkan_rhi::commands::IndexType;
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::image::format::format_features;
use wgpu_types::{AstcBlock, AstcChannel, IndexFormat, TextureFormat as Tf, VertexFormat as Vf};

/// Which optional depth and stencil formats the device can attach, for
/// the wgpu formats whose Vulkan format varies by device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepthFormats {
    /// `X8_D24_UNORM_PACK32`.
    pub d24: bool,
    /// `D24_UNORM_S8_UINT`.
    pub d24_s8: bool,
    /// `S8_UINT`.
    pub s8: bool,
}

impl DepthFormats {
    /// What `device` supports as depth and stencil attachments.
    pub fn of(device: &DeviceShared) -> Self {
        let attachable = |format| {
            format_features(device, format)
                .optimal
                .contains(vk::FormatFeatureFlags2::DEPTH_STENCIL_ATTACHMENT)
        };
        Self {
            d24: attachable(vk::Format::X8_D24_UNORM_PACK32),
            d24_s8: attachable(vk::Format::D24_UNORM_S8_UINT),
            s8: attachable(vk::Format::S8_UINT),
        }
    }
}

/// The Vulkan format for `format`. `Depth24Plus`, `Depth24PlusStencil8`
/// and `Stencil8` fall back to 32-bit depth when `depth` lacks theirs.
pub fn texture_format(format: Tf, depth: &DepthFormats) -> vk::Format {
    use vk::Format as F;
    match format {
        Tf::R8Unorm => F::R8_UNORM,
        Tf::R8Snorm => F::R8_SNORM,
        Tf::R8Uint => F::R8_UINT,
        Tf::R8Sint => F::R8_SINT,
        Tf::R16Uint => F::R16_UINT,
        Tf::R16Sint => F::R16_SINT,
        Tf::R16Unorm => F::R16_UNORM,
        Tf::R16Snorm => F::R16_SNORM,
        Tf::R16Float => F::R16_SFLOAT,
        Tf::Rg8Unorm => F::R8G8_UNORM,
        Tf::Rg8Snorm => F::R8G8_SNORM,
        Tf::Rg8Uint => F::R8G8_UINT,
        Tf::Rg8Sint => F::R8G8_SINT,
        Tf::Rg16Unorm => F::R16G16_UNORM,
        Tf::Rg16Snorm => F::R16G16_SNORM,
        Tf::R32Uint => F::R32_UINT,
        Tf::R32Sint => F::R32_SINT,
        Tf::R32Float => F::R32_SFLOAT,
        Tf::Rg16Uint => F::R16G16_UINT,
        Tf::Rg16Sint => F::R16G16_SINT,
        Tf::Rg16Float => F::R16G16_SFLOAT,
        Tf::Rgba8Unorm => F::R8G8B8A8_UNORM,
        Tf::Rgba8UnormSrgb => F::R8G8B8A8_SRGB,
        Tf::Bgra8UnormSrgb => F::B8G8R8A8_SRGB,
        Tf::Rgba8Snorm => F::R8G8B8A8_SNORM,
        Tf::Bgra8Unorm => F::B8G8R8A8_UNORM,
        Tf::Rgba8Uint => F::R8G8B8A8_UINT,
        Tf::Rgba8Sint => F::R8G8B8A8_SINT,
        Tf::Rgb10a2Uint => F::A2B10G10R10_UINT_PACK32,
        Tf::Rgb10a2Unorm => F::A2B10G10R10_UNORM_PACK32,
        Tf::Rg11b10Ufloat => F::B10G11R11_UFLOAT_PACK32,
        Tf::R64Uint => F::R64_UINT,
        Tf::Rg32Uint => F::R32G32_UINT,
        Tf::Rg32Sint => F::R32G32_SINT,
        Tf::Rg32Float => F::R32G32_SFLOAT,
        Tf::Rgba16Uint => F::R16G16B16A16_UINT,
        Tf::Rgba16Sint => F::R16G16B16A16_SINT,
        Tf::Rgba16Unorm => F::R16G16B16A16_UNORM,
        Tf::Rgba16Snorm => F::R16G16B16A16_SNORM,
        Tf::Rgba16Float => F::R16G16B16A16_SFLOAT,
        Tf::Rgba32Uint => F::R32G32B32A32_UINT,
        Tf::Rgba32Sint => F::R32G32B32A32_SINT,
        Tf::Rgba32Float => F::R32G32B32A32_SFLOAT,
        Tf::Depth24Plus if depth.d24 => F::X8_D24_UNORM_PACK32,
        Tf::Stencil8 if depth.s8 => F::S8_UINT,
        Tf::Depth24PlusStencil8 | Tf::Stencil8 if depth.d24_s8 => F::D24_UNORM_S8_UINT,
        Tf::Depth32Float | Tf::Depth24Plus => F::D32_SFLOAT,
        Tf::Depth32FloatStencil8 | Tf::Depth24PlusStencil8 | Tf::Stencil8 => F::D32_SFLOAT_S8_UINT,
        Tf::Depth16Unorm => F::D16_UNORM,
        Tf::NV12 => F::G8_B8R8_2PLANE_420_UNORM,
        Tf::P010 => F::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16,
        Tf::Rgb9e5Ufloat => F::E5B9G9R9_UFLOAT_PACK32,
        Tf::Bc1RgbaUnorm => F::BC1_RGBA_UNORM_BLOCK,
        Tf::Bc1RgbaUnormSrgb => F::BC1_RGBA_SRGB_BLOCK,
        Tf::Bc2RgbaUnorm => F::BC2_UNORM_BLOCK,
        Tf::Bc2RgbaUnormSrgb => F::BC2_SRGB_BLOCK,
        Tf::Bc3RgbaUnorm => F::BC3_UNORM_BLOCK,
        Tf::Bc3RgbaUnormSrgb => F::BC3_SRGB_BLOCK,
        Tf::Bc4RUnorm => F::BC4_UNORM_BLOCK,
        Tf::Bc4RSnorm => F::BC4_SNORM_BLOCK,
        Tf::Bc5RgUnorm => F::BC5_UNORM_BLOCK,
        Tf::Bc5RgSnorm => F::BC5_SNORM_BLOCK,
        Tf::Bc6hRgbUfloat => F::BC6H_UFLOAT_BLOCK,
        Tf::Bc6hRgbFloat => F::BC6H_SFLOAT_BLOCK,
        Tf::Bc7RgbaUnorm => F::BC7_UNORM_BLOCK,
        Tf::Bc7RgbaUnormSrgb => F::BC7_SRGB_BLOCK,
        Tf::Etc2Rgb8Unorm => F::ETC2_R8G8B8_UNORM_BLOCK,
        Tf::Etc2Rgb8UnormSrgb => F::ETC2_R8G8B8_SRGB_BLOCK,
        Tf::Etc2Rgb8A1Unorm => F::ETC2_R8G8B8A1_UNORM_BLOCK,
        Tf::Etc2Rgb8A1UnormSrgb => F::ETC2_R8G8B8A1_SRGB_BLOCK,
        Tf::Etc2Rgba8Unorm => F::ETC2_R8G8B8A8_UNORM_BLOCK,
        Tf::Etc2Rgba8UnormSrgb => F::ETC2_R8G8B8A8_SRGB_BLOCK,
        Tf::EacR11Unorm => F::EAC_R11_UNORM_BLOCK,
        Tf::EacR11Snorm => F::EAC_R11_SNORM_BLOCK,
        Tf::EacRg11Unorm => F::EAC_R11G11_UNORM_BLOCK,
        Tf::EacRg11Snorm => F::EAC_R11G11_SNORM_BLOCK,
        Tf::Astc { block, channel } => astc_format(block, channel),
    }
}

/// ASTC formats: one row per block size, one column per channel type.
fn astc_format(block: AstcBlock, channel: AstcChannel) -> vk::Format {
    use vk::Format as F;
    let [unorm, srgb, hdr] = match block {
        AstcBlock::B4x4 => [
            F::ASTC_4X4_UNORM_BLOCK,
            F::ASTC_4X4_SRGB_BLOCK,
            F::ASTC_4X4_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B5x4 => [
            F::ASTC_5X4_UNORM_BLOCK,
            F::ASTC_5X4_SRGB_BLOCK,
            F::ASTC_5X4_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B5x5 => [
            F::ASTC_5X5_UNORM_BLOCK,
            F::ASTC_5X5_SRGB_BLOCK,
            F::ASTC_5X5_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B6x5 => [
            F::ASTC_6X5_UNORM_BLOCK,
            F::ASTC_6X5_SRGB_BLOCK,
            F::ASTC_6X5_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B6x6 => [
            F::ASTC_6X6_UNORM_BLOCK,
            F::ASTC_6X6_SRGB_BLOCK,
            F::ASTC_6X6_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B8x5 => [
            F::ASTC_8X5_UNORM_BLOCK,
            F::ASTC_8X5_SRGB_BLOCK,
            F::ASTC_8X5_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B8x6 => [
            F::ASTC_8X6_UNORM_BLOCK,
            F::ASTC_8X6_SRGB_BLOCK,
            F::ASTC_8X6_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B8x8 => [
            F::ASTC_8X8_UNORM_BLOCK,
            F::ASTC_8X8_SRGB_BLOCK,
            F::ASTC_8X8_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B10x5 => [
            F::ASTC_10X5_UNORM_BLOCK,
            F::ASTC_10X5_SRGB_BLOCK,
            F::ASTC_10X5_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B10x6 => [
            F::ASTC_10X6_UNORM_BLOCK,
            F::ASTC_10X6_SRGB_BLOCK,
            F::ASTC_10X6_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B10x8 => [
            F::ASTC_10X8_UNORM_BLOCK,
            F::ASTC_10X8_SRGB_BLOCK,
            F::ASTC_10X8_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B10x10 => [
            F::ASTC_10X10_UNORM_BLOCK,
            F::ASTC_10X10_SRGB_BLOCK,
            F::ASTC_10X10_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B12x10 => [
            F::ASTC_12X10_UNORM_BLOCK,
            F::ASTC_12X10_SRGB_BLOCK,
            F::ASTC_12X10_SFLOAT_BLOCK_EXT,
        ],
        AstcBlock::B12x12 => [
            F::ASTC_12X12_UNORM_BLOCK,
            F::ASTC_12X12_SRGB_BLOCK,
            F::ASTC_12X12_SFLOAT_BLOCK_EXT,
        ],
    };
    match channel {
        AstcChannel::Unorm => unorm,
        AstcChannel::UnormSrgb => srgb,
        AstcChannel::Hdr => hdr,
    }
}

/// The Vulkan format a vertex attribute reads.
pub fn vertex_format(format: Vf) -> vk::Format {
    use vk::Format as F;
    match format {
        Vf::Uint8 => F::R8_UINT,
        Vf::Uint8x2 => F::R8G8_UINT,
        Vf::Uint8x4 => F::R8G8B8A8_UINT,
        Vf::Sint8 => F::R8_SINT,
        Vf::Sint8x2 => F::R8G8_SINT,
        Vf::Sint8x4 => F::R8G8B8A8_SINT,
        Vf::Unorm8 => F::R8_UNORM,
        Vf::Unorm8x2 => F::R8G8_UNORM,
        Vf::Unorm8x4 => F::R8G8B8A8_UNORM,
        Vf::Snorm8 => F::R8_SNORM,
        Vf::Snorm8x2 => F::R8G8_SNORM,
        Vf::Snorm8x4 => F::R8G8B8A8_SNORM,
        Vf::Uint16 => F::R16_UINT,
        Vf::Uint16x2 => F::R16G16_UINT,
        Vf::Uint16x4 => F::R16G16B16A16_UINT,
        Vf::Sint16 => F::R16_SINT,
        Vf::Sint16x2 => F::R16G16_SINT,
        Vf::Sint16x4 => F::R16G16B16A16_SINT,
        Vf::Unorm16 => F::R16_UNORM,
        Vf::Unorm16x2 => F::R16G16_UNORM,
        Vf::Unorm16x4 => F::R16G16B16A16_UNORM,
        Vf::Snorm16 => F::R16_SNORM,
        Vf::Snorm16x2 => F::R16G16_SNORM,
        Vf::Snorm16x4 => F::R16G16B16A16_SNORM,
        Vf::Float16 => F::R16_SFLOAT,
        Vf::Float16x2 => F::R16G16_SFLOAT,
        Vf::Float16x4 => F::R16G16B16A16_SFLOAT,
        Vf::Float32 => F::R32_SFLOAT,
        Vf::Float32x2 => F::R32G32_SFLOAT,
        Vf::Float32x3 => F::R32G32B32_SFLOAT,
        Vf::Float32x4 => F::R32G32B32A32_SFLOAT,
        Vf::Uint32 => F::R32_UINT,
        Vf::Uint32x2 => F::R32G32_UINT,
        Vf::Uint32x3 => F::R32G32B32_UINT,
        Vf::Uint32x4 => F::R32G32B32A32_UINT,
        Vf::Sint32 => F::R32_SINT,
        Vf::Sint32x2 => F::R32G32_SINT,
        Vf::Sint32x3 => F::R32G32B32_SINT,
        Vf::Sint32x4 => F::R32G32B32A32_SINT,
        Vf::Float64 => F::R64_SFLOAT,
        Vf::Float64x2 => F::R64G64_SFLOAT,
        Vf::Float64x3 => F::R64G64B64_SFLOAT,
        Vf::Float64x4 => F::R64G64B64A64_SFLOAT,
        Vf::Unorm10_10_10_2 => F::A2B10G10R10_UNORM_PACK32,
        // No mandatory vertex-buffer support in Vulkan; check before use.
        Vf::Snorm10_10_10_2 => F::A2B10G10R10_SNORM_PACK32,
        Vf::Unorm8x4Bgra => F::B8G8R8A8_UNORM,
    }
}

/// The index width.
pub fn index_format(format: IndexFormat) -> IndexType {
    match format {
        IndexFormat::Uint16 => IndexType::U16,
        IndexFormat::Uint32 => IndexType::U32,
    }
}
