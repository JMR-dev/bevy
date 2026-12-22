//! Descriptor pools, bucketed by the descriptors each set needs.

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use super::pool_math::{next_capacity, pool_sizes};
use super::set::DescriptorSet;
use super::write_check::BufferLimits;
use super::SetBacking;
use super::{DescriptorError, PoolSizes, SetLayout};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// One `VkDescriptorPool`. Allocating and freeing lock it, as Vulkan
/// requires the pool be externally synchronized.
#[derive(Debug)]
pub(super) struct Pool {
    raw: vk::DescriptorPool,
    capacity: u32,
    live: Mutex<u32>,
    device: Arc<DeviceShared>,
}

impl Pool {
    fn new(
        device: &Arc<DeviceShared>,
        per_set: &PoolSizes,
        capacity: u32,
        update_after_bind: bool,
    ) -> Result<Arc<Self>, VulkanError> {
        let (sizes, inline_blocks) = pool_sizes(per_set, capacity);
        let mut flags = vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET;
        if update_after_bind {
            flags |= vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND;
        }
        let mut inline = vk::DescriptorPoolInlineUniformBlockCreateInfo::default()
            .max_inline_uniform_block_bindings(inline_blocks);
        let mut info = vk::DescriptorPoolCreateInfo::default()
            .flags(flags)
            .max_sets(capacity)
            .pool_sizes(&sizes);
        if inline_blocks > 0 {
            info = info.push_next(&mut inline);
        }
        // SAFETY: the sizes are non-zero and the info outlives the call.
        let raw = unsafe { device.raw().create_descriptor_pool(&info, None) }
            .during("vkCreateDescriptorPool")?;
        Ok(Arc::new(Self {
            raw,
            capacity,
            live: Mutex::new(0),
            device: device.clone(),
        }))
    }

    /// Allocates a set of `layout`, or `None` when the pool is full or too
    /// fragmented.
    fn allocate(
        &self,
        layout: &SetLayout,
        variable_count: Option<u32>,
    ) -> Result<Option<vk::DescriptorSet>, VulkanError> {
        let mut live = self.live();
        if *live >= self.capacity {
            return Ok(None);
        }
        let layouts = [layout.raw()];
        let counts = [variable_count.unwrap_or(0)];
        let mut variable = vk::DescriptorSetVariableDescriptorCountAllocateInfo::default()
            .descriptor_counts(&counts);
        let mut info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(self.raw)
            .set_layouts(&layouts);
        if variable_count.is_some() {
            info = info.push_next(&mut variable);
        }
        // SAFETY: the pool is locked, and the layout and pool belong to
        // this device.
        match unsafe { self.device.raw().allocate_descriptor_sets(&info) } {
            Ok(sets) => {
                *live += 1;
                Ok(sets.first().copied())
            }
            Err(vk::Result::ERROR_OUT_OF_POOL_MEMORY | vk::Result::ERROR_FRAGMENTED_POOL) => {
                Ok(None)
            }
            Err(error) => Err(error).during("vkAllocateDescriptorSets"),
        }
    }

    /// Returns `set` to the pool.
    pub(super) fn free(&self, set: vk::DescriptorSet) -> Result<(), VulkanError> {
        let mut live = self.live();
        // SAFETY: the pool is locked and the set came from it; its owner is
        // dropping it, so nothing uses it.
        unsafe { self.device.raw().free_descriptor_sets(self.raw, &[set]) }
            .during("vkFreeDescriptorSets")?;
        *live = live.saturating_sub(1);
        Ok(())
    }

    fn live(&self) -> MutexGuard<'_, u32> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: every set holds the pool, so none is left.
        unsafe { self.device.raw().destroy_descriptor_pool(self.raw, None) };
    }
}

/// Which pools can serve a set: equal per-set counts and pool flags.
type BucketKey = (PoolSizes, bool);

/// Hands out descriptor sets from pools that grow as needed. Sets of any
/// layouts needing the same descriptors share pools. Pools stay until the
/// allocator and their sets are gone, so their number follows peak use.
#[derive(Debug)]
pub struct DescriptorAllocator {
    buckets: Mutex<HashMap<BucketKey, Vec<Arc<Pool>>>>,
    limits: BufferLimits,
    device: Arc<DeviceShared>,
}

impl DescriptorAllocator {
    /// An allocator with no pools yet.
    pub fn new(device: &Arc<DeviceShared>) -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
            limits: BufferLimits::new(device.limits()),
            device: device.clone(),
        }
    }

    /// A set of `layout`, which must not have a variable-count binding.
    pub fn allocate(
        &self,
        layout: &Arc<SetLayout>,
        name: &str,
    ) -> Result<Arc<DescriptorSet>, VulkanError> {
        self.allocate_with(layout, None, name)
    }

    /// A set of `layout` whose variable-count binding holds `count`
    /// descriptors.
    pub fn allocate_variable(
        &self,
        layout: &Arc<SetLayout>,
        count: u32,
        name: &str,
    ) -> Result<Arc<DescriptorSet>, VulkanError> {
        self.allocate_with(layout, Some(count), name)
    }

    /// How many pools the allocator has made.
    pub fn pool_count(&self) -> usize {
        self.buckets().values().map(Vec::len).sum()
    }

    fn allocate_with(
        &self,
        layout: &Arc<SetLayout>,
        count: Option<u32>,
        name: &str,
    ) -> Result<Arc<DescriptorSet>, VulkanError> {
        layout.require_on(&self.device)?;
        check_request(layout, count)?;
        let desc = layout.desc();
        let key = (desc.pool_sizes(count), desc.updates_after_bind());
        let mut buckets = self.buckets();
        let pools = buckets.entry(key.clone()).or_default();
        for pool in pools.iter().rev() {
            if let Some(raw) = pool.allocate(layout, count)? {
                return DescriptorSet::new(
                    raw,
                    layout,
                    pool,
                    count.unwrap_or(0),
                    self.limits,
                    name,
                );
            }
        }
        let capacity = next_capacity(pools.last().map(|pool| pool.capacity), count.is_some());
        let pool = Pool::new(&self.device, &key.0, capacity, key.1)?;
        pools.push(pool.clone());
        let raw = pool
            .allocate(layout, count)?
            .ok_or(DescriptorError::Invalid(
                "a new pool couldn't hold the set it was sized for",
            ))?;
        DescriptorSet::new(raw, layout, &pool, count.unwrap_or(0), self.limits, name)
    }

    fn buckets(&self) -> MutexGuard<'_, HashMap<BucketKey, Vec<Arc<Pool>>>> {
        self.buckets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn check_request(layout: &SetLayout, count: Option<u32>) -> Result<(), DescriptorError> {
    if layout.desc().backing != SetBacking::Pool {
        return Err(DescriptorError::Invalid(
            "only pool-backed layouts allocate sets; others are pushed or written into buffers",
        ));
    }
    match (layout.desc().variable_binding().is_some(), count) {
        (true, None) => Err(DescriptorError::Invalid(
            "variable-count layouts need a count",
        )),
        (false, Some(_)) => Err(DescriptorError::Invalid(
            "only variable-count layouts take a count",
        )),
        (true, Some(count)) if count > layout.max_variable_count() => Err(DescriptorError::Limit {
            what: "maxVariableDescriptorCount",
            value: count,
            max: layout.max_variable_count(),
        }),
        _ => Ok(()),
    }
}
