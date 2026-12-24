//! Command pools: one per thread per queue, recycled once their lists finish.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::recorder::CommandRecorder;
use super::secondary::ListKind;
use super::timeline::TimelineId;
use super::{CommandError, QueueTimeline};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::query::{timestamp_clock, TimestampClock};

/// The `VkCommandPool`, shared with every list recorded from it so the pool
/// outlives them; the last one to go destroys it.
#[derive(Debug)]
pub(super) struct PoolShared {
    pub raw: vk::CommandPool,
    /// The timeline this pool's lists must be submitted on.
    pub timeline: TimelineId,
    /// The queue family the pool records for.
    pub family: u32,
    /// What that family's queues can do.
    pub queue_flags: vk::QueueFlags,
    /// How the family counts time, when it has timestamps.
    pub timestamps: Option<TimestampClock>,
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
    free_secondary: Vec<vk::CommandBuffer>,
    used: Vec<vk::CommandBuffer>,
    used_secondary: Vec<vk::CommandBuffer>,
    timeline: Arc<QueueTimeline>,
}

impl CommandPool {
    /// Creates a pool for lists submitted on `timeline`.
    pub fn new(timeline: &Arc<QueueTimeline>, name: &str) -> Result<Self, VulkanError> {
        let device = timeline.device();
        let family = timeline.queue().slot().family;
        let info = vk::CommandPoolCreateInfo::default()
            .flags(vk::CommandPoolCreateFlags::TRANSIENT)
            .queue_family_index(family);
        // SAFETY: plain object creation on a live device.
        let raw = unsafe { device.raw().create_command_pool(&info, None) }
            .during("vkCreateCommandPool")?;
        let shared = Arc::new(PoolShared {
            raw,
            timeline: timeline.id(),
            family,
            queue_flags: device.queue_family_flags(family),
            timestamps: timestamp_clock(device, family),
            device: device.clone(),
        });
        // SAFETY: the pool belongs to this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(Self {
            shared,
            free: Vec::new(),
            free_secondary: Vec::new(),
            used: Vec::new(),
            used_secondary: Vec::new(),
            timeline: timeline.clone(),
        })
    }

    /// How timestamps recorded from this pool count time, or `None` when
    /// its queue family has no timestamps.
    pub fn timestamp_clock(&self) -> Option<TimestampClock> {
        self.shared.timestamps
    }

    pub(super) fn device(&self) -> &DeviceShared {
        &self.shared.device
    }

    /// Checks the pool's queue family has one of `any_of`.
    pub(super) fn require_queue(&self, any_of: vk::QueueFlags) -> Result<(), CommandError> {
        if self.shared.queue_flags.intersects(any_of) {
            Ok(())
        } else {
            Err(CommandError::WrongQueue(any_of))
        }
    }

    /// Starts recording a one-time-submit command list.
    pub fn begin(&mut self) -> Result<CommandRecorder<'_>, VulkanError> {
        let info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        self.begin_kind(ListKind::Primary, &info)
    }

    /// Starts recording a list of `kind` with `info`, which must suit the
    /// kind's level.
    pub(super) fn begin_kind(
        &mut self,
        kind: ListKind,
        info: &vk::CommandBufferBeginInfo<'_>,
    ) -> Result<CommandRecorder<'_>, VulkanError> {
        let level = kind.level();
        let (free, used) = if level == vk::CommandBufferLevel::PRIMARY {
            (&mut self.free, &mut self.used)
        } else {
            (&mut self.free_secondary, &mut self.used_secondary)
        };
        let raw = match free.pop() {
            Some(raw) => raw,
            None => allocate(&self.shared, level)?,
        };
        used.push(raw);
        // SAFETY: the buffer is in the initial state: fresh, or reset with the
        // pool; `&mut self` keeps other threads off the pool.
        unsafe { self.shared.device.raw().begin_command_buffer(raw, info) }
            .during("vkBeginCommandBuffer")?;
        Ok(CommandRecorder::new(raw, &self.shared, kind))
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
        self.free_secondary.append(&mut self.used_secondary);
        Ok(())
    }

    /// Returns memory the pool no longer uses to the driver, such as
    /// after a [`Self::reset`] that follows unusually long lists. Lists
    /// recorded from the pool stay valid.
    pub fn trim(&mut self) {
        // SAFETY: the pool is alive, and `&mut self` keeps other threads
        // and every recorder off it.
        unsafe {
            self.shared
                .device
                .raw()
                .trim_command_pool(self.shared.raw, vk::CommandPoolTrimFlags::empty());
        }
    }
}

/// Allocates one command buffer of `level` from the pool, which the caller
/// holds exclusively.
fn allocate(
    shared: &PoolShared,
    level: vk::CommandBufferLevel,
) -> Result<vk::CommandBuffer, VulkanError> {
    let info = vk::CommandBufferAllocateInfo::default()
        .command_pool(shared.raw)
        .level(level)
        .command_buffer_count(1);
    // SAFETY: the pool is alive and only this thread uses it.
    let buffers = unsafe { shared.device.raw().allocate_command_buffers(&info) }
        .during("vkAllocateCommandBuffers")?;
    Ok(buffers[0])
}
