//! Buffers that hold video bitstreams, made for the profiles they serve.

use alloc::sync::Arc;

use super::capabilities::check_codec;
use super::rules::check_video_buffer;
use super::VideoProfile;
use crate::buffer::{Buffer, BufferDesc};
use crate::error::VulkanError;
use crate::memory::MemoryAllocator;

impl Buffer {
    /// Creates a buffer for decoding or encoding with `profiles`: its
    /// usage includes a video bitstream usage, and `profiles` a profile
    /// for each operation that usage names, one at most to decode with.
    pub fn for_video(
        allocator: &Arc<MemoryAllocator>,
        desc: &BufferDesc<'_>,
        profiles: &[VideoProfile],
    ) -> Result<Arc<Self>, VulkanError> {
        check_video_buffer(desc.usage, profiles)?;
        for profile in profiles {
            check_codec(allocator.device(), profile)?;
        }
        let none = ash::vk::ExternalMemoryHandleTypeFlags::empty();
        Self::create(allocator, desc, none, profiles, |request| {
            allocator.allocate(request)
        })
    }
}
