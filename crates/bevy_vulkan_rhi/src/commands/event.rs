//! Events: split barriers within a queue, and host-visible flags.

use alloc::sync::Arc;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use super::queue_rules::QUERIES;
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
    /// Held for each host call on the event, as Vulkan requires.
    host_calls: Mutex<()>,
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
            host_calls: Mutex::new(()),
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
        let _calls = self.lock_host_calls()?;
        // SAFETY: the event belongs to this device, allows host access and
        // is locked.
        let status = unsafe { self.device.raw().get_event_status(self.raw) };
        self.device.noted(status, "vkGetEventStatus")
    }

    /// Sets the event from the host.
    ///
    /// # Safety
    /// No pending submission may wait on the event.
    pub unsafe fn set(&self) -> Result<(), VulkanError> {
        let _calls = self.lock_host_calls()?;
        // SAFETY: as for `is_set`; the caller vouches nothing pending waits.
        unsafe { self.device.raw().set_event(self.raw) }.during("vkSetEvent")
    }

    /// Unsets the event from the host.
    ///
    /// # Safety
    /// No pending submission may wait on the event.
    pub unsafe fn reset(&self) -> Result<(), VulkanError> {
        let _calls = self.lock_host_calls()?;
        // SAFETY: as for `set`.
        unsafe { self.device.raw().reset_event(self.raw) }.during("vkResetEvent")
    }

    /// Locks the event for a host call, which device-only events refuse.
    fn lock_host_calls(&self) -> Result<MutexGuard<'_, ()>, CommandError> {
        if self.device_only {
            return Err(CommandError::DeviceOnlyEvent);
        }
        Ok(self
            .host_calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner))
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

    /// Whether either side is the host's.
    fn names_host(&self) -> bool {
        self.masks.is_some_and(|masks| {
            (masks.src_stage | masks.dst_stage).contains(vk::PipelineStageFlags2::HOST)
        })
    }
}

impl CommandRecorder<'_> {
    /// Sets `event` once the work before it in `dependency` is done, outside
    /// rendering. Refuses a dependency with host accesses on either side:
    /// only an event the host sets can order those.
    ///
    /// # Safety
    /// Any wait on the event must use the same `dependency` and be recorded
    /// on the same queue.
    pub unsafe fn set_event(
        &mut self,
        event: &Arc<Event>,
        dependency: &EventDependency,
    ) -> Result<(), VulkanError> {
        self.require_queue(QUERIES)?;
        self.require_own(&event.device, "the event is from another device")?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("event sets").into());
        }
        if dependency.names_host() {
            return Err(
                CommandError::Invalid("an event a list sets can't order host accesses").into(),
            );
        }
        if let Some(masks) = &dependency.masks {
            self.require_masks(masks)?;
        }
        let barrier = self.event_barrier(dependency);
        let info = vk::DependencyInfo::default().memory_barriers(barrier.as_slice());
        // SAFETY: the event is retained below; the caller pairs the dependency.
        unsafe { self.device().cmd_set_event2(self.raw(), event.raw, &info) };
        self.retain(event.clone());
        Ok(())
    }

    /// Waits for `event`, then makes the dependency's writes visible. Inside
    /// rendering, `dependency` can't start from host accesses.
    ///
    /// # Safety
    /// The event must be set earlier on this queue with the same
    /// `dependency`, or from the host before this list is submitted, and
    /// then `dependency` starts from host accesses only.
    pub unsafe fn wait_event(
        &mut self,
        event: &Arc<Event>,
        dependency: &EventDependency,
    ) -> Result<(), VulkanError> {
        self.require_queue(QUERIES)?;
        self.require_own(&event.device, "the event is from another device")?;
        if let Some(masks) = &dependency.masks {
            self.require_masks(masks)?;
            let from_host = masks.src_stage.contains(vk::PipelineStageFlags2::HOST);
            if self.rendering.is_some() && from_host {
                return Err(CommandError::InsideRendering("event waits for the host").into());
            }
        }
        let barrier = self.event_barrier(dependency);
        let info = [vk::DependencyInfo::default().memory_barriers(barrier.as_slice())];
        // SAFETY: as for `set_event`.
        unsafe {
            self.device()
                .cmd_wait_events2(self.raw(), &[event.raw], &info);
        }
        self.retain(event.clone());
        Ok(())
    }

    /// Unsets `event` once `stage` is done, outside rendering. The stage is
    /// one the list's queue runs, so not the host's.
    ///
    /// # Safety
    /// No wait on the event may be executing.
    pub unsafe fn reset_event(
        &mut self,
        event: &Arc<Event>,
        stage: vk::PipelineStageFlags2,
    ) -> Result<(), VulkanError> {
        self.require_queue(QUERIES)?;
        self.require_own(&event.device, "the event is from another device")?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("event resets").into());
        }
        if stage.contains(vk::PipelineStageFlags2::HOST) {
            return Err(CommandError::Invalid(
                "a list can't reset an event after the host's stage",
            )
            .into());
        }
        self.require_pipeline_stages(stage)?;
        // SAFETY: outside rendering, with a stage of this queue; the caller
        // vouches no wait is executing.
        unsafe { self.device().cmd_reset_event2(self.raw(), event.raw, stage) };
        self.retain(event.clone());
        Ok(())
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
