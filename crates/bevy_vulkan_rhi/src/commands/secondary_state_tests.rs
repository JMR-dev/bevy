//! Device tests for the state secondary lists start with.

use alloc::sync::Arc;

use ash::vk;

use super::secondary::check_inline_draws;
use super::{CommandError, CommandList, CommandPool, CommandRecorder, SecondaryUsage};
use crate::barrier::{Access, Contents};
use crate::descriptor::buffer::{DescriptorHeap, HeapKind};
use crate::descriptor::{
    BindingDesc, DescriptorError, PipelineLayout, SetBacking, SetLayoutCache, SetLayoutDesc,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::full_range;
use crate::pipeline::triangle_scene::{
    area, pixel, submit_and_wait, viewport, TriangleScene, INSIDE, SIZE,
};
use crate::pipeline::Pipeline;
use crate::query::{QueryError, QueryKind, QueryPool};
use crate::test_fixture::{empty_framebuffer, Fixture};
use crate::test_support::{test_device, test_device_offering};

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
    recorder.bind_pipeline(pipeline).unwrap();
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
        primary.begin_rendering(&info).unwrap();
        primary.execute_commands(vec![secondary]).unwrap();
        scene.end_and_copy(&mut primary);
    }
    submit_and_wait(&fixture.timeline, primary.finish().unwrap());
    assert_eq!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), INSIDE);
    drop((pool, secondary_pool, pipeline, scene, fixture));
    test.finish();
}

/// Why a draw is refused in rendering begun for secondary lists.
const DRAWN_ELSEWHERE: &str =
    "rendering begun with CONTENTS_SECONDARY_COMMAND_BUFFERS takes its draws from secondary lists";

