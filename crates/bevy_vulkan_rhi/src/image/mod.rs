//! Images, their views, and format queries.

#![expect(unsafe_code, reason = "creates, binds and destroys Vulkan images")]

mod drm;
mod drm_rules;
#[cfg(test)]
mod drm_rules_tests;
pub mod format;
mod host_copy;
#[cfg(test)]
mod host_copy_tests;
mod nvx_handle;
#[cfg(test)]
mod nvx_handle_tests;
#[cfg(test)]
mod tests;
mod view;

use alloc::sync::Arc;

use ash::vk;

pub use self::drm::drm_format_modifiers;
pub(crate) use self::drm::{modifier_support, offered};
pub(crate) use self::drm_rules::check_planes;
pub use self::drm_rules::{DrmModifier, PlaneError};
pub(crate) use self::format::aspects;
use self::format::image_format_properties;
pub use self::host_copy::HostImageRegion;
pub use self::view::{ImageView, ImageViewDesc};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::memory::{
    AllocationRequest, DedicatedRequirements, Lifetime, MemoryAllocator, MemoryBlock, MemoryTarget,
    MemoryUsage,
};
use crate::sparse::{Backing, SparseMemory};
use crate::video::profile::{codec_infos, profile_infos};
use crate::video::VideoProfile;

/// How to create an [`Image`]. Images are optimally tiled and device local.
#[derive(Clone, Copy, Debug)]
pub struct ImageDesc<'a> {
    /// Debug name, for tools and validation messages.
    pub name: &'a str,
    /// 1D, 2D or 3D.
    pub image_type: vk::ImageType,
    /// Texel format.
    pub format: vk::Format,
    /// Size of mip level 0.
    pub extent: vk::Extent3D,
    /// Number of mip levels.
    pub mip_levels: u32,
    /// Number of array layers; 6 per cube.
    pub array_layers: u32,
    /// Samples per texel.
    pub samples: vk::SampleCountFlags,
    /// What the image is used for.
    pub usage: vk::ImageUsageFlags,
    /// Creation flags, such as `CUBE_COMPATIBLE` or `MUTABLE_FORMAT`.
    pub flags: vk::ImageCreateFlags,
    /// Formats views may use, for `MUTABLE_FORMAT` images; empty for any.
    pub view_formats: &'a [vk::Format],
    /// How long the image is expected to live.
    pub lifetime: Lifetime,
    /// Memory priority from 0 to 1, applied to dedicated allocations.
    pub priority: Option<f32>,
    /// How an optical flow session uses the image, if one does: see
    /// [`crate::optical_flow::optical_flow_formats`].
    pub optical_flow_usage: vk::OpticalFlowUsageFlagsNV,
    /// The video profiles the image is for, as a picture or DPB slot;
    /// empty for images video doesn't use.
    pub video_profiles: &'a [VideoProfile],
}

impl<'a> ImageDesc<'a> {
    /// A single-sampled 64x64 2D image with one mip level and one layer;
    /// override fields with struct update syntax.
    pub fn new(name: &'a str, format: vk::Format, usage: vk::ImageUsageFlags) -> Self {
        Self {
            name,
            image_type: vk::ImageType::TYPE_2D,
            format,
            extent: vk::Extent3D {
                width: 64,
                height: 64,
                depth: 1,
            },
            mip_levels: 1,
            array_layers: 1,
            samples: vk::SampleCountFlags::TYPE_1,
            usage,
            flags: vk::ImageCreateFlags::empty(),
            view_formats: &[],
            lifetime: Lifetime::General,
            priority: None,
            optical_flow_usage: vk::OpticalFlowUsageFlagsNV::empty(),
            video_profiles: &[],
        }
    }
}

