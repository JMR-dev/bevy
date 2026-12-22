//! Device tests for the state secondary lists start with.

use alloc::sync::Arc;

use ash::vk;

use super::{CommandError, CommandPool, CommandRecorder, SecondaryUsage};
use crate::barrier::{Access, Contents};
use crate::error::VulkanError;
use crate::image::full_range;
use crate::pipeline::triangle_scene::{
    area, pixel, submit_and_wait, viewport, TriangleScene, INSIDE, SIZE,
};
use crate::pipeline::Pipeline;
use crate::query::{QueryKind, QueryPool};
use crate::test_fixture::Fixture;
use crate::test_support::test_device;

/// Inside rendering to the triangle scene's target.
const IN_SCENE: SecondaryUsage<'static> = SecondaryUsage::InsideRendering {
    color_formats: &[vk::Format::R8G8B8A8_UNORM],
    depth_format: vk::Format::UNDEFINED,
    stencil_format: vk::Format::UNDEFINED,
    samples: vk::SampleCountFlags::TYPE_1,
};

/// Binds `pipeline` with everything the triangle reads.
fn bind_triangle(
    recorder: &mut CommandRecorder<'_>,
    pipeline: &Arc<Pipeline>,
    scene: &TriangleScene,
) {
    recorder.bind_pipeline(pipeline);
    recorder.set_viewports(0, &[viewport()]).unwrap();
    recorder.set_scissors(0, &[area()]).unwrap();
    recorder
        .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
        .unwrap();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_secondary_list_draws_inside_the_primarys_rendering() {
    let Some(test) = test_device("a_secondary_list_draws_inside_the_primarys_rendering") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let mut secondary_pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let mut secondary = secondary_pool.begin_secondary(&IN_SCENE).unwrap();
    bind_triangle(&mut secondary, &pipeline, &scene);
    // SAFETY: the pipeline and all it reads are bound.
    unsafe { secondary.draw(3, 1, 0, 0) }.unwrap();
    let secondary = secondary.finish().unwrap();

    let attachment = [vk::RenderingAttachmentInfo::default()
        .image_view(scene.view.raw())
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)];
    let info = vk::RenderingInfo::default()
        .flags(vk::RenderingFlags::CONTENTS_SECONDARY_COMMAND_BUFFERS)
        .render_area(area())
        .layer_count(1)
        .color_attachments(&attachment);
    let mut pool = CommandPool::new(&fixture.timeline, "primary").unwrap();
    let mut primary = pool.begin().unwrap();
    // SAFETY: the target is fresh, its view is retained, and the secondary
    // list was recorded for its format.
    unsafe {
        primary
            .image_barrier_on(
                &scene.image,
                full_range(&scene.image),
                &[],
                &[Access::ColorAttachmentWrite],
                Contents::Discard,
            )
            .unwrap();
        primary.retain(scene.view.clone());
        primary.begin_rendering(&info);
        primary.execute_commands(vec![secondary]).unwrap();
        scene.end_and_copy(&mut primary);
    }
    submit_and_wait(&fixture.timeline, primary.finish().unwrap());
    assert_eq!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), INSIDE);
    drop((pool, secondary_pool, pipeline, scene, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_secondary_list_for_rendering_refuses_commands_banned_there() {
    let Some(test) = test_device("a_secondary_list_for_rendering_refuses_commands_banned_there")
    else {
        return;
    };
    let fixture = Fixture::new(&test);
    let queries = QueryPool::new(&test.device, "queries", QueryKind::Occlusion, 1).unwrap();
    let mut pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let mut recorder = pool.begin_secondary(&IN_SCENE).unwrap();
    // SAFETY: refused before it records anything.
    let reset = unsafe { recorder.reset_queries(&queries, 0, 1) };
    assert!(matches!(
        reset,
        Err(VulkanError::Command(CommandError::InsideRendering(
            "query resets"
        )))
    ));
    // SAFETY: as above.
    let dispatch = unsafe { recorder.dispatch(1, 1, 1) };
    assert!(matches!(
        dispatch,
        Err(VulkanError::Command(CommandError::InsideRendering(
            "dispatches"
        )))
    ));
    drop(recorder.finish().unwrap());
    drop((pool, queries, fixture));
    test.finish();
}
