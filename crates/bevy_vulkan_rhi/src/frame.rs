//! Frames in flight: per-frame command buffers and the timeline semaphore that paces them.

use alloc::sync::Arc;

use ash::vk;
use tracing::error;

use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// How many frames the CPU may record ahead of the GPU.
pub const FRAMES_IN_FLIGHT: usize = 2;

/// How long to wait for an old frame to finish before giving up on this one.
const FRAME_WAIT_TIMEOUT_NS: u64 = 1_000_000_000;

/// Command recording state for one frame in flight.
pub struct FrameSlot {
    command_pool: vk::CommandPool,
    /// Primary command buffer, reset with its pool each time the slot is reused.
    pub command_buffer: vk::CommandBuffer,
    /// Signaled by image acquisition; the frame's submission waits on it.
    pub image_available: vk::Semaphore,
}

/// Rotates through [`FRAMES_IN_FLIGHT`] slots, using one timeline semaphore to know
/// when a slot's previous frame has finished on the GPU.
pub struct FrameSync {
    device: Arc<DeviceShared>,
    slots: Vec<FrameSlot>,
    /// Frame `n` signals value `n` when its commands complete.
    timeline: vk::Semaphore,
    /// Timeline value of the last submitted frame.
    submitted: u64,
    /// Whether the last ticket's frame hasn't been submitted.
    ticket_unused: bool,
}

/// A slot that is free to record into, and the timeline value its submission must signal.
pub struct FrameTicket {
    /// Index into the slots.
    slot: usize,
    signal_value: u64,
}

impl FrameTicket {
    /// Timeline value to signal on submission.
    pub fn signal_value(&self) -> u64 {
        self.signal_value
    }
}

impl FrameSync {
    /// Creates the slots and the timeline semaphore.
    pub fn new(device: &Arc<DeviceShared>) -> Result<Self, VulkanError> {
        let mut sync = Self {
            device: device.clone(),
            slots: Vec::with_capacity(FRAMES_IN_FLIGHT),
            timeline: vk::Semaphore::null(),
            submitted: 0,
            ticket_unused: false,
        };
        // On failure, `sync`'s Drop releases whatever was created so far.
        sync.timeline = create_timeline_semaphore(&device.device)?;
        for _ in 0..FRAMES_IN_FLIGHT {
            let slot = create_slot(device)?;
            sync.slots.push(slot);
        }
        Ok(sync)
    }

    /// Waits until the next slot's previous frame is done, then resets its commands.
    ///
    /// Returns `None` if the GPU did not finish within the timeout; skip the frame.
    ///
    /// A frame may be given up at any point before its submission, by not
    /// calling [`Self::mark_submitted`]. The next call then hands out the same
    /// slot with a new `image_available`, since an acquire may have signaled
    /// the old one.
    ///
    /// # Safety
    ///
    /// - Every earlier ticket whose frame was submitted was given to
    ///   [`Self::mark_submitted`] on this value, right after its submission,
    ///   and no other ticket was. An unmarked frame's commands would be reset
    ///   while the GPU runs them.
    /// - Each of those submissions waited on its slot's `image_available` if
    ///   an acquire signaled it, and signals [`Self::timeline`] with the
    ///   ticket's value when its commands complete. Nothing else signals the
    ///   timeline.
    pub unsafe fn begin(&mut self) -> Result<Option<FrameTicket>, VulkanError> {
        let signal_value = self.submitted + 1;
        let slot = (signal_value % FRAMES_IN_FLIGHT as u64) as usize;
        let reuse_after = signal_value.saturating_sub(FRAMES_IN_FLIGHT as u64);
        if !self.wait_for(reuse_after)? {
            error!("Frame {reuse_after} did not finish within 1s; skipping a frame");
            return Ok(None);
        }
        let pool = self.slots[slot].command_pool;
        // SAFETY: the caller marked every submitted frame, so the wait above
        // guarantees the GPU is done with this pool's buffers.
        unsafe {
            self.device
                .device
                .reset_command_pool(pool, vk::CommandPoolResetFlags::empty())
        }
        .during("vkResetCommandPool")?;
        if self.ticket_unused {
            self.replace_image_available(slot)?;
        }
        self.ticket_unused = true;
        Ok(Some(FrameTicket { slot, signal_value }))
    }

