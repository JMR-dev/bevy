//! Descriptor sets, which retain what is written into them.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use super::dynamic_offsets::DynamicSlot;
use super::pool::Pool;
use super::write::{prepare, DescriptorWrite, Held};
use super::write_check::BufferLimits;
use super::SetLayout;
use crate::buffer::Buffer;
use crate::error::VulkanError;

/// A descriptor set. Each written element keeps its resources alive until
/// it is overwritten or the set is dropped, and the set returns to its pool
/// when its last `Arc` goes.
#[derive(Debug)]
pub struct DescriptorSet {
    raw: vk::DescriptorSet,
    layout: Arc<SetLayout>,
    pool: Arc<Pool>,
    variable_count: u32,
    limits: BufferLimits,
    held: Mutex<BTreeMap<(u32, u32), Held>>,
}

impl DescriptorSet {
    pub(super) fn new(
        raw: vk::DescriptorSet,
        layout: &Arc<SetLayout>,
        pool: &Arc<Pool>,
        variable_count: u32,
        limits: BufferLimits,
        name: &str,
    ) -> Result<Arc<Self>, VulkanError> {
        let set = Arc::new(Self {
            raw,
            layout: layout.clone(),
            pool: pool.clone(),
            variable_count,
            limits,
            held: Mutex::new(BTreeMap::new()),
        });
        // SAFETY: the set was just allocated on this device.
        unsafe { layout.device().set_object_name(raw, name) }?;
        Ok(set)
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::DescriptorSet {
        self.raw
    }

    /// The set's layout.
    pub fn layout(&self) -> &Arc<SetLayout> {
        &self.layout
    }

    pub(crate) fn limits(&self) -> &BufferLimits {
        &self.limits
    }

    /// The count of its variable-count binding, or 0 without one.
    pub fn variable_count(&self) -> u32 {
        self.variable_count
    }

    /// Writes `writes` into the set, replacing what the elements held.
    ///
    /// # Safety
    /// No pending submission may use the set, except through bindings with
    /// `UPDATE_UNUSED_WHILE_PENDING` that it doesn't read. A list that bound
    /// the set and isn't submitted yet becomes invalid unless the written
    /// bindings have `UPDATE_AFTER_BIND`. Images must be in `layout` when
    /// shaders read them.
    pub unsafe fn write(&self, writes: &[DescriptorWrite<'_>]) -> Result<(), VulkanError> {
        let mut prepared = prepare(
            self.layout.desc(),
            self.variable_count,
            writes,
            &self.limits,
        )?;
        let mut held = self.held();
        let raw = prepared.raw(self.raw);
        // SAFETY: the writes were checked against the layout; the caller
        // vouches the set isn't in use. The lock orders writers.
        unsafe { self.layout.device().raw().update_descriptor_sets(&raw, &[]) };
        drop(raw);
        for entry in prepared.held {
            held.insert((entry.binding, entry.element), entry);
        }
        Ok(())
    }

    /// The buffers read through the set, for host-access tracking.
    pub(crate) fn buffers(&self) -> Vec<Arc<Buffer>> {
        self.held()
            .values()
            .filter_map(|held| held.buffer.clone())
            .collect()
    }

    /// The set's dynamic descriptors, in binding and element order.
    pub(crate) fn dynamic_slots(&self) -> Vec<DynamicSlot> {
        let held = self.held();
        let mut slots = Vec::new();
        for binding in self.layout.desc().sorted() {
            let dynamic = matches!(
                binding.kind,
                vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC
                    | vk::DescriptorType::STORAGE_BUFFER_DYNAMIC
            );
            if !dynamic {
                continue;
            }
            for element in 0..binding.count {
                let extent = held
                    .get(&(binding.binding, element))
                    .and_then(|h| h.dynamic_extent);
                slots.push(DynamicSlot {
                    kind: binding.kind,
                    extent,
                });
            }
        }
        slots
    }

    fn held(&self) -> MutexGuard<'_, BTreeMap<(u32, u32), Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for DescriptorSet {
    fn drop(&mut self) {
        if let Err(error) = self.pool.free(self.raw) {
            tracing::error!("couldn't free descriptor set: {error}");
        }
    }
}
