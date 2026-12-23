//! Device tests for where barriers may be recorded.

use alloc::sync::Arc;

use ash::vk;

use super::{CommandError, CommandPool, CommandRecorder, QueueTransfer};
use crate::barrier::{Access, Contents};
use crate::buffer::Buffer;
use crate::error::VulkanError;
use crate::image::full_range;
use crate::memory::MemoryUsage;
use crate::pipeline::triangle_scene::{area, TriangleScene};
use crate::test_fixture::{empty_framebuffer, Fixture};
use crate::test_support::test_device;

const WRITE: [Access; 1] = [Access::TransferWrite];
const READ: [Access; 1] = [Access::VertexBuffer];

/// The answer to each kind of barrier, none of which rendering allows.
fn barriers(
    recorder: &mut CommandRecorder<'_>,
    scene: &TriangleScene,
    buffer: &Arc<Buffer>,
) -> [Result<(), VulkanError>; 4] {
    let family = recorder.family();
    let transfer = QueueTransfer {
        src_family: family,
        dst_family: family + 1,
        before: &WRITE,
        after: &READ,
        contents: Contents::Keep,
    };
    let range = full_range(&scene.image);
    let keep = Contents::Keep;
    // SAFETY: refused before anything is recorded.
    let (image, release) = unsafe {
        (
            recorder.image_barrier_on(&scene.image, range, &WRITE, &[Access::TransferRead], keep),
            recorder.release_buffer(buffer, &transfer),
        )
    };
    [
        recorder.memory_barrier(&WRITE, &READ),
        recorder.buffer_barrier(buffer, &WRITE, &READ),
        image,
        release,
    ]
}

/// Why a barrier was refused.
fn refusal(result: Result<(), VulkanError>) -> &'static str {
    match result {
        Err(VulkanError::Command(
            CommandError::InsideRendering(reason) | CommandError::Invalid(reason),
        )) => reason,
        other => panic!("not refused for its place: {other:?}"),
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn dynamic_rendering_refuses_barriers() {
    let Some(test) = test_device("dynamic_rendering_refuses_barriers") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let scene = TriangleScene::new(&test);
    let usage = vk::BufferUsageFlags::VERTEX_BUFFER;
    let buffer = fixture.buffer(&[0; 64], usage, MemoryUsage::Upload);
    let mut pool = CommandPool::new(&fixture.timeline, "barriers").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh.
    unsafe { scene.begin(&mut recorder) };
    let not_local = "barriers other than for local reads";
    assert_eq!(
        barriers(&mut recorder, &scene, &buffer).map(refusal),
        [not_local, not_local, not_local, "ownership transfers"]
    );
    // SAFETY: rendering began above.
    unsafe { recorder.end_rendering() };
    recorder.memory_barrier(&WRITE, &READ).unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, buffer, scene, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn render_passes_refuse_barriers() {
    let Some(test) = test_device("render_passes_refuse_barriers") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let scene = TriangleScene::new(&test);
    let usage = vk::BufferUsageFlags::VERTEX_BUFFER;
    let buffer = fixture.buffer(&[0; 64], usage, MemoryUsage::Upload);
    let framebuffer = empty_framebuffer(&test.device);
    let mut pool = CommandPool::new(&fixture.timeline, "barriers").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: there are no attachments to order.
    unsafe { recorder.begin_render_pass(&framebuffer, area(), &[]) }.unwrap();
    let dependencies = "a render pass orders its work with subpass dependencies, not barriers";
    assert_eq!(
        barriers(&mut recorder, &scene, &buffer).map(refusal),
        [
            dependencies,
            dependencies,
            dependencies,
            "ownership transfers"
        ]
    );
    // SAFETY: nothing begun inside the pass is active.
    unsafe { recorder.end_render_pass() }.unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, framebuffer, buffer, scene, fixture));
    test.finish();
}
