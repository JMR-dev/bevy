//! Descriptor sets, which retain what is written into them.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cmp::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use super::dynamic_offsets::DynamicSlot;
use super::pool::Pool;
use super::template::{DescriptorUpdateTemplate, TemplateTarget};
use super::write::{prepare, DescriptorWrite, Held, IMMUTABLE_SAMPLERS};
use super::write_check::{check_entries, check_target, BufferLimits, WriteKind};
use super::write_devices::check_write_devices;
use super::{BindingDesc, DescriptorError, SetLayout};
use crate::buffer::Buffer;
use crate::error::VulkanError;

/// What each written element holds, by binding and element.
type Records = BTreeMap<(u32, u32), Held>;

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
    held: Mutex<Records>,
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
        check_write_devices(self.layout.device(), writes)?;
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
        layout.require_on(self.layout.device())?;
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
    /// then holds what they hold, immutable samplers included. `source` may
    /// be this set, if the elements copied don't overlap. Both sets update
    /// after bind, or neither does.
    ///
    /// # Safety
    /// As for [`Self::write`], for this set, and as for
    /// [`Self::update_with_template`] for elements `source` got that way.
    pub unsafe fn copy_from(
        &self,
        source: &DescriptorSet,
        copy: &SetCopy,
    ) -> Result<(), VulkanError> {
        let src = self.check_copy(source, copy)?;
        let (mut held, source_held) = lock_both(self, source);
        let copied = records(
            source_held.as_deref().unwrap_or(&held),
            copy.src_binding,
            copy.src_element,
            copy.count,
        );
        let raw = [vk::CopyDescriptorSet::default()
            .src_set(source.raw)
            .src_binding(copy.src_binding)
            .src_array_element(copy.src_element)
            .dst_set(self.raw)
            .dst_binding(copy.dst_binding)
            .dst_array_element(copy.dst_element)
            .descriptor_count(copy.count)];
        // SAFETY: both ranges were checked against their layouts; the caller
        // vouches neither set is in use, and both are locked.
        unsafe { self.layout.device().raw().update_descriptor_sets(&[], &raw) };
        forget(&mut held, copy.dst_binding, copy.dst_element, copy.count);
        for mut entry in copied {
            entry.element = entry.element - copy.src_element + copy.dst_element;
            entry.binding = copy.dst_binding;
            held.insert((entry.binding, entry.element), entry);
        }
        // The source's layout holds these, and this set's layout doesn't.
        let samplers =
            (0..copy.count).map_while(|index| src.immutable_sampler(copy.src_element + index));
        for (element, sampler) in (copy.dst_element..).zip(samplers) {
            held.entry((copy.dst_binding, element))
                .or_insert_with(|| Held::new(copy.dst_binding, element, Vec::new()))
                .keep(sampler.clone());
        }
        Ok(())
    }

    /// Checks both ranges of `copy` lie in bindings of one type that may be
    /// copied between, and don't overlap. Returns the source binding.
    fn check_copy<'s>(
        &self,
        source: &'s DescriptorSet,
        copy: &SetCopy,
    ) -> Result<&'s BindingDesc, DescriptorError> {
        let refusal = DescriptorError::Invalid("the source set is from another device");
        let device = self.layout.device();
        device.require_same(source.layout.device(), refusal)?;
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
        check_copied_bindings(src, dst, copy)?;
        let after_bind = [source, self].map(|set| set.layout.desc().updates_after_bind());
        if after_bind[0] != after_bind[1] {
            return Err(DescriptorError::Invalid(
                "sets that update after bind copy only among themselves",
            ));
        }
        let one_binding = core::ptr::eq(self, source) && copy.src_binding == copy.dst_binding;
        if one_binding && copy.src_element.abs_diff(copy.dst_element) < copy.count {
            return Err(DescriptorError::Invalid(
                "a set can't copy descriptors onto themselves",
            ));
        }
        Ok(src)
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

    fn held(&self) -> MutexGuard<'_, Records> {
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

/// Checks `dst` can take the descriptors `copy` reads from `src`.
fn check_copied_bindings(
    src: &BindingDesc,
    dst: &BindingDesc,
    copy: &SetCopy,
) -> Result<(), DescriptorError> {
    if src.kind != dst.kind {
        return Err(DescriptorError::Invalid(
            "copies need equal descriptor types",
        ));
    }
    if dst.kind == vk::DescriptorType::SAMPLER && !dst.immutable_samplers().is_empty() {
        return Err(DescriptorError::Invalid(IMMUTABLE_SAMPLERS));
    }
    let conversion = |binding: &BindingDesc, element| {
        let sampler = binding.immutable_sampler(element)?;
        sampler.ycbcr().map(|conversion| conversion.definition())
    };
    let sampler_count = src
        .immutable_samplers()
        .len()
        .max(dst.immutable_samplers().len());
    let same_conversions = (0..copy.count).take(sampler_count).all(|index| {
        conversion(src, copy.src_element + index) == conversion(dst, copy.dst_element + index)
    });
    if !same_conversions {
        return Err(DescriptorError::Invalid(
            "copies need the same YCbCr conversions in both bindings",
        ));
    }
    Ok(())
}

/// Locks the records of `target` and `source`, whose lock is `None` when
/// they are one set. Every caller locks two sets in the order of their
/// addresses, so copies in opposite directions can't wait on each other.
fn lock_both<'a>(
    target: &'a DescriptorSet,
    source: &'a DescriptorSet,
) -> (MutexGuard<'a, Records>, Option<MutexGuard<'a, Records>>) {
    match core::ptr::from_ref(target).cmp(&core::ptr::from_ref(source)) {
        Ordering::Equal => (target.held(), None),
        Ordering::Less => {
            let target = target.held();
            (target, Some(source.held()))
        }
        Ordering::Greater => {
            let source = source.held();
            (target.held(), Some(source))
        }
    }
}

/// The records of `count` elements of `binding` from `first`.
fn records(held: &Records, binding: u32, first: u32, count: u32) -> Vec<Held> {
    let end = first.saturating_add(count);
    held.range((binding, first)..(binding, end))
        .map(|(_, held)| held.clone())
        .collect()
}

/// Drops the records of `count` elements of `binding` from `first`.
fn forget(held: &mut Records, binding: u32, first: u32, count: u32) {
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
