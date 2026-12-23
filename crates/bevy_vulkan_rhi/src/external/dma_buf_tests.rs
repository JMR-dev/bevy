//! Device tests for images with DRM format modifiers, and for sharing one
//! through a dma-buf: one image is cleared, released to the external queue
//! family and exported; a second imports it, acquires it and copies it out.

use alloc::sync::Arc;
use core::cell::Cell;
use std::os::fd::{AsRawFd, IntoRawFd};

use ash::vk;

use super::memory_fd::hand_over_on_success;
use super::support::{dma_buf_size, fd_type_bits};
use super::ExternalError;
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, QueueTimeline, QueueTransfer};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{drm_format_modifiers, full_range, Image, ImageDesc, ImageError};
use crate::memory::{
    AllocationRequest, AllocatorConfig, DedicatedRequirements, Lifetime, MemoryAllocator,
    MemoryBlock, MemoryTarget, MemoryUsage, RawExternal,
};
use crate::pipeline::triangle_scene::submit_and_wait;
use crate::queue_selection::QueueRole;
use crate::test_support::{skip, test_device_offering, TestDevice};

const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const SIDE: u32 = 64;
const COLOR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
const COLOR_BYTES: [u8; 4] = [255, 0, 255, 255];
/// `DRM_FORMAT_MOD_INVALID`, which no format offers.
const UNLISTED_MODIFIER: u64 = 0x00ff_ffff_ffff_ffff;

struct Fixture {
    test: TestDevice,
    allocator: Arc<MemoryAllocator>,
    timeline: Arc<QueueTimeline>,
}

fn fixture(test_name: &'static str) -> Option<Fixture> {
    let mut request = DeviceRequest::default();
    request.extensions.extend([
        ash::ext::image_drm_format_modifier::NAME,
        ash::khr::external_memory_fd::NAME,
        ash::ext::external_memory_dma_buf::NAME,
    ]);
    let test = test_device_offering(test_name, &request)?;
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    Some(Fixture {
        test,
        allocator,
        timeline,
    })
}

