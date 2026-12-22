//! Device tests for image clears, copies, blits and resolves.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{CommandError, CommandPool, CommandRecorder, QueueTimeline};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, TestDevice};

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
const TRANSFER: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::TRANSFER_SRC.as_raw() | vk::ImageUsageFlags::TRANSFER_DST.as_raw(),
);
const RED: vk::ClearColorValue = vk::ClearColorValue {
    float32: [1.0, 0.0, 0.0, 1.0],
};
const SRC: vk::ImageLayout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
const DST: vk::ImageLayout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;

struct Fixture {
    allocator: Arc<MemoryAllocator>,
    timeline: Arc<QueueTimeline>,
    readback: Arc<Buffer>,
}

impl Fixture {
    fn new(test: &TestDevice) -> Self {
        let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
        let readback = Buffer::new(
            &allocator,
            &BufferDesc {
                name: "readback",
                size: 256,
                usage: vk::BufferUsageFlags::TRANSFER_DST,
                memory: MemoryUsage::Readback,
                lifetime: Lifetime::General,
                priority: None,
            },
        )
        .unwrap();
        let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
        Self {
            allocator,
            timeline,
            readback,
        }
    }

    fn image(
        &self,
        name: &str,
        format: vk::Format,
        size: u32,
        samples: vk::SampleCountFlags,
        usage: vk::ImageUsageFlags,
    ) -> Arc<Image> {
        let extent = vk::Extent3D {
            width: size,
            height: size,
            depth: 1,
        };
        Image::new(
            &self.allocator,
            &ImageDesc {
                extent,
                samples,
                ..ImageDesc::new(name, format, usage)
            },
        )
        .unwrap()
    }

    /// Records with `record`, submits, waits, and returns the readback bytes.
    fn run(&self, record: impl FnOnce(&mut CommandRecorder<'_>)) -> [u8; 256] {
        let mut pool = CommandPool::new(&self.timeline, "transfer").unwrap();
        let mut recorder = pool.begin().unwrap();
        record(&mut recorder);
        recorder
            .buffer_barrier(
                &self.readback,
                &[Access::TransferWrite],
                &[Access::HostRead],
            )
            .unwrap();
        let list = recorder.finish().unwrap();
        // SAFETY: no semaphores; tests order their commands with barriers.
        let submission = unsafe { self.timeline.submit(vec![list], &[], &[]) }.unwrap();
        assert!(self
            .timeline
            .wait(submission, Duration::from_secs(10))
            .unwrap());
        self.timeline.maintain(usize::MAX);
        let mut bytes = [0_u8; 256];
        self.readback.map().unwrap().read(0, &mut bytes).unwrap();
        bytes
    }
}

fn layers(aspect: vk::ImageAspectFlags) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers::default()
        .aspect_mask(aspect)
        .layer_count(1)
}

fn to_buffer(size: u32, offset: u64, aspect: vk::ImageAspectFlags) -> vk::BufferImageCopy {
    vk::BufferImageCopy::default()
        .buffer_offset(offset)
        .image_subresource(layers(aspect))
        .image_extent(vk::Extent3D {
            width: size,
            height: size,
            depth: 1,
        })
}

/// Moves `image` into transfer-destination layout, discarding its contents.
///
/// # Safety
/// No earlier command in the list may use `image`.
unsafe fn start_writing(recorder: &mut CommandRecorder<'_>, image: &Arc<Image>) {
    // SAFETY: the caller vouches that nothing earlier uses the image.
    unsafe {
        recorder.image_barrier_on(
            image,
            full_range(image),
            &[],
            &[Access::TransferWrite],
            Contents::Discard,
        )
    }
    .unwrap();
}

