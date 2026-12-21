//! Query pools, reset and read on the host.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use ash::vk;

use super::kind::{check_kind, check_range, decode, QueryFeatures, QueryKind, TimestampClock};
use super::QueryError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A pool of queries of one kind.
#[derive(Debug)]
pub struct QueryPool {
    raw: vk::QueryPool,
    kind: QueryKind,
    size: u32,
    device: Arc<DeviceShared>,
}

impl QueryPool {
    /// A pool of `size` queries of `kind`. Queries start unavailable and
    /// must be reset before their first use.
    pub fn new(
        device: &Arc<DeviceShared>,
        name: &str,
        kind: QueryKind,
        size: u32,
    ) -> Result<Arc<Self>, VulkanError> {
        check_kind(kind, &query_features(device))?;
        if size == 0 {
            return Err(QueryError::Invalid("a pool holds at least one query").into());
        }
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(kind.raw())
            .query_count(size)
            .pipeline_statistics(kind.statistics());
        // SAFETY: the kind was checked against the enabled features.
        let raw =
            unsafe { device.raw().create_query_pool(&info, None) }.during("vkCreateQueryPool")?;
        let pool = Arc::new(Self {
            raw,
            kind,
            size,
            device: device.clone(),
        });
        // SAFETY: the pool was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(pool)
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::QueryPool {
        self.raw
    }

    /// What the queries measure.
    pub fn kind(&self) -> QueryKind {
        self.kind
    }

    /// How many queries the pool holds.
    pub fn size(&self) -> u32 {
        self.size
    }

    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// Resets `count` queries from `first` on the host.
    ///
    /// # Safety
    /// No pending submission may use the queries.
    pub unsafe fn reset(&self, first: u32, count: u32) -> Result<(), VulkanError> {
        if !query_features(&self.device).host_reset {
            return Err(QueryError::FeatureNotEnabled("hostQueryReset").into());
        }
        check_range(first, count, self.size)?;
        // SAFETY: the range is in the pool and the caller vouches nothing
        // pending uses it.
        unsafe { self.device.raw().reset_query_pool(self.raw, first, count) };
        Ok(())
    }

    /// Each of `count` queries from `first`: its values, or `None` until
    /// the device has written them. Never waits.
    pub fn results(&self, first: u32, count: u32) -> Result<Vec<Option<Vec<u64>>>, VulkanError> {
        check_range(first, count, self.size)?;
        let per_query = self.kind.values() + 1;
        let mut raw = vec![0_u64; per_query * count as usize];
        let stride = (per_query * size_of::<u64>()) as vk::DeviceSize;
        let flags = vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY;
        let get = self.device.raw().fp_v1_0().get_query_pool_results;
        // SAFETY: `raw` holds `count` strides of 64-bit values and the range
        // is in the pool. ash's wrapper fixes one value type per query,
        // which doesn't fit pipeline statistics, hence the direct call.
        let result = unsafe {
            get(
                self.device.raw().handle(),
                self.raw,
                first,
                count,
                size_of_val(raw.as_slice()),
                raw.as_mut_ptr().cast(),
                stride,
                flags,
            )
        };
        // NOT_READY only means some queries aren't available yet, which
        // their availability values say.
        if result != vk::Result::NOT_READY {
            result.result().during("vkGetQueryPoolResults")?;
        }
        Ok(decode(&raw, self.kind.values()))
    }
}

impl Drop for QueryPool {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no list or submission uses it.
        unsafe { self.device.raw().destroy_query_pool(self.raw, None) };
    }
}

/// The enabled features query pools depend on.
pub fn query_features(device: &DeviceShared) -> QueryFeatures {
    let features = device.enabled_features();
    let core = features.core();
    let on = |flag: vk::Bool32| flag == vk::TRUE;
    let v12 = features
        .get::<vk::PhysicalDeviceVulkan12Features>()
        .unwrap_or_default();
    let feedback = features
        .get::<vk::PhysicalDeviceTransformFeedbackFeaturesEXT>()
        .unwrap_or_default();
    let structures = features
        .get::<vk::PhysicalDeviceAccelerationStructureFeaturesKHR>()
        .unwrap_or_default();
    QueryFeatures {
        pipeline_statistics: on(core.pipeline_statistics_query),
        precise_occlusion: on(core.occlusion_query_precise),
        host_reset: on(v12.host_query_reset),
        transform_feedback: on(feedback.transform_feedback),
        acceleration_structure: on(structures.acceleration_structure),
        micromap: features.is_on("micromap"),
        mesh_queries: features
            .get::<vk::PhysicalDeviceMeshShaderFeaturesEXT>()
            .is_some_and(|f| f.mesh_shader_queries == vk::TRUE),
    }
}

/// How timestamps on queue family `family` count time, or `None` when the
/// family has no timestamps.
pub fn timestamp_clock(device: &DeviceShared, family: u32) -> Option<TimestampClock> {
    // SAFETY: the physical device belongs to the device's instance.
    let families = unsafe {
        device
            .instance
            .instance
            .get_physical_device_queue_family_properties(device.physical_device)
    };
    let valid_bits = families.get(family as usize)?.timestamp_valid_bits;
    (valid_bits > 0).then(|| TimestampClock {
        period_ns: device.limits().timestamp_period,
        valid_bits,
    })
}