fn desc() -> ImageDesc<'static> {
    ImageDesc {
        extent: vk::Extent3D {
            width: SIDE,
            height: SIDE,
            depth: 1,
        },
        ..ImageDesc::new(
            "modified",
            FORMAT,
            vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST,
        )
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn makes_images_with_drm_format_modifiers() {
    let Some(fixture) = fixture("makes_images_with_drm_format_modifiers") else {
        return;
    };
    let listed = drm_format_modifiers(fixture.allocator.device(), FORMAT).unwrap();
    assert!(!listed.is_empty());
    let modifiers: Vec<u64> = listed.iter().map(|listed| listed.modifier).collect();
    let none = vk::ExternalMemoryHandleTypeFlags::empty();
    let image = Image::new_with_modifiers(&fixture.allocator, &desc(), &modifiers, none).unwrap();
    assert_eq!(image.tiling(), vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT);
    let chosen = image.drm_format_modifier().unwrap();
    assert!(modifiers.contains(&chosen), "{chosen:#x}");
    let planes = image.plane_layouts().unwrap();
    assert_eq!(planes.len(), 1);
    assert!(planes[0].row_pitch >= u64::from(SIDE) * 4);
    let optimal = Image::new(&fixture.allocator, &desc()).unwrap();
    assert!(optimal.drm_format_modifier().is_err());
    drop((image, optimal, fixture.timeline, fixture.allocator));
    fixture.test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn mutable_modifier_images_list_their_view_formats() {
    let test_name = "mutable_modifier_images_list_their_view_formats";
    let Some(fixture) = fixture(test_name) else {
        return;
    };
    let unlisted = ImageDesc {
        flags: vk::ImageCreateFlags::MUTABLE_FORMAT,
        ..desc()
    };
    let listed = ImageDesc {
        view_formats: &[FORMAT],
        ..unlisted
    };
    let modifiers: Vec<u64> = drm_format_modifiers(fixture.allocator.device(), FORMAT)
        .unwrap()
        .iter()
        .map(|listed| listed.modifier)
        .collect();
    let none = vk::ExternalMemoryHandleTypeFlags::empty();
    let make = |desc| Image::new_with_modifiers(&fixture.allocator, desc, &modifiers, none);
    let assert_refused = |made: Result<Arc<Image>, VulkanError>| {
        assert!(
            matches!(
                made,
                Err(VulkanError::Image(ImageError::Invalid(
                    "mutable images tiled by a DRM format modifier list their view formats"
                )))
            ),
            "{made:?}"
        );
    };
    assert_refused(make(&unlisted));
    make(&listed).unwrap();
    if let Some(source) = exportable_image(&fixture, test_name) {
        let exported = source.export_dma_buf().unwrap();
        // SAFETY: the source image was just exported to these planes, and the
        // refused import makes no image.
        let imported = unsafe { Image::import_dma_buf(&fixture.allocator, &unlisted, exported) };
        assert_refused(imported);
    }
    drop((fixture.timeline, fixture.allocator));
    fixture.test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn shares_an_image_through_a_dma_buf() {
    let test_name = "shares_an_image_through_a_dma_buf";
    let Some(fixture) = fixture(test_name) else {
        return;
    };
    if let Some(source) = exportable_image(&fixture, test_name) {
        clear_and_release(&fixture, &source);
        let exported = source.export_dma_buf().unwrap();
        // SAFETY: the export describes its own dma-buf.
        let imported =
            unsafe { Image::import_dma_buf(&fixture.allocator, &desc(), exported) }.unwrap();
        let pixels = acquire_and_read(&fixture, &imported);
        assert!(pixels.chunks(4).all(|pixel| pixel == COLOR_BYTES));
    }
    drop((fixture.timeline, fixture.allocator));
    fixture.test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_imports_whose_layout_does_not_fit() {
    let test_name = "refuses_imports_whose_layout_does_not_fit";
    let Some(fixture) = fixture(test_name) else {
        return;
    };
    if let Some(source) = exportable_image(&fixture, test_name) {
        let mut exported = source.export_dma_buf().unwrap();
        exported.planes.push(exported.planes[0]);
        // SAFETY: refused before Vulkan sees the dma-buf.
        let refused = unsafe { Image::import_dma_buf(&fixture.allocator, &desc(), exported) };
        assert!(
            matches!(refused, Err(VulkanError::Image(ImageError::Planes(_)))),
            "{refused:?}"
        );
        let mut exported = source.export_dma_buf().unwrap();
        exported.modifier = UNLISTED_MODIFIER;
        // SAFETY: refused before Vulkan sees the dma-buf.
        let refused = unsafe { Image::import_dma_buf(&fixture.allocator, &desc(), exported) };
        assert!(
            matches!(
                refused,
                Err(VulkanError::Image(ImageError::Unsupported { .. }))
            ),
            "{refused:?}"
        );
    }
    drop((fixture.timeline, fixture.allocator));
    fixture.test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_a_dma_buf_smaller_than_the_image() {
    let test_name = "refuses_a_dma_buf_smaller_than_the_image";
    let Some(fixture) = fixture(test_name) else {
        return;
    };
    if let Some(source) = exportable_image(&fixture, test_name) {
        let mut exported = source.export_dma_buf().unwrap();
        exported.planes[0].row_pitch *= 16;
        let larger = ImageDesc {
            extent: vk::Extent3D {
                width: SIDE * 16,
                height: SIDE * 16,
                depth: 1,
            },
            ..desc()
        };
        // SAFETY: refused before the dma-buf is imported.
        let refused = unsafe { Image::import_dma_buf(&fixture.allocator, &larger, exported) };
        assert_eq!(
            refused.unwrap_err().to_string(),
            "unsupported: imported memory smaller than the resource needs"
        );
    }
    drop((fixture.timeline, fixture.allocator));
    fixture.test.finish();
}

/// Asks the driver itself for more memory than a dma-buf has. The standard
/// library aborts the test when a descriptor is closed twice.
#[test]
#[ignore = "needs a Vulkan device"]
fn closes_the_descriptor_of_a_failed_import_once() {
    let test_name = "closes_the_descriptor_of_a_failed_import_once";
    let Some(fixture) = fixture(test_name) else {
        return;
    };
    if let Some(source) = exportable_image(&fixture, test_name) {
        let exported = source.export_dma_buf().unwrap();
        let imported = hand_over_on_success(exported.fd, |fd, taken| {
            import_bytes(&fixture.allocator, fd, 4 << 20, taken)
        });
        assert!(
            matches!(
                imported,
                Err(VulkanError::Call {
                    call: "vkAllocateMemory",
                    ..
                })
            ),
            "{imported:?}"
        );
    }
    drop((fixture.timeline, fixture.allocator));
    fixture.test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn an_import_takes_the_descriptor_once_memory_is_allocated() {
    let test_name = "an_import_takes_the_descriptor_once_memory_is_allocated";
    let Some(fixture) = fixture(test_name) else {
        return;
    };
    if let Some(source) = exportable_image(&fixture, test_name) {
        let fd = source.export_dma_buf().unwrap().fd;
        let size = dma_buf_size(&fd).unwrap();
        let taken = Cell::new(false);
        let imported = import_bytes(&fixture.allocator, fd.as_raw_fd(), size, &taken).unwrap();
        let _owned_by_vulkan = fd.into_raw_fd();
        assert!(taken.get());
        drop(imported);
    }
    drop((fixture.timeline, fixture.allocator));
    fixture.test.finish();
}

/// `size` bytes of memory imported from the dma-buf `fd`, for no resource.
fn import_bytes(
    allocator: &Arc<MemoryAllocator>,
    fd: i32,
    size: u64,
    taken: &Cell<bool>,
) -> Result<MemoryBlock, VulkanError> {
    let handle_type = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let type_bits = fd_type_bits(allocator.device(), handle_type, fd)?;
    let request = AllocationRequest {
        name: "imported",
        requirements: vk::MemoryRequirements {
            size,
            alignment: 1,
            memory_type_bits: type_bits,
        },
        dedicated: DedicatedRequirements::default(),
        usage: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
        target: MemoryTarget::Sparse { linear: true },
        device_address: false,
    };
    let external = RawExternal::ImportFd {
        handle_type,
        fd,
        type_bits,
        size: None,
        taken,
    };
    allocator.allocate_external(&request, external)
}

/// An image tiled by any offered modifier and exportable as a dma-buf, or
/// `None` after a skip line when the driver can't export one.
fn exportable_image(fixture: &Fixture, test_name: &str) -> Option<Arc<Image>> {
    let modifiers: Vec<u64> = drm_format_modifiers(fixture.allocator.device(), FORMAT)
        .unwrap()
        .iter()
        .map(|listed| listed.modifier)
        .collect();
    let dma_buf = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    match Image::new_with_modifiers(&fixture.allocator, &desc(), &modifiers, dma_buf) {
        Err(VulkanError::External(ExternalError::Unsupported(what))) => {
            skip(test_name, &what);
            None
        }
        made => Some(made.unwrap()),
    }
}

/// The move from the test's queue to the external family and back.
fn external_transfer(fixture: &Fixture, to_external: bool) -> QueueTransfer<'static> {
    let family = fixture.timeline.queue().slot().family;
    let (src_family, dst_family) = if to_external {
        (family, vk::QUEUE_FAMILY_EXTERNAL)
    } else {
        (vk::QUEUE_FAMILY_EXTERNAL, family)
    };
    QueueTransfer {
        src_family,
        dst_family,
        before: &[Access::TransferWrite],
        after: &[Access::TransferRead],
        contents: Contents::Keep,
    }
}

fn clear_and_release(fixture: &Fixture, image: &Arc<Image>) {
    let mut pool = CommandPool::new(&fixture.timeline, "clear").unwrap();
    let mut recorder = pool.begin().unwrap();
    let range = full_range(image);
    let color = vk::ClearColorValue { float32: COLOR };
    // SAFETY: the image is new; each step is ordered by the barrier before
    // it, and the release hands it to the importer below.
    unsafe {
        recorder
            .image_barrier_on(
                image,
                range,
                &[],
                &[Access::TransferWrite],
                Contents::Discard,
            )
            .unwrap();
        recorder
            .clear_color_image(
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                color,
                &[range],
            )
            .unwrap();
        recorder
            .release_image(image, range, &external_transfer(fixture, true))
            .unwrap();
    }
    submit_and_wait(&fixture.timeline, recorder.finish().unwrap());
}

fn acquire_and_read(fixture: &Fixture, image: &Arc<Image>) -> Vec<u8> {
    let size = u64::from(SIDE * SIDE * 4);
    let readback = Buffer::new(
        &fixture.allocator,
        &BufferDesc {
            name: "readback",
            size,
            usage: vk::BufferUsageFlags::TRANSFER_DST,
            memory: MemoryUsage::Readback,
            lifetime: Lifetime::General,
            priority: None,
        },
    )
    .unwrap();
    let mut pool = CommandPool::new(&fixture.timeline, "read").unwrap();
    let mut recorder = pool.begin().unwrap();
    let range = full_range(image);
    let region = vk::BufferImageCopy::default()
        .image_subresource(vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        })
        .image_extent(desc().extent);
    // SAFETY: the exporter released the image to the external family and
    // finished; the acquire takes it in the layout the release left.
    unsafe {
        recorder
            .acquire_image(image, range, &external_transfer(fixture, false))
            .unwrap();
        recorder
            .copy_image_to_buffer(
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                &readback,
                &[region],
            )
            .unwrap();
    }
    recorder
        .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    submit_and_wait(&fixture.timeline, recorder.finish().unwrap());
    let mut pixels = vec![0_u8; size as usize];
    readback.map().unwrap().read(0, &mut pixels).unwrap();
    pixels
}