/// Moves `image` from transfer writes to transfer reads.
///
/// # Safety
/// `image` must be in transfer-destination layout.
unsafe fn finish_writing(recorder: &mut CommandRecorder<'_>, image: &Arc<Image>) {
    // SAFETY: the caller vouches for the layout.
    unsafe {
        recorder.image_barrier_on(
            image,
            full_range(image),
            &[Access::TransferWrite],
            &[Access::TransferRead],
            Contents::Keep,
        )
    }
    .unwrap();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn clears_copies_and_blits_images() {
    let Some(test) = test_device("clears_copies_and_blits_images") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let one = vk::SampleCountFlags::TYPE_1;
    let source = fixture.image("source", RGBA8, 4, one, TRANSFER);
    let copy = fixture.image("copy", RGBA8, 4, one, TRANSFER);
    let small = fixture.image("small", RGBA8, 2, one, TRANSFER);
    let color = vk::ImageAspectFlags::COLOR;
    let bytes = fixture.run(|recorder| {
        // SAFETY: each image moves through its layouts in order, and every
        // transfer is ordered by the barriers between them.
        unsafe {
            start_writing(recorder, &source);
            recorder
                .clear_color_image(&source, DST, RED, &[full_range(&source)])
                .unwrap();
            finish_writing(recorder, &source);
            start_writing(recorder, &copy);
            let region = vk::ImageCopy2::default()
                .src_subresource(layers(color))
                .dst_subresource(layers(color))
                .extent(vk::Extent3D {
                    width: 4,
                    height: 4,
                    depth: 1,
                });
            recorder
                .copy_image(&source, SRC, &copy, DST, &[region])
                .unwrap();
            finish_writing(recorder, &copy);
            start_writing(recorder, &small);
            let blit = vk::ImageBlit2::default()
                .src_subresource(layers(color))
                .src_offsets([vk::Offset3D::default(), vk::Offset3D { x: 4, y: 4, z: 1 }])
                .dst_subresource(layers(color))
                .dst_offsets([vk::Offset3D::default(), vk::Offset3D { x: 2, y: 2, z: 1 }]);
            recorder
                .blit_image(&source, SRC, &small, DST, &[blit], vk::Filter::LINEAR)
                .unwrap();
            finish_writing(recorder, &small);
            recorder
                .copy_image_to_buffer(&copy, SRC, &fixture.readback, &[to_buffer(4, 0, color)])
                .unwrap();
            recorder
                .copy_image_to_buffer(&small, SRC, &fixture.readback, &[to_buffer(2, 64, color)])
                .unwrap();
        }
    });
    assert!(
        bytes[..80].chunks(4).all(|texel| texel == [255, 0, 0, 255]),
        "{:?}",
        &bytes[..80]
    );
    drop((source, copy, small, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn resolves_multisampled_images_and_clears_depth() {
    let Some(test) = test_device("resolves_multisampled_images_and_clears_depth") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let one = vk::SampleCountFlags::TYPE_1;
    let msaa = fixture.image("msaa", RGBA8, 4, vk::SampleCountFlags::TYPE_4, TRANSFER);
    let resolved = fixture.image("resolved", RGBA8, 4, one, TRANSFER);
    let depth = fixture.image("depth", vk::Format::D32_SFLOAT, 4, one, TRANSFER);
    let color = vk::ImageAspectFlags::COLOR;
    let bytes = fixture.run(|recorder| {
        // SAFETY: as in the test above.
        unsafe {
            start_writing(recorder, &msaa);
            recorder
                .clear_color_image(&msaa, DST, RED, &[full_range(&msaa)])
                .unwrap();
            finish_writing(recorder, &msaa);
            start_writing(recorder, &resolved);
            let region = vk::ImageResolve2::default()
                .src_subresource(layers(color))
                .dst_subresource(layers(color))
                .extent(vk::Extent3D {
                    width: 4,
                    height: 4,
                    depth: 1,
                });
            recorder
                .resolve_image(&msaa, SRC, &resolved, DST, &[region])
                .unwrap();
            finish_writing(recorder, &resolved);
            start_writing(recorder, &depth);
            let half = vk::ClearDepthStencilValue {
                depth: 0.5,
                stencil: 0,
            };
            recorder
                .clear_depth_stencil_image(&depth, DST, half, &[full_range(&depth)])
                .unwrap();
            finish_writing(recorder, &depth);
            recorder
                .copy_image_to_buffer(&resolved, SRC, &fixture.readback, &[to_buffer(4, 0, color)])
                .unwrap();
            let depth_aspect = vk::ImageAspectFlags::DEPTH;
            recorder
                .copy_image_to_buffer(
                    &depth,
                    SRC,
                    &fixture.readback,
                    &[to_buffer(4, 64, depth_aspect)],
                )
                .unwrap();
        }
    });
    assert!(
        bytes[..64].chunks(4).all(|texel| texel == [255, 0, 0, 255]),
        "{:?}",
        &bytes[..64]
    );
    let depths: Vec<f32> = bytes[64..128]
        .chunks(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    assert!(depths.iter().all(|&d| d == 0.5), "{depths:?}");
    drop((msaa, resolved, depth, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn checks_image_transfer_arguments() {
    let Some(test) = test_device("checks_image_transfer_arguments") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let one = vk::SampleCountFlags::TYPE_1;
    let plain = fixture.image("plain", RGBA8, 4, one, TRANSFER);
    let sampled = fixture.image("sampled", RGBA8, 4, one, vk::ImageUsageFlags::SAMPLED);
    let mut pool = CommandPool::new(&fixture.timeline, "checks").unwrap();
    let mut recorder = pool.begin().unwrap();
    let region = vk::ImageResolve2::default();
    // SAFETY: every call fails its checks before recording anything.
    unsafe {
        let single = recorder.resolve_image(&plain, SRC, &plain, DST, &[region]);
        assert!(matches!(
            single,
            Err(VulkanError::Command(CommandError::SampleCount(_)))
        ));
        let cleared = recorder.clear_color_image(&sampled, DST, RED, &[full_range(&sampled)]);
        assert!(matches!(
            cleared,
            Err(VulkanError::Command(CommandError::MissingUsage(
                "TRANSFER_DST"
            )))
        ));
        let blit = recorder.blit_image(&sampled, SRC, &plain, DST, &[], vk::Filter::NEAREST);
        assert!(matches!(
            blit,
            Err(VulkanError::Command(CommandError::MissingUsage(
                "TRANSFER_SRC"
            )))
        ));
    }
    drop(recorder.finish().unwrap());
    drop((plain, sampled, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn copies_and_blits_check_sample_counts() {
    let Some(test) = test_device("copies_and_blits_check_sample_counts") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let one = vk::SampleCountFlags::TYPE_1;
    let single = fixture.image("single", RGBA8, 4, one, TRANSFER);
    let many = fixture.image("many", RGBA8, 4, vk::SampleCountFlags::TYPE_4, TRANSFER);
    let mut pool = CommandPool::new(&fixture.timeline, "samples").unwrap();
    let mut recorder = pool.begin().unwrap();
    let nearest = vk::Filter::NEAREST;
    // SAFETY: every call fails its checks before recording anything.
    let refusals = unsafe {
        let blit = "blits take single-sampled images";
        let copy = "copies need the same count in both images";
        [
            (
                recorder.blit_image(&many, SRC, &single, DST, &[], nearest),
                blit,
            ),
            (
                recorder.blit_image(&single, SRC, &many, DST, &[], nearest),
                blit,
            ),
            (recorder.copy_image(&many, SRC, &single, DST, &[]), copy),
            (recorder.copy_image(&single, SRC, &many, DST, &[]), copy),
        ]
    };
    for (refused, reason) in refusals {
        assert!(
            matches!(
                refused,
                Err(VulkanError::Command(CommandError::SampleCount(why))) if why == reason
            ),
            "{refused:?}"
        );
    }
    drop(recorder.finish().unwrap());
    drop((single, many, pool, fixture));
    test.finish();
}
