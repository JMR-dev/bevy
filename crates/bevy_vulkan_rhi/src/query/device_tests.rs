//! Device tests for query pools and calibrated timestamps.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{calibrated_timestamps, time_domains, QueryError, QueryKind, QueryPool};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, QueueTimeline};
use crate::descriptor::DescriptorAllocator;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::compute_tests::{scale_layout, scale_set, storage, COMPUTE, SCALE, VALUES};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::{ComputePipelineDesc, Pipeline, ShaderStage};
use crate::queue_selection::QueueRole;
use crate::test_support::{offers, test_device, test_device_with, TestDevice};

const INVOCATIONS: vk::QueryPipelineStatisticFlags =
    vk::QueryPipelineStatisticFlags::COMPUTE_SHADER_INVOCATIONS;
const TOP: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::TOP_OF_PIPE;

/// A device with the query features on, and whichever calibrated
/// timestamps extension it offers, KHR first.
fn query_device(test_name: &'static str) -> Option<TestDevice> {
    let mut request = DeviceRequest::default();
    request.features.enable_core(|f| {
        f.pipeline_statistics_query(true)
            .occlusion_query_precise(true)
    });
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.host_query_reset(true));
    let khr = ash::khr::calibrated_timestamps::NAME;
    let ext = ash::ext::calibrated_timestamps::NAME;
    if offers(test_name, khr)? {
        request.extensions.push(khr);
    } else if offers(test_name, ext)? {
        request.extensions.push(ext);
    }
    test_device_with(test_name, &request)
}

fn readback(allocator: &Arc<MemoryAllocator>, size: u64) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "query results",
        size,
        usage: vk::BufferUsageFlags::TRANSFER_DST,
        memory: MemoryUsage::Readback,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