/// Why an image can't be created.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    /// The device can't make the image as described.
    #[error("{format:?} images: {reason}")]
    Unsupported {
        /// The requested format.
        format: vk::Format,
        /// What the device doesn't support.
        reason: &'static str,
    },
    /// Host copies need `VK_EXT_host_image_copy` and its `hostImageCopy`
    /// feature enabled.
    #[error("host image copies need VK_EXT_host_image_copy and hostImageCopy")]
    HostCopyNotEnabled,
    /// The image wasn't created with a usage the operation needs.
    #[error("the image lacks the {0} usage")]
    MissingUsage(&'static str),
    /// DRM format modifiers need `VK_EXT_image_drm_format_modifier`.
    #[error("DRM format modifiers need VK_EXT_image_drm_format_modifier")]
    ModifiersNotEnabled,
    /// The image is optimally tiled, not by a DRM format modifier.
    #[error("the image isn't tiled by a DRM format modifier")]
    NotModifierTiled,
    /// An import's plane layouts don't fit its modifier.
    #[error(transparent)]
    Planes(#[from] PlaneError),
    /// A request breaks a Vulkan rule.
    #[error("{0}")]
    Invalid(&'static str),
}

/// An image and its memory: one block, or sparse blocks. The image is
/// destroyed before its memory is freed.
#[derive(Debug)]
pub struct Image {
    raw: vk::Image,
    image_type: vk::ImageType,
    format: vk::Format,
    extent: vk::Extent3D,
    mip_levels: u32,
    array_layers: u32,
    samples: vk::SampleCountFlags,
    usage: vk::ImageUsageFlags,
    tiling: vk::ImageTiling,
    memory: Backing,
}

/// How an image's texels are laid out in memory.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Tiling<'a> {
    /// The driver's own layout.
    Optimal,
    /// One of these DRM format modifiers, as the driver picks.
    Modifiers(&'a [u64]),
    /// This modifier with these plane layouts, as an import names them.
    Explicit {
        modifier: u64,
        planes: &'a [vk::SubresourceLayout],
    },
}

impl Tiling<'_> {
    /// The Vulkan tiling.
    fn raw(self) -> vk::ImageTiling {
        match self {
            Self::Optimal => vk::ImageTiling::OPTIMAL,
            Self::Modifiers(_) | Self::Explicit { .. } => vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT,
        }
    }
}

impl Image {
    /// Checks the description against the device, then creates the image,
    /// allocates its memory and binds the two.
    pub fn new(
        allocator: &Arc<MemoryAllocator>,
        desc: &ImageDesc<'_>,
    ) -> Result<Arc<Self>, VulkanError> {
        check_support(allocator, desc)?;
        let none = vk::ExternalMemoryHandleTypeFlags::empty();
        Self::create(allocator, desc, Tiling::Optimal, none, |request| {
            allocator.allocate(request)
        })
    }

    /// Creates an image with `tiling`, whose memory may use the `external`
    /// handle types, allocates its memory with `allocate` and binds the two.
    /// The caller checked the description against the device.
    pub(crate) fn create(
        allocator: &Arc<MemoryAllocator>,
        desc: &ImageDesc<'_>,
        tiling: Tiling<'_>,
        external: vk::ExternalMemoryHandleTypeFlags,
        allocate: impl FnOnce(&AllocationRequest<'_>) -> Result<MemoryBlock, VulkanError>,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        let raw = Self::create_raw(device, desc, tiling, external)?;
        let tiling = tiling.raw();
        match bind_memory(allocator, raw, desc, allocate) {
            Ok(memory) => Ok(Self::from_parts(raw, desc, tiling, Backing::Bound(memory))),
            Err(error) => {
                // SAFETY: the image was never used; any memory was freed.
                unsafe { device.raw().destroy_image(raw, None) };
                Err(error)
            }
        }
    }

    /// Wraps an image made by [`Self::create_raw`] from `desc`, and its
    /// memory.
    pub(crate) fn from_parts(
        raw: vk::Image,
        desc: &ImageDesc<'_>,
        tiling: vk::ImageTiling,
        memory: Backing,
    ) -> Arc<Self> {
        Arc::new(Self {
            raw,
            tiling,
            image_type: desc.image_type,
            format: desc.format,
            extent: desc.extent,
            mip_levels: desc.mip_levels,
            array_layers: desc.array_layers,
            samples: desc.samples,
            usage: desc.usage,
            memory,
        })
    }
    /// Makes an image from `desc` with `tiling` and no memory bound yet,
    /// whose memory may use the `external` handle types.
    pub(crate) fn create_raw(
        device: &DeviceShared,
        desc: &ImageDesc<'_>,
        tiling: Tiling<'_>,
        external: vk::ExternalMemoryHandleTypeFlags,
    ) -> Result<vk::Image, VulkanError> {
        let mut format_list =
            vk::ImageFormatListCreateInfo::default().view_formats(desc.view_formats);
        let mut external_info = vk::ExternalMemoryImageCreateInfo::default().handle_types(external);
        let mut modifier_list = vk::ImageDrmFormatModifierListCreateInfoEXT::default();
        let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default();
        let mut codecs = codec_infos(desc.video_profiles);
        let profiles = profile_infos(desc.video_profiles, &mut codecs);
        let mut profile_list = vk::VideoProfileListInfoKHR::default().profiles(&profiles);
        let mut optical_flow =
            vk::OpticalFlowImageFormatInfoNV::default().usage(desc.optical_flow_usage);
        let mut info = vk::ImageCreateInfo::default()
            .flags(desc.flags)
            .image_type(desc.image_type)
            .format(desc.format)
            .extent(desc.extent)
            .mip_levels(desc.mip_levels)
            .array_layers(desc.array_layers)
            .samples(desc.samples)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(desc.usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        match tiling {
            Tiling::Optimal => {}
            Tiling::Modifiers(modifiers) => {
                modifier_list = modifier_list.drm_format_modifiers(modifiers);
                info = info
                    .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
                    .push_next(&mut modifier_list);
            }
            Tiling::Explicit { modifier, planes } => {
                explicit = explicit.drm_format_modifier(modifier).plane_layouts(planes);
                info = info
                    .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
                    .push_next(&mut explicit);
            }
        }
        if !desc.view_formats.is_empty() {
            info = info.push_next(&mut format_list);
        }
        if !external.is_empty() {
            info = info.push_next(&mut external_info);
        }
        if !profiles.is_empty() {
            info = info.push_next(&mut profile_list);
        }
        if !desc.optical_flow_usage.is_empty() {
            info = info.push_next(&mut optical_flow);
        }
        // SAFETY: the caller checked the description, tiling and handle
        // types against the device.
        unsafe { device.raw().create_image(&info, None) }.during("vkCreateImage")
    }

    /// How the texels are laid out: optimally or by a DRM format modifier.
    pub fn tiling(&self) -> vk::ImageTiling {
        self.tiling
    }

    /// The `VkImage`.
    pub fn raw(&self) -> vk::Image {
        self.raw
    }

    /// 1D, 2D or 3D.
    pub fn image_type(&self) -> vk::ImageType {
        self.image_type
    }

    /// Texel format.
    pub fn format(&self) -> vk::Format {
        self.format
    }

    /// Size of mip level 0.
    pub fn extent(&self) -> vk::Extent3D {
        self.extent
    }

    /// Number of mip levels.
    pub fn mip_levels(&self) -> u32 {
        self.mip_levels
    }

    /// Number of array layers.
    pub fn array_layers(&self) -> u32 {
        self.array_layers
    }

    /// Samples per texel.
    pub fn samples(&self) -> vk::SampleCountFlags {
        self.samples
    }

    /// The usage flags the image was created with.
    pub fn usage(&self) -> vk::ImageUsageFlags {
        self.usage
    }

    /// The memory bound to the image, or `None` for a sparse image.
    pub fn memory(&self) -> Option<&MemoryBlock> {
        self.memory.block()
    }

    /// The bound memory, refusing a sparse image.
    pub(crate) fn bound_memory(&self) -> Result<&MemoryBlock, VulkanError> {
        self.memory.bound()
    }

    /// A sparse image's blocks, or `None` for an image bound whole.
    pub fn sparse(&self) -> Option<&SparseMemory> {
        self.memory.sparse()
    }

    /// The device the image belongs to.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        self.memory.device()
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no view or list uses the image;
        // its memory is freed after this, when the field drops.
        unsafe { self.device().raw().destroy_image(self.raw, None) };
    }
}

/// Every mip level and layer of `image`, with all of its format's aspects.
pub fn full_range(image: &Image) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(aspects(image.format))
        .base_mip_level(0)
        .level_count(image.mip_levels)
        .base_array_layer(0)
        .layer_count(image.array_layers)
}

pub(crate) fn check_support(
    allocator: &MemoryAllocator,
    desc: &ImageDesc<'_>,
) -> Result<(), VulkanError> {
    let info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(desc.format)
        .ty(desc.image_type)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(desc.usage)
        .flags(desc.flags);
    let unsupported = |reason| ImageError::Unsupported {
        format: desc.format,
        reason,
    };
    let Some(limits) = image_format_properties(allocator.device(), &info)? else {
        return Err(unsupported("this type, usage and flags are unsupported").into());
    };
    check_limits(desc, &limits)
}

/// Checks `desc` fits the `limits` the device reported for its format.
fn check_limits(
    desc: &ImageDesc<'_>,
    limits: &vk::ImageFormatProperties,
) -> Result<(), VulkanError> {
    let unsupported = |reason| ImageError::Unsupported {
        format: desc.format,
        reason,
    };
    let extent = desc.extent;
    let max = limits.max_extent;
    let checks = [
        (
            desc.mip_levels <= limits.max_mip_levels,
            "too many mip levels",
        ),
        (
            desc.array_layers <= limits.max_array_layers,
            "too many array layers",
        ),
        (
            limits.sample_counts.contains(desc.samples),
            "unsupported sample count",
        ),
        (
            extent.width <= max.width && extent.height <= max.height && extent.depth <= max.depth,
            "extent too large",
        ),
    ];
    match checks.iter().find(|(ok, _)| !ok) {
        Some((_, reason)) => Err(unsupported(reason).into()),
        None => Ok(()),
    }
}

fn bind_memory(
    allocator: &Arc<MemoryAllocator>,
    image: vk::Image,
    desc: &ImageDesc<'_>,
    allocate: impl FnOnce(&AllocationRequest<'_>) -> Result<MemoryBlock, VulkanError>,
) -> Result<MemoryBlock, VulkanError> {
    let device = allocator.device();
    let (requirements, dedicated) = requirements(device.raw(), image);
    let usage = if desc
        .usage
        .contains(vk::ImageUsageFlags::TRANSIENT_ATTACHMENT)
    {
        MemoryUsage::LazilyAllocated
    } else {
        MemoryUsage::DeviceLocal
    };
    let memory = allocate(&AllocationRequest {
        name: desc.name,
        requirements,
        dedicated,
        usage,
        lifetime: desc.lifetime,
        priority: desc.priority,
        target: MemoryTarget::Image(image),
        device_address: false,
    })?;
    let bind = vk::BindImageMemoryInfo::default()
        .image(image)
        .memory(memory.memory())
        .memory_offset(memory.offset());
    // SAFETY: the memory was allocated for this image's requirements.
    unsafe { device.raw().bind_image_memory2(&[bind]) }.during("vkBindImageMemory2")?;
    // SAFETY: the image belongs to this device.
    unsafe { device.set_object_name(image, desc.name) }?;
    Ok(memory)
}

fn requirements(
    device: &ash::Device,
    image: vk::Image,
) -> (vk::MemoryRequirements, DedicatedRequirements) {
    let info = vk::ImageMemoryRequirementsInfo2::default().image(image);
    let mut dedicated = vk::MemoryDedicatedRequirements::default();
    let mut requirements = vk::MemoryRequirements2::default().push_next(&mut dedicated);
    // SAFETY: the image belongs to this device and isn't disjoint.
    unsafe { device.get_image_memory_requirements2(&info, &mut requirements) };
    let memory_requirements = requirements.memory_requirements;
    let dedicated = DedicatedRequirements {
        prefers: dedicated.prefers_dedicated_allocation == vk::TRUE,
        requires: dedicated.requires_dedicated_allocation == vk::TRUE,
    };
    (memory_requirements, dedicated)
}
