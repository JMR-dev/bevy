//! Events: split barriers within a queue, and host-visible flags.

use alloc::sync::Arc;

use ash::vk;

use super::recorder::CommandRecorder;
use super::CommandError;
use crate::barrier::{memory_masks, Access, BarrierMasks};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A `VkEvent`. Device-only events are cheaper but can't be read or changed
/// from the host.
#[derive(Debug)]
pub struct Event {
    raw: vk::Event,
    device_only: bool,
    device: Arc<DeviceShared>,
}

impl Event {
    /// Creates an unset event.
    pub fn new(
        device: &Arc<DeviceShared>,
        name: &str,
        device_only: bool,
    ) -> Result<Arc<Self>, VulkanError> {
        let flags = if device_only {
            vk::EventCreateFlags::DEVICE_ONLY
        } else {
            vk::EventCreateFlags::empty()
        };
        let info = vk::EventCreateInfo::default().flags(flags);
        // SAFETY: plain object creation on a live device.
        let raw = unsafe { device.raw().create_event(&info, None) }.during("vkCreateEvent")?;
        let event = Arc::new(Self {
            raw,
            device_only,
            device: device.clone(),
        });
        // SAFETY: the event belongs to this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(event)
    }

    /// The `VkEvent`.
    pub fn raw(&self) -> vk::Event {
        self.raw
    }

    /// Whether the event is set.
    pub fn is_set(&self) -> Result<bool, VulkanError> {
        self.require_host_access()?;
        // SAFETY: the event belongs to this device and allows host access.
        let status = unsafe { self.device.raw().get_event_status(self.raw) };
        self.device.noted(status, "vkGetEventStatus")
    }

    /// Sets the event from the host.
    pub fn set(&self) -> Result<(), VulkanError> {
        self.require_host_access()?;
        // SAFETY: as for `is_set`; host commands on events need no lock.
        unsafe { self.device.raw().set_event(self.raw) }.during("vkSetEvent")
    }

    /// Unsets the event from the host.
    pub fn reset(&self) -> Result<(), VulkanError> {
        self.require_host_access()?;
        // SAFETY: as for `set`.
        unsafe { self.device.raw().reset_event(self.raw) }.during("vkResetEvent")
    }

    fn require_host_access(&self) -> Result<(), CommandError> {
        if self.device_only {
            Err(CommandError::DeviceOnlyEvent)
        } else {
            Ok(())
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no list uses the event.
        unsafe { self.device.raw().destroy_event(self.raw, None) };
    }
}

/// The dependency an event carries. Setting and waiting must use identical
/// dependencies, so both take the same value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventDependency {
    masks: Option<BarrierMasks>,
}

impl EventDependency {
    /// Orders all memory accesses in `before` against those in `after`.
    pub fn memory(before: &[Access], after: &[Access]) -> Result<Self, CommandError> {
        Ok(Self {
            masks: memory_masks(before, after)?,
        })
    }
}

impl CommandRecorder<'_> {
    /// Sets `event` once the work before it in `dependency` is done.
    ///
    /// # Safety
    /// Any wait on the event must use the same `dependency` and be recorded
    /// on the same queue.
    pub unsafe fn set_event(&mut self, event: &Arc<Event>, dependency: &EventDependency) {
        let barrier = self.event_barrier(dependency);
        let info = vk::DependencyInfo::default().memory_barriers(barrier.as_slice());
        // SAFETY: the event is retained below; the caller pairs the dependency.
        unsafe { self.device().cmd_set_event2(self.raw(), event.raw, &info) };
        self.retain(event.clone());
    }

    /// Waits for `event`, then makes the dependency's writes visible.
    ///
    /// # Safety
    /// The event must be set earlier on this queue with the same
    /// `dependency`, or from the host before the wait executes.
    pub unsafe fn wait_event(&mut self, event: &Arc<Event>, dependency: &EventDependency) {
        let barrier = self.event_barrier(dependency);
        let info = [vk::DependencyInfo::default().memory_barriers(barrier.as_slice())];
        // SAFETY: as for `set_event`.
        unsafe {
            self.device()
                .cmd_wait_events2(self.raw(), &[event.raw], &info);
        }
        self.retain(event.clone());
    }

    /// Unsets `event` once `stage` is done.
    ///
    /// # Safety
    /// No wait on the event may be executing.
    pub unsafe fn reset_event(&mut self, event: &Arc<Event>, stage: vk::PipelineStageFlags2) {
        // SAFETY: the caller vouches no wait is executing.
        unsafe { self.device().cmd_reset_event2(self.raw(), event.raw, stage) };
        self.retain(event.clone());
    }

    fn event_barrier(&self, dependency: &EventDependency) -> Option<vk::MemoryBarrier2<'static>> {
        dependency.masks.map(|masks| {
            vk::MemoryBarrier2::default()
                .src_stage_mask(self.source_stage(masks.src_stage))
                .src_access_mask(masks.src_access)
                .dst_stage_mask(masks.dst_stage)
                .dst_access_mask(masks.dst_access)
        })
    }
}
