//! Video sessions: made for one profile and queue family, with every
//! memory binding allocated and bound before the session is returned.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::capabilities::{
    family_video, picture_offset_granularity, video_capabilities, video_fns, video_formats,
};
use super::picture_rules::{check_picture, PictureNeeds};
use super::profile::{codec_infos, profile_infos};
use super::rules::{
    check_bitstream, check_coded_extent, check_session, check_session_flags, check_setup,
    session_memory_usage, Bitstream,
};
use super::{VideoCapabilities, VideoPicture, VideoProfile, VideoSessionDesc};
use crate::buffer::Buffer;
use crate::commands::{CommandError, QueueTimeline};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::memory::{
    AllocationRequest, DedicatedRequirements, Lifetime, MemoryAllocator, MemoryBlock, MemoryError,
    MemoryTarget,
};
use crate::two_call::enumerate;

/// What an operation uses a picture for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PictureRole {
    /// A decode's output or an encode's source.
    Coded,
    /// A picture for a DPB slot.
    Reference,
}

impl PictureRole {
    /// The image usage the role needs in a session that decodes or
    /// doesn't, with its name.
    fn usage(self, decodes: bool) -> (vk::ImageUsageFlags, &'static str) {
        use vk::ImageUsageFlags as U;
        match (self, decodes) {
            (Self::Coded, true) => (U::VIDEO_DECODE_DST_KHR, "VIDEO_DECODE_DST_KHR"),
            (Self::Coded, false) => (U::VIDEO_ENCODE_SRC_KHR, "VIDEO_ENCODE_SRC_KHR"),
            (Self::Reference, true) => (U::VIDEO_DECODE_DPB_KHR, "VIDEO_DECODE_DPB_KHR"),
            (Self::Reference, false) => (U::VIDEO_ENCODE_DPB_KHR, "VIDEO_ENCODE_DPB_KHR"),
        }
    }
}

/// A video session, which owns the memory bound to it.
#[derive(Debug)]
pub struct VideoSession {
    raw: vk::VideoSessionKHR,
    profile: VideoProfile,
    family: u32,
    max_dpb_slots: u32,
    min_coded_extent: vk::Extent2D,
    max_coded_extent: vk::Extent2D,
    capabilities: VideoCapabilities,
    inline_queries: bool,
    picture_format: vk::Format,
    reference_picture_format: vk::Format,
    picture_offset_granularity: vk::Offset2D,
    _memory: Vec<MemoryBlock>,
    device: Arc<DeviceShared>,
}

impl VideoSession {
    /// Makes a session for `timeline`'s queue family after checking
    /// `desc` against the profile's capabilities and formats, then
    /// allocates and binds all of its memory from `allocator`.
    pub fn new(
        allocator: &Arc<MemoryAllocator>,
        timeline: &QueueTimeline,
        desc: &VideoSessionDesc<'_>,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        let refusal = CommandError::Invalid("the allocator and timeline are for different devices");
        device.require_same(timeline.device(), refusal)?;
        let fns = video_fns(device)?;
        let caps = video_capabilities(device, &desc.profile)?;
        check_session(desc, &caps)?;
        let features = device.enabled_features();
        check_session_flags(desc, &caps, |feature| features.is_on(feature))?;
        let family = timeline.queue().slot().family;
        check_family(device, family, &desc.profile)?;
        check_formats(device, desc)?;
        let picture_offset_granularity = picture_offset_granularity(device, &desc.profile)?;
        let raw = create(device, fns, desc, &caps, family)?;
        let memory = match bind_memory(allocator, fns, raw, desc.name) {
            Ok(memory) => memory,
            Err(error) => {
                // SAFETY: the session was just made and nothing uses it.
                unsafe {
                    (fns.destroy_video_session_khr)(device.raw().handle(), raw, core::ptr::null());
                };
                return Err(error);
            }
        };
        let session = Arc::new(Self {
            raw,
            profile: desc.profile,
            family,
            max_dpb_slots: desc.max_dpb_slots,
            min_coded_extent: caps.min_coded_extent,
            max_coded_extent: desc.max_coded_extent,
            capabilities: caps,
            inline_queries: desc
                .flags
                .contains(vk::VideoSessionCreateFlagsKHR::INLINE_QUERIES),
            picture_format: desc.picture_format,
            reference_picture_format: desc.reference_picture_format,
            picture_offset_granularity,
            _memory: memory,
            device: device.clone(),
        });
        // SAFETY: the session was just made on this device.
        unsafe { device.set_object_name(raw, desc.name) }?;
        Ok(session)
    }

