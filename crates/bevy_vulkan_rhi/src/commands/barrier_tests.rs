//! Device tests for where barriers may be recorded.

use alloc::sync::Arc;

use ash::vk;

use super::transfer_tests::transfer_image;
use super::{CommandError, CommandPool, CommandRecorder, QueueTransfer};
use crate::barrier::{Access, Contents};
use crate::buffer::Buffer;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageError};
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

/// The answer to each barrier on a crate image's `range`, moving it between
/// `families`, the first of which is the recorder's.
///
/// # Safety
/// The list must never be submitted.
unsafe fn image_barriers(
    recorder: &mut CommandRecorder<'_>,
    image: &Arc<Image>,
    range: vk::ImageSubresourceRange,
    families: (u32, u32),
) -> [Result<(), VulkanError>; 3] {
    let (here, there) = families;
    let leaving = QueueTransfer {
        src_family: here,
        dst_family: there,
        before: &WRITE,
        after: &[Access::TransferRead],
        contents: Contents::Keep,
    };
    let coming = QueueTransfer {
        src_family: there,
        dst_family: here,
        ..leaving
    };
    // SAFETY: the caller vouches that nothing runs.
    unsafe {
        [
            recorder.image_barrier_on(image, range, leaving.before, leaving.after, Contents::Keep),
            recorder.release_image(image, range, &leaving),
            recorder.acquire_image(image, range, &coming),
        ]
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn image_barriers_refuse_ranges_outside_the_image() {
    let Some(test) = test_device("image_barriers_refuse_ranges_outside_the_image") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = transfer_image(&fixture, vk::SampleCountFlags::TYPE_1);
    let mut pool = CommandPool::new(&fixture.timeline, "ranges").unwrap();
    let mut recorder = pool.begin().unwrap();
    let whole = full_range(&image);
    let outside = "the range's levels and layers aren't all in the image";
    let cases = [
        (whole.base_mip_level(9), outside),
        (whole.level_count(0), outside),
        (whole.layer_count(2), outside),
        (
            whole.aspect_mask(vk::ImageAspectFlags::DEPTH),
            "the image's format lacks the range's aspects",
        ),
    ];
    let here = recorder.family();
    for families in [(here, here), (here, here + 1)] {
        for (range, reason) in cases {
            // SAFETY: the list is never submitted.
            for result in unsafe { image_barriers(&mut recorder, &image, range, families) } {
                assert!(
                    matches!(result, Err(VulkanError::Image(ImageError::Invalid(why))) if why == reason),
                    "{result:?} for {range:?} from {families:?}"
                );
            }
        }
    }
    drop(recorder.finish().unwrap());
    drop((image, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn host_accesses_dont_cross_queue_families() {
    let Some(test) = test_device("host_accesses_dont_cross_queue_families") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = transfer_image(&fixture, vk::SampleCountFlags::TYPE_1);
    let usage = vk::BufferUsageFlags::TRANSFER_SRC;
    let buffer = fixture.buffer(&[0; 64], usage, MemoryUsage::Upload);
    let mut pool = CommandPool::new(&fixture.timeline, "host").unwrap();
    let mut recorder = pool.begin().unwrap();
    let here = recorder.family();
    let leaving = QueueTransfer {
        src_family: here,
        dst_family: here + 1,
        before: &[Access::HostWrite],
        after: &[Access::TransferRead],
        contents: Contents::Keep,
    };
    let coming = QueueTransfer {
        src_family: here + 1,
        dst_family: here,
        before: &WRITE,
        after: &[Access::HostRead],
        contents: Contents::Keep,
    };
    // The other half of each has the same host access on its far side.
    let read_there = QueueTransfer {
        before: &WRITE,
        after: &[Access::HostRead],
        ..leaving
    };
    let written_there = QueueTransfer {
        before: &[Access::HostWrite],
        after: &[Access::TransferRead],
        ..coming
    };
    let staying = QueueTransfer {
        dst_family: here,
        ..leaving
    };
    let range = full_range(&image);
    // SAFETY: the list is never submitted.
    let (refused, stayed) = unsafe {
        (
            [
                recorder.release_buffer(&buffer, &leaving),
                recorder.acquire_buffer(&buffer, &coming),
                recorder.release_image(&image, range, &leaving),
                recorder.acquire_image(&image, range, &coming),
                recorder.release_buffer(&buffer, &read_there),
                recorder.acquire_buffer(&buffer, &written_there),
                recorder.release_image(&image, range, &read_there),
                recorder.acquire_image(&image, range, &written_there),
            ],
            recorder.release_buffer(&buffer, &staying),
        )
    };
    for result in refused {
        assert_eq!(
            refusal(result),
            "host accesses are ordered by barriers on the family that owns the resource"
        );
    }
    stayed.unwrap();
    drop(recorder.finish().unwrap());
    drop((image, buffer, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn barriers_on_raw_images_refuse_empty_ranges() {
    let Some(test) = test_device("barriers_on_raw_images_refuse_empty_ranges") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = transfer_image(&fixture, vk::SampleCountFlags::TYPE_1);
    let mut pool = CommandPool::new(&fixture.timeline, "ranges").unwrap();
    let mut recorder = pool.begin().unwrap();
    let whole = full_range(&image);
    for range in [
        whole.aspect_mask(vk::ImageAspectFlags::empty()),
        whole.level_count(0),
        whole.layer_count(0),
    ] {
        let read = [Access::TransferRead];
        // SAFETY: the list is never submitted.
        let barrier =
            unsafe { recorder.image_barrier(image.raw(), range, &WRITE, &read, Contents::Keep) };
        assert_eq!(
            refusal(barrier),
            "an image barrier covers at least one aspect, level and layer"
        );
    }
    drop(recorder.finish().unwrap());
    drop((image, pool, fixture));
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