#[test]
fn draws_go_inline_unless_only_secondary_lists_draw() {
    use vk::RenderingFlags as Flags;
    let secondary = Flags::CONTENTS_SECONDARY_COMMAND_BUFFERS;
    for flags in [
        Flags::empty(),
        Flags::SUSPENDING,
        secondary | Flags::CONTENTS_INLINE_EXT,
    ] {
        check_inline_draws(Some(flags)).unwrap();
    }
    for flags in [secondary, secondary | Flags::SUSPENDING] {
        let refused = check_inline_draws(Some(flags));
        assert!(
            matches!(refused, Err(CommandError::SecondaryContext(why)) if why == DRAWN_ELSEWHERE),
            "{flags:?}: {refused:?}"
        );
    }
    assert!(matches!(
        check_inline_draws(None),
        Err(CommandError::OutsideRendering("draws"))
    ));
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn rendering_for_secondary_lists_refuses_the_primarys_draws() {
    let Some(test) = test_device("rendering_for_secondary_lists_refuses_the_primarys_draws") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let info = vk::RenderingInfo::default()
        .flags(vk::RenderingFlags::CONTENTS_SECONDARY_COMMAND_BUFFERS)
        .render_area(area())
        .layer_count(1);
    let mut pool = CommandPool::new(&fixture.timeline, "primary").unwrap();
    let mut recorder = pool.begin().unwrap();
    bind_triangle(&mut recorder, &pipeline, &scene);
    // SAFETY: the rendering has no attachments, and the draw is refused.
    let drawn = unsafe {
        recorder.begin_rendering(&info).unwrap();
        let drawn = recorder.draw(3, 1, 0, 0);
        recorder.end_rendering();
        drawn
    };
    assert!(
        matches!(
            drawn,
            Err(VulkanError::Command(CommandError::SecondaryContext(why))) if why == DRAWN_ELSEWHERE
        ),
        "{drawn:?}"
    );
    drop(recorder.finish().unwrap());
    drop((pool, pipeline, scene, fixture));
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

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_list_with_open_rendering_refuses_to_finish() {
    let Some(test) = test_device("a_list_with_open_rendering_refuses_to_finish") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let scene = TriangleScene::new(&test);
    let mut pool = CommandPool::new(&fixture.timeline, "primary").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh.
    unsafe { scene.begin(&mut recorder) };
    assert!(matches!(
        recorder.finish(),
        Err(VulkanError::Command(CommandError::StillActive("rendering")))
    ));
    drop((pool, scene, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_secondary_list_leaves_the_primarys_rendering_open() {
    let Some(test) = test_device("a_secondary_list_leaves_the_primarys_rendering_open") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let mut pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let mut recorder = pool.begin_secondary(&IN_SCENE).unwrap();
    // SAFETY: ending inherited rendering does nothing, and the dispatch is
    // refused.
    let dispatch = unsafe {
        recorder.end_rendering();
        recorder.dispatch(1, 1, 1)
    };
    assert!(matches!(
        dispatch,
        Err(VulkanError::Command(CommandError::InsideRendering(
            "dispatches"
        )))
    ));
    drop(recorder.finish().unwrap());
    drop((pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_secondary_list_begins_no_render_pass() {
    let Some(test) = test_device("a_secondary_list_begins_no_render_pass") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let framebuffer = empty_framebuffer(&test.device);
    let mut pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let mut recorder = pool.begin_secondary(&SecondaryUsage::Standalone).unwrap();
    // SAFETY: there are no attachments to order.
    let begun = unsafe { recorder.begin_render_pass(&framebuffer, area(), &[]) };
    assert!(
        matches!(begun, Err(VulkanError::Command(CommandError::WrongLevel))),
        "{begun:?}"
    );
    drop(recorder.finish().unwrap());
    drop((pool, framebuffer, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_secondary_list_inherits_only_formats_it_can_render_to() {
    let name = "a_secondary_list_inherits_only_formats_it_can_render_to";
    let Some(test) = test_device(name) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let mut pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let usage = SecondaryUsage::InsideRendering {
        color_formats: &[vk::Format::D32_SFLOAT],
        depth_format: vk::Format::UNDEFINED,
        stencil_format: vk::Format::UNDEFINED,
        samples: vk::SampleCountFlags::TYPE_1,
    };
    let refused = pool.begin_secondary(&usage).map(drop);
    assert!(
        matches!(
            refused,
            Err(VulkanError::Command(CommandError::Invalid(
                "an inherited color format can't be a color attachment"
            )))
        ),
        "{refused:?}"
    );
    drop(pool.begin_secondary(&IN_SCENE).unwrap().finish().unwrap());
    drop((pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_secondary_list_inherits_no_more_colors_than_the_device_has() {
    let name = "a_secondary_list_inherits_no_more_colors_than_the_device_has";
    let Some(test) = test_device(name) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let mut pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let limit = test.device.limits().max_color_attachments;
    let formats = vec![vk::Format::UNDEFINED; usize::try_from(limit).unwrap() + 1];
    let inside = |color_formats| SecondaryUsage::InsideRendering {
        color_formats,
        depth_format: vk::Format::UNDEFINED,
        stencil_format: vk::Format::UNDEFINED,
        samples: vk::SampleCountFlags::TYPE_1,
    };
    let refused = pool.begin_secondary(&inside(&formats)).map(drop);
    assert!(
        matches!(
            refused,
            Err(VulkanError::Command(CommandError::OverLimit {
                what: "maxColorAttachments",
                value,
                max,
            })) if value == limit + 1 && max == limit
        ),
        "{refused:?}"
    );
    let accepted = pool.begin_secondary(&inside(&formats[1..])).unwrap();
    drop(accepted.finish().unwrap());
    drop((pool, fixture));
    test.finish();
}

/// Asserts lists executed in rendering begun with `info` are refused for
/// `reason`.
fn assert_context_refused(fixture: &Fixture, info: &vk::RenderingInfo<'_>, reason: &str) {
    let mut secondary_pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let secondary = secondary_pool.begin_secondary(&IN_SCENE).unwrap();
    let secondary = secondary.finish().unwrap();
    let mut pool = CommandPool::new(&fixture.timeline, "primary").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the rendering has no attachments, and the list is refused.
    let refused = unsafe {
        recorder.begin_rendering(info).unwrap();
        let refused = recorder.execute_commands(vec![secondary]);
        recorder.end_rendering();
        refused
    };
    assert!(
        matches!(
            refused,
            Err(VulkanError::Command(CommandError::SecondaryContext(why))) if why == reason
        ),
        "{refused:?}"
    );
    drop(recorder.finish().unwrap());
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn executed_lists_match_the_renderings_flags_and_views() {
    let name = "executed_lists_match_the_renderings_flags_and_views";
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let contents = vk::RenderingFlags::CONTENTS_SECONDARY_COMMAND_BUFFERS;
    let info = vk::RenderingInfo::default()
        .render_area(area())
        .layer_count(1);
    assert_context_refused(
        &fixture,
        &info.flags(contents | vk::RenderingFlags::SUSPENDING),
        "this list runs inside rendering with no flag but CONTENTS_SECONDARY_COMMAND_BUFFERS",
    );
    assert_context_refused(
        &fixture,
        &info.flags(contents).view_mask(0b11),
        "secondary lists don't run inside multiview rendering",
    );
    drop(fixture);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn lists_dont_execute_while_a_query_is_active() {
    let Some(test) = test_device("lists_dont_execute_while_a_query_is_active") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let queries = QueryPool::new(&test.device, "queries", QueryKind::Occlusion, 1).unwrap();
    let mut secondary_pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let secondary = empty_standalone(&mut secondary_pool);
    let mut pool = CommandPool::new(&fixture.timeline, "primary").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: only this list uses the query, and the lists are refused.
    let refused = unsafe {
        recorder.reset_queries(&queries, 0, 1).unwrap();
        recorder.begin_query(&queries, 0, false).unwrap();
        let refused = recorder.execute_commands(vec![secondary]);
        recorder.end_query(&queries, 0).unwrap();
        refused
    };
    assert!(
        matches!(refused, Err(VulkanError::Query(QueryError::StillActive(1)))),
        "{refused:?}"
    );
    drop(recorder.finish().unwrap());
    drop((pool, secondary_pool, queries, fixture));
    test.finish();
}

/// An empty list to execute outside rendering.
fn empty_standalone(pool: &mut CommandPool) -> CommandList {
    let recorder = pool.begin_secondary(&SecondaryUsage::Standalone);
    recorder.unwrap().finish().unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_draw_after_executing_lists_needs_its_state_again() {
    let Some(test) = test_device("a_draw_after_executing_lists_needs_its_state_again") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let mut secondary_pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let secondary = empty_standalone(&mut secondary_pool);
    let mut pool = CommandPool::new(&fixture.timeline, "primary").unwrap();
    let mut recorder = pool.begin().unwrap();
    bind_triangle(&mut recorder, &pipeline, &scene);
    // SAFETY: the target is fresh, and the first draw is refused.
    unsafe {
        recorder.execute_commands(vec![secondary]).unwrap();
        scene.begin(&mut recorder);
        assert!(matches!(
            recorder.draw(3, 1, 0, 0),
            Err(VulkanError::Command(CommandError::Invalid(
                "draws need a bound graphics pipeline or shader objects"
            )))
        ));
        bind_triangle(&mut recorder, &pipeline, &scene);
        recorder.draw(3, 1, 0, 0).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&fixture.timeline, recorder.finish().unwrap());
    assert_eq!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), INSIDE);
    drop((pool, secondary_pool, pipeline, scene, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn executing_lists_unbinds_descriptor_heaps() {
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::descriptor_buffer::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceDescriptorBufferFeaturesEXT| f.descriptor_buffer(true));
    let Some(test) = test_device_offering("executing_lists_unbinds_descriptor_heaps", &request)
    else {
        return;
    };
    let fixture = Fixture::new(&test);
    let kind = vk::DescriptorType::STORAGE_BUFFER;
    let desc = SetLayoutDesc {
        bindings: vec![BindingDesc::new(0, kind, 1, vk::ShaderStageFlags::COMPUTE)],
        backing: SetBacking::Buffer,
    };
    let set_layout = SetLayoutCache::new(&test.device).get(&desc).unwrap();
    let set_layouts = core::slice::from_ref(&set_layout);
    let layout = PipelineLayout::new(&test.device, "heap", set_layouts, &[]).unwrap();
    let heap = DescriptorHeap::new(&fixture.allocator, "heap", HeapKind::Resources, 4096).unwrap();
    let set = heap.allocate(&set_layout).unwrap();
    let mut secondary_pool = CommandPool::new(&fixture.timeline, "secondary").unwrap();
    let secondary = empty_standalone(&mut secondary_pool);
    let mut pool = CommandPool::new(&fixture.timeline, "primary").unwrap();
    let mut recorder = pool.begin().unwrap();
    let point = vk::PipelineBindPoint::COMPUTE;
    recorder.bind_descriptor_heaps(&[set.heap()]).unwrap();
    recorder
        .set_descriptor_buffer_offsets(point, &layout, 0, &[&set])
        .unwrap();
    // SAFETY: an empty list.
    unsafe { recorder.execute_commands(vec![secondary]) }.unwrap();
    assert!(matches!(
        recorder.set_descriptor_buffer_offsets(point, &layout, 0, &[&set]),
        Err(VulkanError::Descriptor(DescriptorError::Invalid(
            "bind the set's heap first"
        )))
    ));
    drop(recorder.finish().unwrap());
    drop((pool, secondary_pool, set, heap, layout, set_layout, fixture));
    test.finish();
}
