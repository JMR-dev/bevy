//! Descriptor sets, which retain what is written into them.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use super::dynamic_offsets::DynamicSlot;
use super::pool::Pool;
use super::template::{DescriptorUpdateTemplate, TemplateTarget};
use super::write::{prepare, DescriptorWrite, Held};
use super::write_check::{check_entries, check_target, BufferLimits, WriteKind};
use super::DescriptorError;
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
        let mut chained = Vec::new();
        let raw = prepared.raw(self.raw, &mut chained);
        // SAFETY: the writes were checked against the layout; the caller
        // vouches the set isn't in use. The lock orders writers.
        unsafe { self.layout.device().raw().update_descriptor_sets(&raw, &[]) };
        drop(raw);
        for entry in prepared.held {
            held.insert((entry.binding, entry.element), entry);
        }
        Ok(())
    }

    /// Updates the set from `data` laid out as `template`'s entries say.
    ///
    /// # Safety
    /// As for [`Self::write`], and `data` must hold valid handles and
    /// layouts where the entries read them. The set doesn't retain or track
    /// what `data` names, so until those elements are written again the
    /// caller, for this set and any set they are copied to:
    /// - keeps the resources alive while the set may be used;
    /// - binds the set only with dynamic offsets that keep each descriptor
    ///   inside its buffer, since binding can't check them; and
    /// - doesn't access the buffers from the host while a submission using
    ///   the set is pending, since mapping them won't refuse.
    pub unsafe fn update_with_template(
        &self,
        template: &DescriptorUpdateTemplate,
        data: &[u8],
    ) -> Result<(), VulkanError> {
        let TemplateTarget::Set(layout) = template.target() else {
            return Err(DescriptorError::Invalid(
                "push templates are recorded, not applied to sets",
            )
            .into());
        };
        if !same_layout(layout, &self.layout) {
            return Err(
                DescriptorError::Invalid("the template was made for another layout").into(),
            );
        }
        check_entries(self.layout.desc(), self.variable_count, template.entries())?;
        template.check_data(data)?;
        let mut held = self.held();
        // SAFETY: the entries fit this set and `data` covers every byte they
        // read; the caller vouches for the handles and the set's use.
        unsafe {
            self.layout
                .device()
                .raw()
                .update_descriptor_set_with_template(
                    self.raw,
                    template.raw(),
                    data.as_ptr().cast(),
                );
        }
        for entry in template.entries() {
            forget(
                &mut held,
                entry.dst_binding,
                entry.dst_array_element,
                entry.descriptor_count,
            );
        }
        Ok(())
    }

    /// Copies `copy.count` descriptors from `source` into this set, which
    /// then holds what they hold.
    ///
    /// # Safety
    /// As for [`Self::write`], for this set, and as for
    /// [`Self::update_with_template`] for elements `source` got that way.
    pub unsafe fn copy_from(
        &self,
        source: &DescriptorSet,
        copy: &SetCopy,
    ) -> Result<(), VulkanError> {
        let src_desc = source.layout.desc();
        let kind = src_desc
            .bindings
            .iter()
            .find(|b| b.binding == copy.src_binding)
            .and_then(|b| WriteKind::of(b.kind))
            .ok_or(DescriptorError::Invalid(
                "the source has no such binding of a wrapped type",
            ))?;
        let src = check_target(
            src_desc,
            source.variable_count,
            copy.src_binding,
            copy.src_element,
            copy.count,
            kind,
        )?;
        let dst = check_target(
            self.layout.desc(),
            self.variable_count,
            copy.dst_binding,
            copy.dst_element,
            copy.count,
            kind,
        )?;
        if src.kind != dst.kind {
            return Err(DescriptorError::Invalid("copies need equal descriptor types").into());
        }
        let copied = source.held_range(copy.src_binding, copy.src_element, copy.count);
        let mut held = self.held();
        let raw = [vk::CopyDescriptorSet::default()
            .src_set(source.raw)
            .src_binding(copy.src_binding)
            .src_array_element(copy.src_element)
            .dst_set(self.raw)
            .dst_binding(copy.dst_binding)
            .dst_array_element(copy.dst_element)
            .descriptor_count(copy.count)];
        // SAFETY: both ranges were checked against their layouts; the caller
        // vouches neither set is in use.
        unsafe { self.layout.device().raw().update_descriptor_sets(&[], &raw) };
        forget(&mut held, copy.dst_binding, copy.dst_element, copy.count);
        for mut entry in copied {
            entry.element = entry.element - copy.src_element + copy.dst_element;
            entry.binding = copy.dst_binding;
            held.insert((entry.binding, entry.element), entry);
        }
        Ok(())
    }

    fn held_range(&self, binding: u32, first: u32, count: u32) -> Vec<Held> {
        let end = first.saturating_add(count);
        self.held()
            .range((binding, first)..(binding, end))
            .map(|(_, held)| held.clone())
            .collect()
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

/// A copy between descriptor sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetCopy {
    /// The source binding.
    pub src_binding: u32,
    /// The first source element, or byte for inline blocks.
    pub src_element: u32,
    /// The destination binding.
    pub dst_binding: u32,
    /// The first destination element, or byte for inline blocks.
    pub dst_element: u32,
    /// Elements copied, or bytes for inline blocks.
    pub count: u32,
}

/// Drops the records of `count` elements of `binding` from `first`.
fn forget(held: &mut BTreeMap<(u32, u32), Held>, binding: u32, first: u32, count: u32) {
    let end = first.saturating_add(count);
    let replaced: Vec<_> = held
        .range((binding, first)..(binding, end))
        .map(|(&element, _)| element)
        .collect();
    for element in replaced {
        held.remove(&element);
    }
}

/// Whether two set layouts are one, or made from equal descriptions.
pub(crate) fn same_layout(a: &Arc<SetLayout>, b: &Arc<SetLayout>) -> bool {
    Arc::ptr_eq(a, b) || a.desc().key() == b.desc().key()
}
