//! Images, their views, and format queries.

mod buffer_region_rules;
#[cfg(test)]
mod buffer_region_rules_tests;
mod create_info;
#[expect(unsafe_code, reason = "queries DRM format modifiers and plane layouts")]
mod drm;
mod drm_rules;
#[cfg(test)]
mod drm_rules_tests;
mod flag_rules;
#[cfg(test)]
mod flag_rules_tests;
#[expect(unsafe_code, reason = "queries what the device's formats support")]
pub mod format;
mod format_class;
#[expect(unsafe_code, reason = "copies between host memory and images")]
mod host_copy;
mod host_copy_rules;
#[cfg(test)]
mod host_copy_rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "copies between host memory and images")]
mod host_copy_tests;
mod image_region_rules;
#[cfg(test)]
mod image_region_rules_tests;
#[expect(unsafe_code, reason = "queries image view handles and addresses")]
mod nvx_handle;
#[cfg(test)]
mod nvx_handle_tests;
mod range_rules;
mod region_rules;
#[cfg(test)]
mod region_rules_tests;
mod shape_rules;
#[cfg(test)]
mod shape_rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits work on images")]
mod tests;
mod transfer_rules;
#[cfg(test)]
mod transfer_rules_tests;
mod usage_rules;
#[cfg(test)]
mod usage_rules_tests;
#[cfg(test)]
mod usage_tests;
#[expect(unsafe_code, reason = "creates, names and destroys image views")]
mod view;
mod view_rules;
#[cfg(test)]
mod view_rules_tests;

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

pub(crate) use self::create_info::{with_create_info, Tiling};
pub(crate) use self::drm::all_features;
pub use self::drm::drm_format_modifiers;
#[cfg(unix)]
pub(crate) use self::drm::{modifier_support, offered};
#[cfg(unix)]
pub(crate) use self::drm_rules::check_planes;
pub use self::drm_rules::{DrmModifier, PlaneError};
use self::flag_rules::check_enabled;
pub(crate) use self::format::aspects;
use self::format::image_format_properties;
pub use self::host_copy::HostImageRegion;
pub(crate) use self::range_rules::has_aspect;
pub(crate) use self::shape_rules::SPARSE_FLAGS;
use self::shape_rules::{check_shape, check_whole_flags};
pub(crate) use self::transfer_rules::{check_blit, check_copy, check_resolve, filter_feature};
use self::usage_rules::check_usage_fits;
pub(crate) use self::usage_rules::unmet_usage;
pub use self::view::{ImageView, ImageViewDesc};
use self::view_rules::ImageFacts;
use crate::capabilities::capability::Feature;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::memory::{
    AllocationRequest, Lifetime, MemoryAllocator, MemoryBlock, MemoryTarget, MemoryUsage,
    ResourceRequirements,
};
use crate::sparse::{Backing, SparseMemory};
use crate::video::capabilities::check_image_profiles;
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
    /// Formats views may use, for `MUTABLE_FORMAT` images; empty for any
    /// compatible with the image's or, for a view of one plane, the
    /// plane's. Images tiled by a DRM format modifier must list them.
    pub view_formats: &'a [vk::Format],
    /// How long the image is expected to live.
    pub lifetime: Lifetime,
    /// Memory priority from 0 to 1, applied to dedicated allocations.
    pub priority: Option<f32>,
    /// How an optical flow session uses the image, if one does: see
    /// [`crate::optical_flow::optical_flow_formats`].
    pub optical_flow_usage: vk::OpticalFlowUsageFlagsNV,
    /// The video profiles the image is for, as a picture or DPB slot, one
    /// at most to decode with; empty for images video doesn't use.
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
    flags: vk::ImageCreateFlags,
    /// The only formats views may use; empty for any that fit the flags.
    view_formats: Vec<vk::Format>,
    tiling: vk::ImageTiling,
    memory: Backing,
}

impl Image {
    /// Checks the description against the device, then creates the image,
    /// allocates its memory and binds the two.
    pub fn new(
        allocator: &Arc<MemoryAllocator>,
        desc: &ImageDesc<'_>,
    ) -> Result<Arc<Self>, VulkanError> {
        check_whole(allocator.device(), desc)?;
        check_support(allocator, desc)?;
        let none = vk::ExternalMemoryHandleTypeFlags::empty();
        Self::create(allocator, desc, Tiling::Optimal, none, |request| {
            allocator.allocate(request)
        })
    }

