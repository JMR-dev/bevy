//! Query pools, reset and read on the host.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use ash::vk;

use super::kind::{
    check_kind, check_range, check_status_families, check_stream_support, decode, decode_status,
    widen_status_words, QueryFeatures, QueryKind, TimestampClock,
};
use super::QueryError;
use crate::capabilities::capability::Feature;
use crate::device::{extension_properties, DeviceShared};
use crate::error::{VkResultExt, VulkanError};
use crate::video::capabilities::{check_codec, family_videos};
use crate::video::profile::{codec_infos, profile_infos};
use crate::video::{video_capabilities, VideoProfile};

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
        check_stream_support(kind, has_stream_queries(device))?;
        check_video_kind(kind, device)?;
        if size == 0 {
            return Err(QueryError::Invalid("a pool holds at least one query").into());
        }
        let profiles = video_profile(kind);
        let mut codecs = codec_infos(&profiles);
        let mut infos = profile_infos(&profiles, &mut codecs);
        let mut feedback = vk::QueryPoolVideoEncodeFeedbackCreateInfoKHR::default();
        let mut info = vk::QueryPoolCreateInfo::default()
            .query_type(kind.raw())
            .query_count(size)
            .pipeline_statistics(kind.statistics());
        if let QueryKind::VideoEncodeFeedback { flags, .. } = kind {
            feedback = feedback.encode_feedback_flags(flags);
            info = info.push_next(&mut feedback);
        }
        if let Some(profile) = infos.first_mut() {
            info = info.push_next(profile);
        }
        // SAFETY: the kind was checked against the enabled features and,
        // for video, what the device does with the profile.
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
    /// No pending submission may use the queries, and no other thread may
    /// be resetting or reading them.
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
    ///
    /// Queries of the video kinds end in one more word, their status. A
    /// failed operation still returns `Some`, with a status that is
    /// negative as an `i64`; see [`QueryKind::VideoEncodeFeedback`].
    ///
    /// # Safety
    /// Each query must have been reset since the pool was made, by
    /// [`Self::reset`] or by a submitted
    /// [`crate::commands::CommandRecorder::reset_queries`] the device has
    /// run. No other thread may be resetting them.
    pub unsafe fn results(
        &self,
        first: u32,
        count: u32,
    ) -> Result<Vec<Option<Vec<u64>>>, VulkanError> {
        check_range(first, count, self.size)?;
        let values = self.kind.values();
        let words = (values + 1) * count as usize;
        if self.kind.reports_status() {
            // Read as 32-bit words on every driver; see "Encode feedback
            // is read as 32-bit words" in `device/workarounds.rs`.
            let mut raw = vec![0_u32; words];
            self.read(
                first,
                count,
                &mut raw,
                vk::QueryResultFlags::WITH_STATUS_KHR,
            )?;
            return Ok(decode_status(&widen_status_words(&raw, values), values));
        }
        let mut raw = vec![0_u64; words];
        let flags = vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY;
        self.read(first, count, &mut raw, flags)?;
        Ok(decode(&raw, values))
    }

    /// Reads `count` queries from `first` into `raw`, which holds the
    /// same number of words for each, as `flags` asks.
    fn read<T>(
        &self,
        first: u32,
        count: u32,
        raw: &mut [T],
        flags: vk::QueryResultFlags,
    ) -> Result<(), VulkanError> {
        let stride = (size_of_val(raw) / count as usize) as vk::DeviceSize;
        let get = self.device.raw().fp_v1_0().get_query_pool_results;
        // SAFETY: `raw` holds `count` strides of the words `flags` names
        // and the range is in the pool. ash's wrapper fixes one value type
        // per query, which doesn't fit pipeline statistics, hence the
        // direct call.
        let result = unsafe {
            get(
                self.device.raw().handle(),
                self.raw,
                first,
                count,
                size_of_val(raw),
                raw.as_mut_ptr().cast(),
                stride,
                flags,
            )
        };
        // NOT_READY only means some queries aren't available yet, which
        // their availability values or statuses say.
        if result != vk::Result::NOT_READY {
            self.device
                .noted(result.result(), "vkGetQueryPoolResults")?;
        }
        Ok(())
    }
}

impl Drop for QueryPool {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no list or submission uses it.
        unsafe { self.device.raw().destroy_query_pool(self.raw, None) };
    }
}

/// Whether `device` has transform feedback stream queries, which not every
/// device with the feature does.
fn has_stream_queries(device: &DeviceShared) -> bool {
    let properties: Option<vk::PhysicalDeviceTransformFeedbackPropertiesEXT<'_>> =
        extension_properties(device, ash::ext::transform_feedback::NAME);
    properties.is_some_and(|feedback| feedback.transform_feedback_queries == vk::TRUE)
}

/// Checks a video kind's profile is well formed with its codec enabled,
/// that some queue can run result status queries, and that encodes report
/// the feedback asked for.
fn check_video_kind(kind: QueryKind, device: &DeviceShared) -> Result<(), VulkanError> {
    match kind {
        QueryKind::ResultStatusOnly { profile } => {
            check_codec(device, &profile)?;
            let families = family_videos(device);
            check_status_families(families.iter().map(|family| family.result_status))?;
        }
        QueryKind::VideoEncodeFeedback { profile, flags } => {
            let reported = video_capabilities(device, &profile)?.encode.feedback_flags;
            if !reported.contains(flags) {
                return Err(QueryError::Invalid(
                    "the encode profile doesn't report all the feedback asked for",
                )
                .into());
            }
        }
        _ => {}
    }
    Ok(())
}

/// The profile a video query pool is for, as a one-entry list; empty
/// for other kinds.
fn video_profile(kind: QueryKind) -> Vec<VideoProfile> {
    kind.video_profile().into_iter().collect()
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
        ray_tracing_maintenance1: features.has(Feature::RAY_TRACING_MAINTENANCE1),
        micromap: features.has(Feature::MICROMAP),
        mesh_queries: features
            .get::<vk::PhysicalDeviceMeshShaderFeaturesEXT>()
            .is_some_and(|f| f.mesh_shader_queries == vk::TRUE),
        video_encode: device
            .enabled_extensions()
            .contains(&ash::khr::video_encode_queue::NAME),
        video_queue: device
            .enabled_extensions()
            .contains(&ash::khr::video_queue::NAME),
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
