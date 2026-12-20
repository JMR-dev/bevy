//! Command pools: one per thread per queue, recycled once their lists finish.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::recorder::CommandRecorder;
use super::{CommandError, QueueTimeline};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// The `VkCommandPool`, shared with every list recorded from it so the pool
/// outlives them; the last one to go destroys it.
#[derive(Debug)]
pub(super) struct PoolShared {
    pub raw: vk::CommandPool,
    /// The timeline this pool's lists must be submitted on.
    pub timeline_semaphore: vk::Semaphore,
    pub device: Arc<DeviceShared>,
}

impl Drop for PoolShared {
    fn drop(&mut self) {
        // SAFETY: every list from the pool held this `Arc`, so none is left
        // to record or run; destroying the pool frees its command buffers.
        unsafe { self.device.raw().destroy_command_pool(self.raw, None) };
    }
}

/// Command buffers for one queue, recorded by one thread at a time.
///
/// Recording needs `&mut self`, which gives Vulkan's external
/// synchronization of the pool for free. [`Self::reset`] recycles every
/// command buffer once no list from the pool is alive.
#[derive(Debug)]
pub struct CommandPool {
    shared: Arc<PoolShared>,
    free: Vec<vk::CommandBuffer>,
    used: Vec<vk::CommandBuffer>,
    timeline: Arc<QueueTimeline>,
}

impl CommandPool {
    /// Creates a pool for lists submitted on `timeline`.
    pub fn new(timeline: &Arc<QueueTimeline>, name: &str) -> Result<Self, VulkanError> {
        let device = timeline.device();
        let info = vk::CommandPoolCreateInfo::default()
            .flags(vk::CommandPoolCreateFlags::TRANSIENT)
            .queue_family_index(timeline.queue().slot().family);
        // SAFETY: plain object creation on a live device.
        let raw = unsafe { device.raw().create_command_pool(&info, None) }
            .during("vkCreateCommandPool")?;
        let shared = Arc::new(PoolShared {
            raw,
            timeline_semaphore: timeline.semaphore(),
            device: device.clone(),
        });
        // SAFETY: the pool belongs to this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(Self {
            shared,
            free: Vec::new(),
            used: Vec::new(),
            timeline: timeline.clone(),
        })
    }

    /// Starts recording a one-time-submit command list.
    pub fn begin(&mut self) -> Result<CommandRecorder<'_>, VulkanError> {
        let raw = match self.free.pop() {
            Some(raw) => raw,
            None => self.allocate()?,
        };
        self.used.push(raw);
        let info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: the buffer is in the initial state: fresh, or reset with the
        // pool; `&mut self` keeps other threads off the pool.
        unsafe { self.shared.device.raw().begin_command_buffer(raw, &info) }
            .during("vkBeginCommandBuffer")?;
        Ok(CommandRecorder::new(raw, &self.shared))
    }

    /// Recycles every command buffer, after releasing finished submissions.
    /// Fails while a list from the pool is still recorded or in flight.
    pub fn reset(&mut self) -> Result<(), VulkanError> {
        self.timeline.maintain(usize::MAX);
        // Lists and pending submissions hold clones; only this pool's is left
        // once all are gone, and no new clone can appear behind `&mut self`.
        if Arc::strong_count(&self.shared) > 1 {
            return Err(CommandError::PoolBusy.into());
        }
        // SAFETY: no list from the pool is alive, so none is pending.
        unsafe {
            self.shared
                .device
                .raw()
                .reset_command_pool(self.shared.raw, vk::CommandPoolResetFlags::empty())
        }
        .during("vkResetCommandPool")?;
        self.free.append(&mut self.used);
        Ok(())
    }

    fn allocate(&self) -> Result<vk::CommandBuffer, VulkanError> {
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.shared.raw)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY: the pool is alive and only this thread uses it.
        let buffers = unsafe { self.shared.device.raw().allocate_command_buffers(&info) }
            .during("vkAllocateCommandBuffers")?;
        Ok(buffers[0])
    }
}