    /// Gives `slot`, whose last submission is done, an unsignaled semaphore.
    fn replace_image_available(&mut self, slot: usize) -> Result<(), VulkanError> {
        let device = &self.device.device;
        // SAFETY: plain object creation on a live device.
        let unsignaled =
            unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                .during("vkCreateSemaphore")?;
        let old = core::mem::replace(&mut self.slots[slot].image_available, unsignaled);
        // SAFETY: the slot's last submission is done, and the frame that
        // signaled this semaphore was never submitted.
        unsafe { device.destroy_semaphore(old, None) };
        Ok(())
    }

    /// The timeline semaphore every submitted frame signals with its
    /// ticket's value when its commands complete.
    pub fn timeline(&self) -> vk::Semaphore {
        self.timeline
    }

    /// The slot named by a ticket.
    pub fn slot(&self, ticket: &FrameTicket) -> &FrameSlot {
        &self.slots[ticket.slot]
    }

    /// Records that the ticket's frame was submitted. [`Self::begin`] relies
    /// on it, so call it right after the submission, once.
    pub fn mark_submitted(&mut self, ticket: &FrameTicket) {
        self.submitted = ticket.signal_value;
        self.ticket_unused = false;
    }

    /// Waits for the timeline to reach `value`. Returns `false` on timeout.
    fn wait_for(&self, value: u64) -> Result<bool, VulkanError> {
        if value == 0 {
            return Ok(true);
        }
        let semaphores = [self.timeline];
        let values = [value];
        let wait_info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        // SAFETY: the timeline semaphore is alive and owned by this device.
        let result = unsafe {
            self.device
                .device
                .wait_semaphores(&wait_info, FRAME_WAIT_TIMEOUT_NS)
        };
        match result {
            Ok(()) => Ok(true),
            Err(vk::Result::TIMEOUT) => Ok(false),
            Err(result) => self.device.noted(Err(result), "vkWaitSemaphores"),
        }
    }
}

impl Drop for FrameSync {
    fn drop(&mut self) {
        if !self.device.is_done_with("the frames in flight") {
            // Vulkan wants the device destroyed after these.
            core::mem::forget(self.device.clone());
            return;
        }
        let device = &self.device.device;
        // SAFETY: the device is idle or lost, so no submitted work uses these objects.
        unsafe {
            for slot in &self.slots {
                device.destroy_command_pool(slot.command_pool, None);
                device.destroy_semaphore(slot.image_available, None);
            }
            device.destroy_semaphore(self.timeline, None);
        }
    }
}

fn create_timeline_semaphore(device: &ash::Device) -> Result<vk::Semaphore, VulkanError> {
    let mut type_info = vk::SemaphoreTypeCreateInfo::default()
        .semaphore_type(vk::SemaphoreType::TIMELINE)
        .initial_value(0);
    let create_info = vk::SemaphoreCreateInfo::default().push_next(&mut type_info);
    // SAFETY: the device was created with the timelineSemaphore feature.
    unsafe { device.create_semaphore(&create_info, None) }.during("vkCreateSemaphore (timeline)")
}

fn create_slot(device: &DeviceShared) -> Result<FrameSlot, VulkanError> {
    let pool_info = vk::CommandPoolCreateInfo::default()
        .flags(vk::CommandPoolCreateFlags::TRANSIENT)
        .queue_family_index(device.graphics_queue().slot().family);
    // SAFETY: plain object creation on a live device.
    let command_pool = unsafe { device.device.create_command_pool(&pool_info, None) }
        .during("vkCreateCommandPool")?;
    let allocate_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(command_pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(1);
    // SAFETY: allocation from the pool created above.
    let buffers = unsafe { device.device.allocate_command_buffers(&allocate_info) };
    // SAFETY: plain object creation on a live device.
    let semaphore = unsafe {
        device
            .device
            .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
    };
    match (buffers, semaphore) {
        (Ok(buffers), Ok(image_available)) => Ok(FrameSlot {
            command_pool,
            command_buffer: buffers[0],
            image_available,
        }),
        (buffers, semaphore) => {
            // SAFETY: nothing has been submitted from this pool or with this semaphore.
            unsafe {
                if let Ok(semaphore) = semaphore {
                    device.device.destroy_semaphore(semaphore, None);
                }
                device.device.destroy_command_pool(command_pool, None);
            }
            let result = buffers
                .err()
                .or(semaphore.err())
                .unwrap_or(vk::Result::ERROR_UNKNOWN);
            Err(VulkanError::Call {
                call: "vkAllocateCommandBuffers / vkCreateSemaphore",
                result,
            })
        }
    }
}