    /// The `VkVideoSessionKHR`.
    pub fn raw(&self) -> vk::VideoSessionKHR {
        self.raw
    }

    /// The profile it codes.
    pub fn profile(&self) -> VideoProfile {
        self.profile
    }

    /// The queue family it was made for.
    pub fn family(&self) -> u32 {
        self.family
    }

    /// Its DPB slot count.
    pub fn max_dpb_slots(&self) -> u32 {
        self.max_dpb_slots
    }

    /// The smallest and largest coded extents its pictures may have.
    pub fn coded_extents(&self) -> (vk::Extent2D, vk::Extent2D) {
        (self.min_coded_extent, self.max_coded_extent)
    }

    /// What the device can do with its profile.
    pub fn capabilities(&self) -> &VideoCapabilities {
        &self.capabilities
    }

    /// Whether it was made for inline queries, so none begin in its scopes.
    pub(crate) fn inline_queries(&self) -> bool {
        self.inline_queries
    }

    /// Checks `range` bytes of `buffer` from `offset` make a bitstream the
    /// profile's alignments allow.
    pub(crate) fn check_bitstream(
        &self,
        buffer: &Buffer,
        offset: u64,
        range: u64,
    ) -> Result<(), CommandError> {
        check_bitstream(&Bitstream {
            offset,
            range,
            buffer_size: buffer.size(),
            offset_alignment: self.capabilities.min_bitstream_buffer_offset_alignment,
            size_alignment: self.capabilities.min_bitstream_buffer_size_alignment,
        })
    }

    /// Checks a picture's coded extent is one the session codes.
    pub(crate) fn check_coded_extent(&self, extent: vk::Extent2D) -> Result<(), CommandError> {
        check_coded_extent(extent, self.min_coded_extent, self.max_coded_extent)
    }

    /// Checks a picture lies in its view, and that the view has the
    /// format and usage the session needs for `role`.
    pub(crate) fn check_picture(
        &self,
        role: PictureRole,
        picture: &VideoPicture<'_>,
    ) -> Result<(), CommandError> {
        let refusal = CommandError::Invalid("the picture is from another device");
        let pictured = picture.view.image();
        self.device.require_same(pictured.device(), refusal)?;
        let format = match role {
            PictureRole::Coded => self.picture_format,
            PictureRole::Reference => self.reference_picture_format,
        };
        let needs = PictureNeeds {
            format,
            usage: role.usage(self.profile.codec.is_decode()),
            offset_granularity: self.picture_offset_granularity,
        };
        check_picture(&picture.viewed(), &needs)
    }

    /// Checks an operation's setup slot index and picture, `None` when it
    /// sets none up, against the session's DPB slots and extents.
    pub(crate) fn check_setup(
        &self,
        setup: Option<(u32, &VideoPicture<'_>)>,
    ) -> Result<(), CommandError> {
        check_setup(setup.map(|(index, _)| index), self.max_dpb_slots)?;
        match setup {
            Some((_, picture)) => {
                self.check_coded_extent(picture.coded_extent)?;
                self.check_picture(PictureRole::Reference, picture)
            }
            None => Ok(()),
        }
    }

    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }
}

impl Drop for VideoSession {
    fn drop(&mut self) {
        if let Ok(fns) = video_fns(&self.device) {
            // SAFETY: the last `Arc` is gone, and parameters and command
            // lists retain their session, so nothing uses it. Its memory
            // is freed after this, when the blocks drop.
            unsafe {
                (fns.destroy_video_session_khr)(
                    self.device.raw().handle(),
                    self.raw,
                    core::ptr::null(),
                );
            }
        }
    }
}

/// Checks the family's queues perform the profile's codec operation.
fn check_family(
    device: &DeviceShared,
    family: u32,
    profile: &VideoProfile,
) -> Result<(), CommandError> {
    if family_video(device, family)
        .operations
        .contains(profile.codec.operation())
    {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "sessions are made for a queue family that codes their profile",
        ))
    }
}

/// Checks the picture and reference formats are ones the profile takes
/// for those uses.
fn check_formats(device: &DeviceShared, desc: &VideoSessionDesc<'_>) -> Result<(), VulkanError> {
    let decodes = desc.profile.codec.is_decode();
    let (picture_usage, _) = PictureRole::Coded.usage(decodes);
    let (reference_usage, _) = PictureRole::Reference.usage(decodes);
    let mut uses = alloc::vec![(picture_usage, desc.picture_format)];
    if desc.max_active_reference_pictures > 0 {
        uses.push((reference_usage, desc.reference_picture_format));
    }
    for (usage, format) in uses {
        let listed = video_formats(device, &[desc.profile], usage)?;
        if !listed.iter().any(|entry| entry.format == format) {
            return Err(CommandError::Invalid(
                "session formats are ones the profile takes for their use",
            )
            .into());
        }
    }
    Ok(())
}

