//! Images shared through dma-bufs. The exporter is tiled by a DRM format
//! modifier, and the importer repeats that modifier and its plane layouts.

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::os::fd::{AsRawFd, OwnedFd};

use ash::vk;

use super::fd_rules::check_import_size;
use super::memory_fd::{dma_buf_size, export_memory_fd, fd_type_bits, hand_over_on_success};
use super::rules::{check_support, Direction};
use super::support::needs_extension_for;
use crate::error::VulkanError;
use crate::image::{check_planes, modifier_support, offered, Image, ImageDesc, ImageError, Tiling};
use crate::memory::{MemoryAllocator, RawExternal};

const DMA_BUF: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;

/// An image's memory as a dma-buf, with the layout an importer repeats.
#[derive(Debug)]
pub struct ExportedImage {
    /// The dma-buf; an import takes it over.
    pub fd: OwnedFd,
    /// The DRM format modifier the image is tiled by.
    pub modifier: u64,
    /// Each memory plane's offset and pitches.
    pub planes: Vec<vk::SubresourceLayout>,
}

impl Image {
    /// Exports the memory of an image made with
    /// [`Image::new_with_modifiers`] exportable as a dma-buf.
    pub fn export_dma_buf(&self) -> Result<ExportedImage, VulkanError> {
        let modifier = self.drm_format_modifier()?;
        let planes = self.plane_layouts()?;
        let fd = export_memory_fd(self.bound_memory()?, DMA_BUF)?;
        Ok(ExportedImage {
            fd,
            modifier,
            planes,
        })
    }

    /// An image bound to an exported dma-buf, tiled as the export says.
    /// The import owns the descriptor once the memory is allocated; until
    /// then a failure closes it.
    ///
    /// # Safety
    /// `exported.fd` must be a dma-buf, and `exported.modifier` and
    /// `exported.planes` must describe how the image in it is laid out.
    pub unsafe fn import_dma_buf(
        allocator: &Arc<MemoryAllocator>,
        desc: &ImageDesc<'_>,
        exported: ExportedImage,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        needs_extension_for(device, DMA_BUF.as_raw())?;
        let modifier = exported.modifier;
        check_planes(
            offered(device, desc.format, modifier)?.plane_count,
            &exported.planes,
        )
        .map_err(ImageError::from)?;
        let support =
            modifier_support(device, desc, modifier, DMA_BUF)?.ok_or(ImageError::Unsupported {
                format: desc.format,
                reason: "the exported DRM format modifier doesn't fit this image",
            })?;
        check_support(&support, DMA_BUF.as_raw(), Direction::Import)?;
        let planes = import_planes(desc, &exported.planes);
        let type_bits = fd_type_bits(device, DMA_BUF, exported.fd.as_raw_fd())?;
        let available = dma_buf_size(&exported.fd)?;
        let tiling = Tiling::Explicit {
            modifier,
            planes: &planes,
        };
        hand_over_on_success(exported.fd, |fd, taken| {
            Self::create(allocator, desc, tiling, DMA_BUF, |request| {
                check_import_size(available, request.requirements.size)?;
                let external = RawExternal::ImportFd {
                    handle_type: DMA_BUF,
                    fd,
                    type_bits,
                    size: None,
                    taken,
                };
                allocator.allocate_external(request, external)
            })
        })
    }
}

/// The exported plane layouts as image creation takes them: the size left
/// to the driver, and pitches only where the image has layers or depth.
fn import_planes(
    desc: &ImageDesc<'_>,
    exported: &[vk::SubresourceLayout],
) -> Vec<vk::SubresourceLayout> {
    exported
        .iter()
        .map(|plane| vk::SubresourceLayout {
            size: 0,
            array_pitch: if desc.array_layers > 1 {
                plane.array_pitch
            } else {
                0
            },
            depth_pitch: if desc.extent.depth > 1 {
                plane.depth_pitch
            } else {
                0
            },
            ..*plane
        })
        .collect()
}
