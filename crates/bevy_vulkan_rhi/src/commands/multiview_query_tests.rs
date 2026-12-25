//! Device tests for queries in multiview rendering, which uses one for each
//! view.

use alloc::sync::Arc;

use ash::vk;

use super::{CommandPool, CommandRecorder};
use crate::device_request::DeviceRequest;
use crate::pipeline::triangle_scene::area;
use crate::query::{QueryError, QueryKind, QueryPool};
use crate::test_fixture::{assert_refused, empty_framebuffer_of_views, Fixture};
use crate::test_support::test_device_with;

const VIEWS: u32 = 0b101;

struct Pools {
    occlusion: Arc<QueryPool>,
    timestamps: Arc<QueryPool>,
}

/// Uses the queries from 0, which the pools of 3 have for both views, after
/// asserting that ones from 2 are refused.
///
/// # Safety
/// Rendering of `VIEWS` must be in progress, and the queries reset.
unsafe fn use_queries(recorder: &mut CommandRecorder<'_>, pools: &Pools) {
    let past = QueryError::OutOfRange {
        first: 2,
        count: 2,
        size: 3,
    };
    let stage = vk::PipelineStageFlags2::ALL_COMMANDS;
    // SAFETY: the caller vouches for the queries, and refusals record
    // nothing.
    unsafe {
        let begun = recorder.begin_query(&pools.occlusion, 2, false);
        assert_refused(begun, past);
        let written = recorder.write_timestamp(&pools.timestamps, 2, stage);
        assert_refused(written, past);
        recorder.begin_query(&pools.occlusion, 0, false).unwrap();
        recorder.end_query(&pools.occlusion, 0).unwrap();
        recorder
            .write_timestamp(&pools.timestamps, 0, stage)
            .unwrap();
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn queries_in_multiview_rendering_need_one_for_each_view() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    let name = "queries_in_multiview_rendering_need_one_for_each_view";
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let framebuffer = empty_framebuffer_of_views(&test.device, VIEWS);
    let queries = |kind| QueryPool::new(&test.device, "queries", kind, 3).unwrap();
    let pools = Pools {
        occlusion: queries(QueryKind::Occlusion),
        timestamps: queries(QueryKind::Timestamp),
    };
    let info = vk::RenderingInfo::default()
        .render_area(area())
        .view_mask(VIEWS);
    let mut pool = CommandPool::new(&fixture.timeline, "views").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: only this list uses the queries, which it resets before each
    // rendering, and neither rendering has attachments.
    unsafe {
        recorder.reset_queries(&pools.occlusion, 0, 3).unwrap();
        recorder.reset_queries(&pools.timestamps, 0, 3).unwrap();
        recorder.begin_rendering(&info).unwrap();
        use_queries(&mut recorder, &pools);
        recorder.end_rendering();
        recorder.reset_queries(&pools.occlusion, 0, 3).unwrap();
        recorder.reset_queries(&pools.timestamps, 0, 3).unwrap();
        recorder
            .begin_render_pass(&framebuffer, area(), &[])
            .unwrap();
        use_queries(&mut recorder, &pools);
        recorder.end_render_pass().unwrap();
    }
    drop(recorder.finish().unwrap());
    drop((pool, pools, framebuffer, fixture));
    test.finish();
}