fn create(
    device: &DeviceShared,
    fns: &ash::khr::video_queue::DeviceFn,
    desc: &VideoSessionDesc<'_>,
    caps: &VideoCapabilities,
    family: u32,
) -> Result<vk::VideoSessionKHR, VulkanError> {
    let profiles = [desc.profile];
    let mut codecs = codec_infos(&profiles);
    let infos = profile_infos(&profiles, &mut codecs);
    let info = vk::VideoSessionCreateInfoKHR::default()
        .queue_family_index(family)
        .flags(desc.flags)
        .video_profile(&infos[0])
        .picture_format(desc.picture_format)
        .max_coded_extent(desc.max_coded_extent)
        .reference_picture_format(desc.reference_picture_format)
        .max_dpb_slots(desc.max_dpb_slots)
        .max_active_reference_pictures(desc.max_active_reference_pictures)
        .std_header_version(&caps.std_header_version);
    let mut raw = vk::VideoSessionKHR::null();
    // SAFETY: the extensions are on and `info` is checked against the
    // features, the profile's capabilities, formats and the queue family.
    unsafe {
        (fns.create_video_session_khr)(device.raw().handle(), &info, core::ptr::null(), &mut raw)
    }
    .result()
    .during("vkCreateVideoSessionKHR")?;
    Ok(raw)
}

/// The property flags of each of the device's memory types, in order.
fn memory_type_flags(device: &DeviceShared) -> Vec<vk::MemoryPropertyFlags> {
    // SAFETY: the physical device belongs to the device's instance.
    let properties = unsafe {
        device
            .instance
            .instance
            .get_physical_device_memory_properties(device.physical_device())
    };
    properties
        .memory_types_as_slice()
        .iter()
        .map(|memory_type| memory_type.property_flags)
        .collect()
}

/// Allocates memory for each of the session's bindings, where the
/// binding's memory types allow, and binds it all.
fn bind_memory(
    allocator: &Arc<MemoryAllocator>,
    fns: &ash::khr::video_queue::DeviceFn,
    session: vk::VideoSessionKHR,
    name: &str,
) -> Result<Vec<MemoryBlock>, VulkanError> {
    let device = allocator.device().raw().handle();
    let get = fns.get_video_session_memory_requirements_khr;
    let requirements = enumerate(
        "vkGetVideoSessionMemoryRequirementsKHR",
        |count, entries: *mut vk::VideoSessionMemoryRequirementsKHR<'static>| {
            // SAFETY: the session is alive, and `entries` is null or holds
            // `count` entries.
            unsafe { get(device, session, count, entries) }
        },
    )?;
    if requirements.is_empty() {
        // Vulkan refuses to bind an empty list.
        return Ok(Vec::new());
    }
    let types = memory_type_flags(allocator.device());
    let mut blocks = Vec::with_capacity(requirements.len());
    for requirement in &requirements {
        let allowed = requirement.memory_requirements.memory_type_bits;
        // The weakest kind of memory the choice falls back to.
        let fallback = MemoryError::NoMemoryType(vk::MemoryPropertyFlags::HOST_VISIBLE);
        let usage = session_memory_usage(allowed, &types).ok_or(fallback)?;
        let request = AllocationRequest {
            name,
            requirements: requirement.memory_requirements,
            dedicated: DedicatedRequirements::default(),
            usage,
            lifetime: Lifetime::General,
            priority: None,
            target: MemoryTarget::VideoSession,
            device_address: false,
        };
        blocks.push(allocator.allocate(&request)?);
    }
    let binds: Vec<_> = requirements
        .iter()
        .zip(&blocks)
        .map(|(requirement, block)| {
            vk::BindVideoSessionMemoryInfoKHR::default()
                .memory_bind_index(requirement.memory_bind_index)
                .memory(block.memory())
                .memory_offset(block.offset())
                .memory_size(requirement.memory_requirements.size)
        })
        .collect();
    let count = u32::try_from(binds.len()).unwrap_or(u32::MAX);
    // SAFETY: each binding gets memory allocated to its requirements, and
    // the session is bound once, before any use.
    unsafe { (fns.bind_video_session_memory_khr)(device, session, count, binds.as_ptr()) }
        .result()
        .during("vkBindVideoSessionMemoryKHR")?;
    Ok(blocks)
}
