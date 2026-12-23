//! What the Vulkan registry says of each format, for telling which formats
//! can stand in for each other.

use ash::vk;

use super::generated::FORMAT_TABLES;

/// A format's compatibility class, block size and planes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FormatInfo {
    pub(crate) format: vk::Format,
    /// Formats of one class can view each other's texels.
    pub(crate) class: &'static str,
    /// Bytes in a texel, or in a block of a compressed format.
    pub(crate) block_size: u8,
    /// The format each plane is compatible with; none unless multi-planar.
    pub(crate) planes: &'static [vk::Format],
}

impl FormatInfo {
    pub(crate) const fn new(format: vk::Format, class: &'static str, block_size: u8) -> Self {
        Self {
            format,
            class,
            block_size,
            planes: &[],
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
}
