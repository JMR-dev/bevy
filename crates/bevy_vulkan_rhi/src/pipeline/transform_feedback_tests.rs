//! Device tests for transform feedback: capturing a draw's vertices,
//! counting them, drawing the capture again, and the refusals.

use alloc::sync::Arc;

use ash::vk;

use super::triangle_scene::{
    area, pixel, submit_and_wait, vertex_bytes, viewport, TriangleScene, INSIDE, SIZE,
};
use super::{GraphicsPipelineDesc, Pipeline, Subpass};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{
    CommandError, CommandPool, CommandRecorder, FeedbackBuffer, QueueTimeline, SecondaryUsage,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::test_pipelines;
use crate::query::{QueryError, QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::render_pass::{
    AttachmentReference, Framebuffer, RenderPass, RenderPassDesc, SubpassDesc,
};
use crate::test_fixture::{assert_refused, empty_framebuffer_of_views};
use crate::test_support::{support_for, test_device_with, TestDevice};

const CAPTURE: &[u8] = include_bytes!("../test_shaders/capture.vert.spv");
/// The triangle's vertex stride, which the capture keeps.
const STRIDE: u32 = 24;

/// A device with transform feedback.
fn feedback_device(test_name: &'static str) -> Option<TestDevice> {
    let extensions = [ash::ext::transform_feedback::NAME];
    support_for(test_name, &extensions, &["transformFeedback"])?;
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    request
        .features
        .enable(|f: vk::PhysicalDeviceTransformFeedbackFeaturesEXT| f.transform_feedback(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    test_device_with(test_name, &request)
}

/// A host-readable buffer of `size` bytes.
fn readable(test: &TestDevice, name: &str, size: u64, usage: vk::BufferUsageFlags) -> Arc<Buffer> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = BufferDesc {
        name,
        size,
        usage,
        memory: MemoryUsage::Readback,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&allocator, &desc).unwrap()
}

/// Where the capture goes, how many bytes it took, and the stream query
/// counting its primitives.
struct Capture {
    vertices: Arc<Buffer>,
    counter: Arc<Buffer>,
    queries: Arc<QueryPool>,
}

impl Capture {
    fn new(test: &TestDevice) -> Self {
        let vertices = readable(
            test,
            "captured",
            u64::from(STRIDE * 3),
            vk::BufferUsageFlags::TRANSFORM_FEEDBACK_BUFFER_EXT
                | vk::BufferUsageFlags::VERTEX_BUFFER,
        );
        let counter = readable(
            test,
            "counter",
            4,
            vk::BufferUsageFlags::TRANSFORM_FEEDBACK_COUNTER_BUFFER_EXT
                | vk::BufferUsageFlags::INDIRECT_BUFFER,
        );
        let queries = QueryPool::new(
            &test.device,
            "stream",
            QueryKind::TransformFeedbackStream,
            1,
        )
        .unwrap();
        Self {
            vertices,
            counter,
            queries,
        }
    }

    /// Draws the triangle into `scene`'s fresh target with `pipeline`,
    /// capturing its vertices and counting them on stream 0.
    ///
    /// # Safety
    ///
    /// `scene`'s target is fresh, and nothing else uses the capture's
    /// buffers and query until the list finishes.
    unsafe fn record(
        &self,
        recorder: &mut CommandRecorder<'_>,
        scene: &TriangleScene,
        pipeline: &Arc<Pipeline>,
    ) {
        let whole = FeedbackBuffer {
            buffer: &self.vertices,
            offset: 0,
            size: None,
        };
        // SAFETY: the query and buffers are fresh, and the caller vouches
        // nothing else uses them.
        unsafe {
            recorder.reset_queries(&self.queries, 0, 1).unwrap();
            scene.begin(recorder);
            bind_triangle(recorder, pipeline, &scene.vertices);
            recorder
                .bind_transform_feedback_buffers(0, &[whole])
                .unwrap();
            recorder.begin_stream_query(&self.queries, 0, 0).unwrap();
            recorder.begin_transform_feedback(0, &[None]).unwrap();
            recorder.draw(3, 1, 0, 0).unwrap();
            let counter = Some((&self.counter, 0));
            recorder.end_transform_feedback(0, &[counter]).unwrap();
            recorder.end_stream_query(&self.queries, 0, 0).unwrap();
            scene.end_and_copy(recorder);
        }
    }

    /// Orders the capture before its reuse as vertices and a draw count,
    /// and before host reads.
    fn barrier(&self, recorder: &mut CommandRecorder<'_>) {
        recorder
            .buffer_barrier(
                &self.vertices,
                &[Access::TransformFeedbackWrite],
                &[Access::VertexBuffer, Access::HostRead],
            )
            .unwrap();
        recorder
            .buffer_barrier(
                &self.counter,
                &[Access::TransformFeedbackCounterWrite],
                &[Access::TransformFeedbackCounterRead, Access::HostRead],
            )
            .unwrap();
    }
}

/// Binds `pipeline` with `vertices` and the whole target's viewport.
///
/// # Safety
///
/// Rendering is active.
unsafe fn bind_triangle(
    recorder: &mut CommandRecorder<'_>,
    pipeline: &Arc<Pipeline>,
    vertices: &Arc<Buffer>,
) {
    recorder.bind_pipeline(pipeline).unwrap();
    recorder.set_viewports(0, &[viewport()]).unwrap();
    recorder.set_scissors(0, &[area()]).unwrap();
    recorder.bind_vertex_buffers(0, &[(vertices, 0)]).unwrap();
}

fn read_bytes(buffer: &Buffer) -> Vec<u8> {
    let mut bytes = vec![0_u8; buffer.size() as usize];
    buffer.map().unwrap().read(0, &mut bytes).unwrap();
    bytes
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn captures_vertices_and_draws_them_again() {
    let Some(test) = feedback_device("captures_vertices_and_draws_them_again") else {
        return;
    };
    let captured = TriangleScene::new(&test);
    let redrawn = TriangleScene::new(&test);
    let capture_pipeline = captured
        .with_vertex_desc(&test, CAPTURE, |_| {}, test_pipelines::graphics)
        .unwrap();
    let pipeline = redrawn.pipeline(&test, |_| {}).unwrap();
    let capture = Capture::new(&test);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "transform feedback").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: both targets and the capture are fresh, and the barrier
    // orders the capture before the second draw reads it.
    unsafe {
        capture.record(&mut recorder, &captured, &capture_pipeline);
        capture.barrier(&mut recorder);
        redrawn.begin(&mut recorder);
        bind_triangle(&mut recorder, &pipeline, &capture.vertices);
        recorder
            .draw_indirect_byte_count((1, 0), (&capture.counter, 0), 0, STRIDE)
            .unwrap();
        redrawn.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());

    assert_eq!(read_bytes(&capture.vertices), vertex_bytes());
    assert_eq!(read_bytes(&capture.counter), (STRIDE * 3).to_ne_bytes());
    // One triangle written, and one needed.
    // SAFETY: the finished submission reset the query first.
    let results = unsafe { capture.queries.results(0, 1) }.unwrap();
    assert_eq!(results, vec![Some(vec![1, 1])]);
    for scene in [&captured, &redrawn] {
        assert_eq!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), INSIDE);
    }
    test.finish();
}

fn refused(result: Result<(), VulkanError>) -> CommandError {
    match result {
        Err(VulkanError::Command(error)) => error,
        other => panic!("expected a command refusal, got {other:?}"),
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_misplaced_transform_feedback() {
    let Some(test) = feedback_device("refuses_misplaced_transform_feedback") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .with_vertex_desc(&test, CAPTURE, |_| {}, test_pipelines::graphics)
        .unwrap();
    let capture = Capture::new(&test);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "feedback refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let unusable = FeedbackBuffer {
        buffer: &capture.counter,
        offset: 0,
        size: None,
    };
    let past_slots = FeedbackBuffer {
        buffer: &capture.vertices,
        offset: 0,
        size: None,
    };
    // SAFETY: every refused call records nothing; the target is fresh, no
    // draw follows the one capture begun, and the list is never ended.
    unsafe {
        assert!(matches!(
            refused(recorder.bind_transform_feedback_buffers(0, &[unusable])),
            CommandError::MissingUsage(_)
        ));
        assert!(matches!(
            refused(recorder.bind_transform_feedback_buffers(4, &[past_slots])),
            CommandError::OverLimit { .. }
        ));
        assert!(matches!(
            refused(recorder.begin_transform_feedback(0, &[])),
            CommandError::OutsideRendering(_)
        ));
        let past_pool = QueryError::OutOfRange {
            first: 1,
            count: 1,
            size: 1,
        };
        let begun = recorder.begin_stream_query(&capture.queries, 1, 0);
        assert_refused(begun, past_pool);
        scene.begin(&mut recorder);
        bind_triangle(&mut recorder, &pipeline, &scene.vertices);
        assert!(matches!(
            refused(recorder.draw_indirect_byte_count((1, 0), (&capture.counter, 0), 0, 0)),
            CommandError::Invalid(_)
        ));
        recorder.begin_transform_feedback(0, &[]).unwrap();
        assert!(matches!(
            refused(recorder.begin_transform_feedback(0, &[])),
            CommandError::AlreadyActive("transform feedback")
        ));
        assert!(matches!(
            refused(recorder.bind_transform_feedback_buffers(0, &[past_slots])),
            CommandError::AlreadyActive("transform feedback")
        ));
        assert!(matches!(
            refused(recorder.bind_pipeline(&pipeline)),
            CommandError::AlreadyActive("transform feedback")
        ));
        assert!(matches!(
            recorder.begin_stream_query(&capture.queries, 0, 4),
            Err(VulkanError::Command(CommandError::OverLimit { .. }))
        ));
    }
    assert!(matches!(
        recorder.finish(),
        Err(VulkanError::Command(CommandError::StillActive(_)))
    ));
    test.finish();
}

/// A render pass of two subpasses, each with one unused color attachment.
fn two_unused_subpasses(test: &TestDevice) -> Arc<RenderPass> {
    let unused = [AttachmentReference::UNUSED];
    let subpasses = [SubpassDesc::colors(&unused); 2];
    let desc = RenderPassDesc {
        name: "two subpasses",
        attachments: &[],
        subpasses: &subpasses,
        dependencies: &[],
        correlated_view_masks: &[],
    };
    RenderPass::new(&test.device, &desc).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn active_transform_feedback_refuses_subpasses_and_secondary_lists() {
    let name = "active_transform_feedback_refuses_subpasses_and_secondary_lists";
    let Some(test) = feedback_device(name) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let render_pass = two_unused_subpasses(&test);
    let build = |desc: &GraphicsPipelineDesc<'_>| {
        let subpass = Some(Subpass {
            render_pass: &render_pass,
            index: 0,
        });
        test_pipelines::graphics(&GraphicsPipelineDesc { subpass, ..*desc })
    };
    let pipeline = scene
        .with_vertex_desc(&test, CAPTURE, |_| {}, build)
        .unwrap();
    let extent = vk::Extent2D {
        width: SIZE,
        height: SIZE,
    };
    let framebuffer = Framebuffer::new(&render_pass, "no targets", &[], extent, 1).unwrap();
    let capture = Capture::new(&test);
    let whole = FeedbackBuffer {
        buffer: &capture.vertices,
        offset: 0,
        size: None,
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut secondary_pool = CommandPool::new(&timeline, "secondary").unwrap();
    let secondary = secondary_pool.begin_secondary(&SecondaryUsage::Standalone);
    let secondary = secondary.unwrap().finish().unwrap();
    let mut pool = CommandPool::new(&timeline, "subpasses").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder
        .bind_transform_feedback_buffers(0, &[whole])
        .unwrap();
    // SAFETY: there are no attachments to order, nothing is captured, and
    // the refused calls record nothing.
    unsafe {
        recorder
            .begin_render_pass(&framebuffer, area(), &[])
            .unwrap();
        bind_triangle(&mut recorder, &pipeline, &scene.vertices);
        recorder.begin_transform_feedback(0, &[None]).unwrap();
        for result in [
            recorder.next_subpass(),
            recorder.execute_commands(vec![secondary]),
        ] {
            let refusal = refused(result);
            assert!(
                matches!(refusal, CommandError::StillActive("transform feedback")),
                "{refusal:?}"
            );
        }
        recorder.end_transform_feedback(0, &[None]).unwrap();
        recorder.next_subpass().unwrap();
        recorder.end_render_pass().unwrap();
    }
    drop(recorder.finish().unwrap());
    drop((pool, secondary_pool, timeline, capture));
    drop((framebuffer, pipeline, render_pass, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn transform_feedback_needs_a_pipeline_and_bound_buffers() {
    let name = "transform_feedback_needs_a_pipeline_and_bound_buffers";
    let Some(test) = feedback_device(name) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .with_vertex_desc(&test, CAPTURE, |_| {}, test_pipelines::graphics)
        .unwrap();
    let capture = Capture::new(&test);
    let whole = FeedbackBuffer {
        buffer: &capture.vertices,
        offset: 0,
        size: None,
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "feedback needs").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh, nothing is captured, and the refused
    // calls record nothing.
    unsafe {
        scene.begin(&mut recorder);
        let unbound = refused(recorder.begin_transform_feedback(0, &[]));
        assert!(
            matches!(
                unbound,
                CommandError::Invalid("transform feedback needs a bound graphics pipeline")
            ),
            "{unbound:?}"
        );
        bind_triangle(&mut recorder, &pipeline, &scene.vertices);
        let no_buffers = refused(recorder.begin_transform_feedback(0, &[None]));
        assert!(
            matches!(
                no_buffers,
                CommandError::Invalid("transform feedback counters reach past the buffers bound")
            ),
            "{no_buffers:?}"
        );
        recorder
            .bind_transform_feedback_buffers(0, &[whole])
            .unwrap();
        recorder.begin_transform_feedback(0, &[None]).unwrap();
        recorder.end_transform_feedback(0, &[None]).unwrap();
        recorder.end_rendering();
    }
    drop(recorder.finish().unwrap());
    drop((pool, timeline, capture, pipeline, scene));
    test.finish();
}

/// Asserts transform feedback can't begin in the multiview rendering in
/// progress.
fn assert_multiview_refused(recorder: &mut CommandRecorder<'_>) {
    // SAFETY: refused before it records anything.
    let refusal = refused(unsafe { recorder.begin_transform_feedback(0, &[]) });
    assert!(
        matches!(
            refusal,
            CommandError::InsideRendering("transform feedback with multiview")
        ),
        "{refusal:?}"
    );
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn transform_feedback_refuses_multiview() {
    let Some(test) = feedback_device("transform_feedback_refuses_multiview") else {
        return;
    };
    let scene = TriangleScene::with_views(&test, 2);
    let framebuffer = empty_framebuffer_of_views(&test.device, 0b11);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "two views").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh.
    unsafe { scene.begin(&mut recorder) };
    assert_multiview_refused(&mut recorder);
    // SAFETY: rendering began above, and the pass has no attachments.
    unsafe {
        recorder.end_rendering();
        recorder
            .begin_render_pass(&framebuffer, area(), &[])
            .unwrap();
    }
    assert_multiview_refused(&mut recorder);
    // SAFETY: nothing begun inside the pass is active.
    unsafe { recorder.end_render_pass() }.unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, timeline, framebuffer, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn stream_queries_end_on_their_own_stream() {
    let Some(test) = feedback_device("stream_queries_end_on_their_own_stream") else {
        return;
    };
    let capture = Capture::new(&test);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "streams").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: only this list uses the query, and it is reset first.
    let ended = unsafe {
        recorder.reset_queries(&capture.queries, 0, 1).unwrap();
        recorder.begin_stream_query(&capture.queries, 0, 0).unwrap();
        recorder.end_stream_query(&capture.queries, 0, 1)
    };
    assert!(
        matches!(
            ended,
            Err(VulkanError::Query(QueryError::Invalid(
                "a stream query ends on the stream it began on"
            )))
        ),
        "{ended:?}"
    );
    // SAFETY: the query is still active.
    unsafe { recorder.end_stream_query(&capture.queries, 0, 0) }.unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, timeline, capture));
    test.finish();
}
