//! What the Vulkan registry says of each format, for telling which formats
//! can stand in for each other.

use ash::vk;

use super::generated::FORMAT_TABLES;

/// Whether a format's texels are integers in shaders, and of which kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integers {
    /// Not integers, or a mix of depth and stencil.
    None,
    /// Signed integers.
    Signed,
    /// Unsigned integers.
    Unsigned,
}

/// A format's compatibility class, blocks, numbers and planes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FormatInfo {
    pub(crate) format: vk::Format,
    /// Formats of one class can view each other's texels.
    pub(crate) class: &'static str,
    /// Bytes in a texel, or in a block of a compressed format.
    pub(crate) block_size: u8,
    /// Texels across, down and deep in a block.
    pub(crate) block_extent: [u8; 3],
    pub(crate) integers: Integers,
    /// The format each plane is compatible with; none unless multi-planar.
    pub(crate) planes: &'static [vk::Format],
}

impl FormatInfo {
    pub(crate) const fn new(format: vk::Format, class: &'static str, block_size: u8) -> Self {
        Self {
            format,
            class,
            block_size,
            block_extent: [1; 3],
            integers: Integers::None,
            planes: &[],
        }
    }

    pub(crate) const fn blocks_of(self, block_extent: [u8; 3]) -> Self {
        Self {
            block_extent,
            ..self
        }
    }

    pub(crate) const fn signed_integers(self) -> Self {
        Self {
            integers: Integers::Signed,
            ..self
        }
    }

    pub(crate) const fn unsigned_integers(self) -> Self {
        Self {
            integers: Integers::Unsigned,
            ..self
        }
    }

    pub(crate) const fn planes(self, planes: &'static [vk::Format]) -> Self {
        Self { planes, ..self }
    }
}

/// What the registry says of `format`, or `None` if it's not one ash 0.38
/// knows.
pub(crate) fn format_info(format: vk::Format) -> Option<&'static FormatInfo> {
    FORMAT_TABLES
        .iter()
        .copied()
        .flatten()
        .find(|info| info.format == format)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::format::{is_compressed, plane_count};

    #[test]
    fn the_table_agrees_with_the_format_helpers() {
        let mut formats = 0;
        for info in FORMAT_TABLES.iter().copied().flatten() {
            let planes = u32::try_from(info.planes.len().max(1)).unwrap();
            assert_eq!(plane_count(info.format), planes, "{info:?}");
            let blocks = ["BC", "ETC", "EAC", "ASTC", "PVRTC"];
            let compressed = blocks.iter().any(|name| info.class.starts_with(name));
            assert_eq!(is_compressed(info.format), compressed, "{info:?}");
            assert!(info.block_size > 0, "{info:?}");
            formats += 1;
        }
        assert!(formats > 200, "{formats} formats");
    }

    #[test]
    fn planes_name_formats_the_table_has() {
        for info in FORMAT_TABLES.iter().copied().flatten() {
            for &plane in info.planes {
                assert!(format_info(plane).is_some(), "{plane:?} of {info:?}");
            }
        }
        assert!(format_info(vk::Format::UNDEFINED).is_none());
    }

    #[test]
    fn the_table_tells_blocks_and_integers() {
        let cases = [
            (vk::Format::R8G8B8A8_UNORM, [1, 1, 1], Integers::None),
            (vk::Format::R8G8B8A8_USCALED, [1, 1, 1], Integers::None),
            (vk::Format::R8G8B8A8_UINT, [1, 1, 1], Integers::Unsigned),
            (vk::Format::R16_SINT, [1, 1, 1], Integers::Signed),
            (vk::Format::D24_UNORM_S8_UINT, [1, 1, 1], Integers::None),
            (vk::Format::BC7_UNORM_BLOCK, [4, 4, 1], Integers::None),
            (vk::Format::ASTC_6X5_UNORM_BLOCK, [6, 5, 1], Integers::None),
        ];
        for (format, block_extent, integers) in cases {
            let info = format_info(format).unwrap();
            assert_eq!(info.block_extent, block_extent, "{format:?}");
            assert_eq!(info.integers, integers, "{format:?}");
        }
    }
}
