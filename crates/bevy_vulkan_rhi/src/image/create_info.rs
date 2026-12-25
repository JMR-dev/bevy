//! The `VkImageCreateInfo` an [`ImageDesc`] stands for.

use ash::vk;

use super::ImageDesc;
use crate::video::profile::{codec_infos, profile_infos};

/// How an image's texels are laid out in memory.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Tiling<'a> {
    /// The driver's own layout.
    Optimal,
    /// One of these DRM format modifiers, as the driver picks.
    Modifiers(&'a [u64]),
    /// This modifier with these plane layouts, as an import names them.
    #[cfg_attr(not(unix), expect(dead_code, reason = "only Unix imports dma-bufs"))]
    Explicit {
        modifier: u64,
        planes: &'a [vk::SubresourceLayout],
    },
}

impl Tiling<'_> {
    /// The Vulkan tiling.
    pub(super) fn raw(self) -> vk::ImageTiling {
        match self {
            Self::Optimal => vk::ImageTiling::OPTIMAL,
            Self::Modifiers(_) | Self::Explicit { .. } => vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT,
        }
    }
}

fn base_info(desc: &ImageDesc<'_>, tiling: Tiling<'_>) -> vk::ImageCreateInfo<'static> {
    vk::ImageCreateInfo::default()
        .flags(desc.flags)
        .image_type(desc.image_type)
        .format(desc.format)
        .extent(desc.extent)
        .mip_levels(desc.mip_levels)
        .array_layers(desc.array_layers)
        .samples(desc.samples)
        .tiling(tiling.raw())
        .usage(desc.usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
}

/// Calls `use_info` with the create info for `desc` with `tiling`, whose
/// memory may use the `external` handle types. The info points at structs
/// that live only as long as the call.
pub(crate) fn with_create_info<R>(
    desc: &ImageDesc<'_>,
    tiling: Tiling<'_>,
    external: vk::ExternalMemoryHandleTypeFlags,
    use_info: impl FnOnce(&vk::ImageCreateInfo<'_>) -> R,
) -> R {
    let mut format_list = vk::ImageFormatListCreateInfo::default().view_formats(desc.view_formats);
    let mut external_info = vk::ExternalMemoryImageCreateInfo::default().handle_types(external);
    let mut modifier_list = vk::ImageDrmFormatModifierListCreateInfoEXT::default();
    let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default();
    let mut codecs = codec_infos(desc.video_profiles);
    let profiles = profile_infos(desc.video_profiles, &mut codecs);
    let mut profile_list = vk::VideoProfileListInfoKHR::default().profiles(&profiles);
    let mut optical_flow =
        vk::OpticalFlowImageFormatInfoNV::default().usage(desc.optical_flow_usage);
    let mut info = base_info(desc, tiling);
    match tiling {
        Tiling::Optimal => {}
        Tiling::Modifiers(modifiers) => {
            modifier_list = modifier_list.drm_format_modifiers(modifiers);
            info = info.push_next(&mut modifier_list);
        }
        Tiling::Explicit { modifier, planes } => {
            explicit = explicit.drm_format_modifier(modifier).plane_layouts(planes);
            info = info.push_next(&mut explicit);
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
    use_info(&info)
}