    /// Creates an image with `tiling`, whose memory may use the `external`
    /// handle types, allocates its memory with `allocate` and binds the two.
    /// The caller checked the description against the device.
    #[expect(unsafe_code, reason = "destroys an image that got no memory")]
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
            flags: desc.flags,
            view_formats: desc.view_formats.to_vec(),
            memory,
        })
    }

    /// Makes an image from `desc` with `tiling` and no memory bound yet,
    /// whose memory may use the `external` handle types.
    #[expect(unsafe_code, reason = "creates an image")]
    pub(crate) fn create_raw(
        device: &DeviceShared,
        desc: &ImageDesc<'_>,
        tiling: Tiling<'_>,
        external: vk::ExternalMemoryHandleTypeFlags,
    ) -> Result<vk::Image, VulkanError> {
        check_image_profiles(device, desc.usage, desc.flags, desc.video_profiles)?;
        with_create_info(desc, tiling, external, |info| {
            // SAFETY: the caller checked the description, tiling and handle
            // types against the device.
            unsafe { device.raw().create_image(info, None) }.during("vkCreateImage")
        })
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

    /// The flags the image was created with.
    pub(crate) fn flags(&self) -> vk::ImageCreateFlags {
        self.flags
    }

    /// What views, clears and host copies of the image have to fit.
    fn facts(&self) -> ImageFacts<'_> {
        ImageFacts {
            image_type: self.image_type,
            format: self.format,
            extent: self.extent,
            mip_levels: self.mip_levels,
            array_layers: self.array_layers,
            samples: self.samples,
            usage: self.usage,
            flags: self.flags,
            view_formats: &self.view_formats,
        }
    }

    /// The memory bound to the image, or `None` for a sparse image.
    pub fn memory(&self) -> Option<&MemoryBlock> {
        self.memory.block()
    }

    /// The bound memory, refusing a sparse image.
    #[cfg(unix)]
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

#[expect(unsafe_code, reason = "destroys the image")]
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

/// Checks `desc`'s flags suit an image `device` binds to memory whole.
pub(crate) fn check_whole(device: &DeviceShared, desc: &ImageDesc<'_>) -> Result<(), ImageError> {
    let protected_memory = device.has(Feature::PROTECTED_MEMORY);
    check_whole_flags(desc.flags, protected_memory)
}

/// Checks `desc`'s usages fit it, and `device` has on what they and its flags
/// need.
fn check_usage(device: &DeviceShared, desc: &ImageDesc<'_>) -> Result<(), ImageError> {
    check_enabled(desc.flags, |needed| device.has(needed))?;
    let multisampled_storage = device.has(Feature::SHADER_STORAGE_IMAGE_MULTISAMPLE);
    match unmet_usage(desc.usage, |feature| device.has(feature)) {
        Some(gated) => Err(ImageError::Invalid(gated.reason)),
        None => check_usage_fits(desc, multisampled_storage),
    }
}

/// Checks `device` can make `desc`, tiled optimally.
pub(crate) fn check_support(
    allocator: &MemoryAllocator,
    desc: &ImageDesc<'_>,
) -> Result<(), VulkanError> {
    check_usage(allocator.device(), desc)?;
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

/// Checks `desc` fits itself and the `limits` the device reported for its
/// format.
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
        None => Ok(check_shape(desc)?),
    }
}

#[expect(unsafe_code, reason = "queries, binds and names the image")]
fn bind_memory(
    allocator: &Arc<MemoryAllocator>,
    image: vk::Image,
    desc: &ImageDesc<'_>,
    allocate: impl FnOnce(&AllocationRequest<'_>) -> Result<MemoryBlock, VulkanError>,
) -> Result<MemoryBlock, VulkanError> {
    let device = allocator.device();
    let info = vk::ImageMemoryRequirementsInfo2::default().image(image);
    let needs = ResourceRequirements::from_query(|out| {
        // SAFETY: the image belongs to this device, and `check_shape` refused
        // disjoint ones.
        unsafe { device.raw().get_image_memory_requirements2(&info, out) };
    });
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
        requirements: needs.memory,
        dedicated: needs.dedicated,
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