fn scale_pipeline(
    test: &TestDevice,
    layout: &Arc<crate::descriptor::PipelineLayout>,
) -> Arc<Pipeline> {
    let module = test_module(&test.device, "scale", SCALE);
    let stage = ShaderStage::new(COMPUTE, &module);
    test_pipelines::compute(&ComputePipelineDesc::new("scale", layout, stage)).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn counts_and_times_a_dispatch() {
    let Some(test) = query_device("counts_and_times_a_dispatch") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let source = storage(&allocator, "source", MemoryUsage::Upload);
    let destination = storage(&allocator, "destination", MemoryUsage::Readback);
    let (layouts, layout) = scale_layout(&test);
    let descriptors = DescriptorAllocator::new(&test.device);
    let set = scale_set(&descriptors, &layout, (&source, &destination));
    let pipeline = scale_pipeline(&test, &layout);

    let statistics = QueryPool::new(
        &test.device,
        "statistics",
        QueryKind::PipelineStatistics(INVOCATIONS),
        1,
    )
    .unwrap();
    let timestamps = QueryPool::new(&test.device, "timestamps", QueryKind::Timestamp, 2).unwrap();
    // SAFETY: no submission has used the pool.
    unsafe { statistics.reset(0, 1) }.unwrap();
    // SAFETY: the query was reset just above.
    assert_eq!(unsafe { statistics.results(0, 1) }.unwrap(), vec![None]);
    let copied = readback(&allocator, 32);

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "queries").unwrap();
    let clock = pool
        .timestamp_clock()
        .expect("graphics queues have timestamps");
    let mut recorder = pool.begin().unwrap();
    recorder.bind_pipeline(&pipeline).unwrap();
    recorder
        .bind_descriptor_sets(vk::PipelineBindPoint::COMPUTE, &layout, 0, &[&set], &[])
        .unwrap();
    recorder
        .push_constants(&layout, COMPUTE, 0, &3_u32.to_ne_bytes())
        .unwrap();
    // SAFETY: only this list uses the queries, and the statistics query
    // was reset on the host above. Refused calls record nothing.
    unsafe {
        recorder.reset_queries(&timestamps, 0, 2).unwrap();
        assert!(recorder.begin_query(&timestamps, 0, false).is_err());
        assert!(recorder.begin_query(&statistics, 0, true).is_err());
        assert!(recorder.end_query(&statistics, 0).is_err());
        assert!(recorder.write_timestamp(&statistics, 0, TOP).is_err());
        assert!(recorder.write_timestamp(&timestamps, 2, TOP).is_err());
        let two_stages = TOP | vk::PipelineStageFlags2::COMPUTE_SHADER;
        assert!(recorder
            .write_timestamp(&timestamps, 0, two_stages)
            .is_err());

        recorder.write_timestamp(&timestamps, 0, TOP).unwrap();
        recorder.begin_query(&statistics, 0, false).unwrap();
        recorder.dispatch(VALUES / 64, 1, 1).unwrap();
        recorder.end_query(&statistics, 0).unwrap();
        let end = vk::PipelineStageFlags2::COMPUTE_SHADER;
        recorder.write_timestamp(&timestamps, 1, end).unwrap();

        let off_alignment = recorder.copy_query_results(&timestamps, (0, 1), (&copied, 4), true);
        assert_eq!(
            off_alignment.unwrap_err().to_string(),
            "64-bit results are copied to 8-byte aligned offsets"
        );
        let past_the_end = recorder.copy_query_results(&timestamps, (0, 2), (&copied, 8), true);
        assert_eq!(
            past_the_end.unwrap_err().to_string(),
            "the results run past the buffer's end"
        );
        recorder
            .copy_query_results(&timestamps, (0, 2), (&copied, 0), true)
            .unwrap();
    }
    recorder
        .buffer_barrier(&copied, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());

    // SAFETY: the query was reset on the host before its submission.
    let invocations = unsafe { statistics.results(0, 1) }.unwrap()[0]
        .clone()
        .unwrap()[0];
    assert!(
        invocations >= u64::from(VALUES),
        "{invocations} invocations"
    );
    // SAFETY: the finished submission reset both queries first.
    let host: Vec<u64> = unsafe { timestamps.results(0, 2) }
        .unwrap()
        .into_iter()
        .map(|values| values.expect("available after the wait")[0])
        .collect();
    let mut bytes = [0_u8; 32];
    copied.map().unwrap().read(0, &mut bytes).unwrap();
    let words: Vec<u64> = bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|w| u64::from_ne_bytes(*w))
        .collect();
    assert_eq!((words[0], words[2]), (host[0], host[1]));
    assert!(words[1] != 0 && words[3] != 0, "both copied as available");
    let elapsed = clock.elapsed_ns(host[0], host[1]);
    assert!(elapsed < 10e9, "the dispatch took {elapsed} ns");

    timeline.maintain(usize::MAX);
    drop((pool, timeline, pipeline, set, descriptors, layout, layouts));
    drop((
        statistics,
        timestamps,
        copied,
        source,
        destination,
        allocator,
    ));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_unpaired_queries_and_missing_features() {
    let Some(test) = test_device("refuses_unpaired_queries_and_missing_features") else {
        return;
    };
    let statistics = QueryKind::PipelineStatistics(INVOCATIONS);
    assert!(matches!(
        QueryPool::new(&test.device, "statistics", statistics, 1),
        Err(VulkanError::Query(QueryError::FeatureNotEnabled(_)))
    ));
    let occlusion = QueryPool::new(&test.device, "occlusion", QueryKind::Occlusion, 2).unwrap();
    // SAFETY: refused before calling Vulkan: host reset is off.
    assert!(unsafe { occlusion.reset(0, 2) }.is_err());
    assert!(matches!(
        calibrated_timestamps(&test.device, &[vk::TimeDomainKHR::DEVICE]),
        Err(VulkanError::Query(QueryError::NeedsExtension(_)))
    ));

    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let copied = readback(&allocator, 32);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "queries").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: only this list uses the pool.
    unsafe {
        recorder.reset_queries(&occlusion, 0, 2).unwrap();
        assert!(
            recorder.begin_query(&occlusion, 0, true).is_err(),
            "precise is off"
        );
        recorder.begin_query(&occlusion, 0, false).unwrap();
        assert!(
            recorder.begin_query(&occlusion, 1, false).is_err(),
            "one occlusion query at a time"
        );
        let active = recorder.reset_queries(&occlusion, 0, 2);
        assert!(
            matches!(
                active,
                Err(VulkanError::Query(QueryError::Invalid(
                    "a query being reset is still active"
                )))
            ),
            "{active:?}"
        );
        recorder.reset_queries(&occlusion, 1, 1).unwrap();
        for range in [(0, 1), (0, 2)] {
            let active = recorder.copy_query_results(&occlusion, range, (&copied, 0), false);
            assert!(
                matches!(
                    active,
                    Err(VulkanError::Query(QueryError::Invalid(
                        "a query being copied is still active"
                    )))
                ),
                "{range:?}: {active:?}"
            );
        }
        recorder
            .copy_query_results(&occlusion, (1, 1), (&copied, 0), false)
            .unwrap();
    }
    assert!(matches!(
        recorder.finish(),
        Err(VulkanError::Query(QueryError::StillActive(1)))
    ));
    drop((pool, timeline, occlusion, copied, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn samples_device_and_host_clocks_together() {
    let name = "samples_device_and_host_clocks_together";
    let Some(test) = query_device(name) else {
        return;
    };
    let domains = match time_domains(&test.device) {
        Ok(domains) => domains,
        Err(VulkanError::Query(QueryError::NeedsExtension(extension))) => {
            crate::test_support::skip(name, &extension);
            return test.finish();
        }
        Err(error) => panic!("{error}"),
    };
    assert!(domains.contains(&vk::TimeDomainKHR::DEVICE), "{domains:?}");
    let pair = [
        vk::TimeDomainKHR::DEVICE,
        vk::TimeDomainKHR::CLOCK_MONOTONIC,
    ];
    if !domains.contains(&pair[1]) {
        crate::test_support::skip(name, &"no CLOCK_MONOTONIC domain");
        return test.finish();
    }
    assert!(calibrated_timestamps(&test.device, &[]).is_err());
    let unsupported = vk::TimeDomainKHR::QUERY_PERFORMANCE_COUNTER;
    assert!(calibrated_timestamps(&test.device, &[unsupported]).is_err());
    let repeated = calibrated_timestamps(&test.device, &[pair[0], pair[1], pair[0]]);
    assert!(
        matches!(
            repeated,
            Err(VulkanError::Query(QueryError::Invalid(
                "each time domain is sampled once per call"
            )))
        ),
        "{repeated:?}"
    );

    let (first, deviation) = calibrated_timestamps(&test.device, &pair).unwrap();
    std::thread::sleep(Duration::from_millis(2));
    let (second, _) = calibrated_timestamps(&test.device, &pair).unwrap();
    let host_ns = second[1] - first[1];
    assert!(host_ns >= 2_000_000, "{host_ns} ns on the host clock");
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let clock = CommandPool::new(&timeline, "clock")
        .unwrap()
        .timestamp_clock()
        .unwrap();
    let device_ns = clock.elapsed_ns(first[0], second[0]);
    // The clocks run at the same rate, within the sampling gaps.
    let gap = (device_ns - host_ns as f64).abs();
    assert!(
        gap < 1e6 + deviation as f64 * 2.0,
        "device {device_ns} ns, host {host_ns} ns"
    );
    drop(timeline);
    test.finish();
}
