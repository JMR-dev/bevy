//! NVIDIA's indirect memory copies (`VK_NV_copy_memory_indirect`): the
//! GPU reads what to copy from a buffer of copy commands.

use alloc::sync::Arc;

use ash::vk;

use super::indirect_rules::check_args;
use super::nv_copy_rules::{
    check_copy_commands, check_copy_queue, check_image_targets, check_target_queue, ImageBounds,
    COPY_MEMORY, COPY_MEMORY_TO_IMAGE,
};
use super::{CommandError, CommandRecorder};
use crate::buffer::Buffer;
use crate::capabilities::capability::Feature;
use crate::device::extension_properties;
use crate::error::VulkanError;
use crate::image::{aspects, Image};

impl CommandRecorder<'_> {
    /// Copies memory as `count` `VkCopyMemoryIndirectCommandNV`s say,
    /// read `stride` bytes apart from `offset` in `commands`, which is
    /// retained.
    ///
    /// # Safety
    ///
    /// Each command names ranges of live memory, with addresses and size
    /// on 4 bytes, that stay alive until the list completes, and barriers
    /// order other work on them around the copies' transfer writes.
    ///
    /// GPU writes to `commands` must be ordered before the copies as
    /// [`crate::barrier::Access::General`]: Vulkan 1.3.281 names no
    /// narrower stage that reads the commands.
    pub unsafe fn copy_memory_indirect(
        &mut self,
        commands: &Arc<Buffer>,
        offset: u64,
        count: u32,
        stride: u32,
    ) -> Result<(), VulkanError> {
        let fns = self.indirect_copy_fns()?;
        let address = self.check_commands(commands, offset, count, stride, COPY_MEMORY)?;
        // SAFETY: the extension and queue are checked, the commands lie in
        // the retained buffer, and the caller vouches for their contents.
        unsafe { fns.cmd_copy_memory_indirect(self.raw(), address, count, stride) };
        self.track_buffer(commands);
        Ok(())
    }

    /// Copies memory into `image`, one `VkCopyMemoryToImageIndirectCommandNV`
    /// per target in `targets`, read `stride` bytes apart from `offset` in
    /// `commands`. A target's layers are slices if the image is 3D. The buffer
    /// and image are retained.
    ///
    /// # Safety
    ///
    /// Each command's source is live memory that stays alive until the
    /// list completes, its region matches its target, and the image is in
    /// `layout`, ordered around the copies' transfer writes. GPU writes to
    /// `commands` must be ordered before the copies as for
    /// [`Self::copy_memory_indirect`].
    pub unsafe fn copy_memory_to_image_indirect(
        &mut self,
        commands: &Arc<Buffer>,
        offset: u64,
        stride: u32,
        image: &Arc<Image>,
        layout: vk::ImageLayout,
        targets: &[vk::ImageSubresourceLayers],
    ) -> Result<(), VulkanError> {
        let fns = self.indirect_copy_fns()?;
        let count = u32::try_from(targets.len()).unwrap_or(u32::MAX);
        let address = self.check_commands(commands, offset, count, stride, COPY_MEMORY_TO_IMAGE)?;
        self.require_image_usage(image, vk::ImageUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        let bounds = ImageBounds {
            image_type: image.image_type(),
            depth: image.extent().depth,
            mip_levels: image.mip_levels(),
            array_layers: image.array_layers(),
            aspects: aspects(image.format()),
            samples: image.samples(),
            flags: image.flags(),
        };
        check_image_targets(targets, layout, &bounds)?;
        check_target_queue(targets, self.queue_flags())?;
        // SAFETY: the extension, queue, commands, image and targets are
        // checked and retained; the caller vouches for the sources.
        unsafe {
            fns.cmd_copy_memory_to_image_indirect(
                self.raw(),
                address,
                stride,
                image.raw(),
                layout,
                targets,
            );
        }
        self.track_buffer(commands);
        self.retain(image.clone());
        Ok(())
    }

    fn indirect_copy_fns(&self) -> Result<ash::nv::copy_memory_indirect::Device, CommandError> {
        self.require_feature(Feature::INDIRECT_COPY)
            .map_err(|_| CommandError::NeedsExtension("VK_NV_copy_memory_indirect"))?;
        let fns = self
            .device_shared()
            .extension_fns
            .copy_memory_indirect
            .clone()
            .ok_or(CommandError::NeedsExtension("VK_NV_copy_memory_indirect"))?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("indirect copies"));
        }
        self.outside_video_coding()?;
        Ok(fns)
    }

    /// Checks `count` commands of `size` bytes fit `commands` from
    /// `offset`, and this queue may copy; returns the first one's address.
    fn check_commands(
        &self,
        commands: &Buffer,
        offset: u64,
        count: u32,
        stride: u32,
        size: u32,
    ) -> Result<vk::DeviceAddress, VulkanError> {
        self.require_own_buffer(commands)?;
        let span = u64::from(count.saturating_sub(1)) * u64::from(stride) + u64::from(size);
        check_args(offset, span, commands.size())?;
        let address = commands.device_address()? + offset;
        check_copy_commands(address, stride, size)?;
        let device = self.device_shared();
        let supported = extension_properties::<vk::PhysicalDeviceCopyMemoryIndirectPropertiesNV>(
            device,
            ash::nv::copy_memory_indirect::NAME,
        )
        .map_or(vk::QueueFlags::empty(), |properties| {
            properties.supported_queues
        });
        check_copy_queue(supported, device.queue_family_flags(self.family()))?;
        Ok(address)
    }
}
