//! Device tests for NVIDIA's indirect memory copies: copy commands read
//! from a buffer, copying memory to memory and memory to an image.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::gate::assert_unmappable_while_pending;
use super::{CommandError, CommandPool, QueueTimeline};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::{Lifetime, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_fixture::{address, read, Fixture};
use crate::test_support::{skip, support_for, test_device, test_device_with, TestDevice};

const COPY: u32 = 24;
const COPY_TO_IMAGE: u32 = 56;
const SIDE: u32 = 4;
const TEXELS: usize = 16;

/// A device with indirect copies and buffer addresses, or `None` when the
/// GPU lacks them.
fn copy_device(test_name: &'static str) -> Option<TestDevice> {
    copy_device_with(test_name, &[])
}

/// The same, with a queue for each of `roles` besides graphics.
fn copy_device_with(test_name: &'static str, roles: &[QueueRole]) -> Option<TestDevice> {
    let extension = ash::nv::copy_memory_indirect::NAME;
    support_for(test_name, &[extension], &["indirectCopy"])?;
    let mut request = DeviceRequest {
        queue_roles: roles.to_vec(),
        ..DeviceRequest::default()
    };
    request.extensions.push(extension);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceCopyMemoryIndirectFeaturesNV| f.indirect_copy(true));
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
    test_device_with(test_name, &request)
}

/// The bytes of a `VkCopyMemoryIndirectCommandNV`.
fn copy_command(src: u64, dst: u64, size: u64) -> Vec<u8> {
    [src, dst, size]
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// The bytes of a `VkCopyMemoryToImageIndirectCommandNV` filling a layer or
/// slice of a `SIDE` × `SIDE` image from `src`.
fn image_command(src: u64, layer: u32) -> Vec<u8> {
    let aspect = vk::ImageAspectFlags::COLOR.as_raw();
    // Row length and height, the subresource, the offset, the extent.
    let words = [0, 0, aspect, 0, layer, 1, 0, 0, 0, SIDE, SIDE, 1];
    let mut bytes = src.to_le_bytes().to_vec();
    bytes.extend(words.iter().flat_map(|word: &u32| word.to_le_bytes()));
    bytes
}

fn sequence() -> Vec<u8> {
    (1..=u8::try_from(TEXELS * 4).unwrap()).collect()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn copies_memory_through_commands_in_a_buffer() {
    let Some(test) = copy_device("copies_memory_through_commands_in_a_buffer") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let source = fixture.buffer(
        &sequence(),
        vk::BufferUsageFlags::empty(),
        MemoryUsage::Upload,
    );
    let target = fixture.buffer(
        &[0; 64],
        vk::BufferUsageFlags::empty(),
        MemoryUsage::Readback,
    );
    let command = copy_command(address(&source) + 8, address(&target) + 4, 16);
    let commands = fixture.buffer(
        &command,
        vk::BufferUsageFlags::INDIRECT_BUFFER,
        MemoryUsage::Upload,
    );
    fixture.run(|recorder| {
        // SAFETY: the command's ranges lie inside `source` and `target`,
        // which outlive the wait below.
        unsafe { recorder.copy_memory_indirect(&commands, 0, 1, COPY) }.unwrap();
        recorder
            .memory_barrier(&[Access::TransferWrite], &[Access::HostRead])
            .unwrap();
    });
    let copied = read(&target);
    assert_eq!(copied[..4], [0; 4]);
    assert_eq!(copied[4..20], sequence()[8..24]);
    assert_eq!(copied[20..], [0; 44]);
    drop((source, target, commands, fixture));
    test.finish();
}

/// An image the copies fill, read back through a buffer.
fn copy_target(fixture: &Fixture) -> Arc<Image> {
    let usage = vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC;
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: SIDE,
            height: SIDE,
            depth: 1,
        },
        ..ImageDesc::new("indirect copy", vk::Format::R8G8B8A8_UINT, usage)
    };
    Image::new(&fixture.allocator, &desc).unwrap()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn copies_memory_into_an_image() {
    let Some(test) = copy_device("copies_memory_into_an_image") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = copy_target(&fixture);
    let source = fixture.buffer(
        &sequence(),
        vk::BufferUsageFlags::empty(),
        MemoryUsage::Upload,
    );
    let command = image_command(address(&source), 0);
    let commands = fixture.buffer(
        &command,
        vk::BufferUsageFlags::INDIRECT_BUFFER,
        MemoryUsage::Upload,
    );
    let readback = fixture.buffer(
        &[0; 64],
        vk::BufferUsageFlags::TRANSFER_DST,
        MemoryUsage::Readback,
    );
    let target = [vk::ImageSubresourceLayers {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        mip_level: 0,
        base_array_layer: 0,
        layer_count: 1,
    }];
    let range = full_range(&image);
    let region = vk::BufferImageCopy {
        image_subresource: target[0],
        image_extent: image.extent(),
        ..Default::default()
    };
    fixture.run(|recorder| {
        let write = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
        // SAFETY: the barriers order the copy into the image before the
        // copy out of it, and the command reads only `source`.
        unsafe {
            recorder
                .image_barrier_on(
                    &image,
                    range,
                    &[],
                    &[Access::TransferWrite],
                    Contents::Discard,
                )
                .unwrap();
            recorder
                .copy_memory_to_image_indirect(&commands, 0, COPY_TO_IMAGE, &image, write, &target)
                .unwrap();
            recorder
                .image_barrier_on(
                    &image,
                    range,
                    &[Access::TransferWrite],
                    &[Access::TransferRead],
                    Contents::Keep,
                )
                .unwrap();
            let read_layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
            recorder
                .copy_image_to_buffer(&image, read_layout, &readback, &[region])
                .unwrap();
        }
        recorder
            .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
            .unwrap();
    });
    assert_eq!(read(&readback), sequence());
    drop((image, source, commands, readback, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn copy_commands_stay_unmapped_until_the_gpu_reads_them() {
    let Some(test) = copy_device("copy_commands_stay_unmapped_until_the_gpu_reads_them") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let none = vk::BufferUsageFlags::empty();
    let source = fixture.buffer(&sequence(), none, MemoryUsage::Upload);
    let target = fixture.buffer(&[0; 64], none, MemoryUsage::Readback);
    let indirect = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let command = copy_command(address(&source), address(&target), 16);
    let commands = fixture.buffer(&command, indirect, MemoryUsage::Upload);
    assert_unmappable_while_pending(&test, &fixture.timeline, &[&commands], |recorder| {
        // SAFETY: the command's ranges lie inside `source` and `target`,
        // which outlive the wait.
        unsafe { recorder.copy_memory_indirect(&commands, 0, 1, COPY) }.unwrap();
    });

    let image = copy_target(&fixture);
    let command = image_command(address(&source), 0);
    let commands = fixture.buffer(&command, indirect, MemoryUsage::Upload);
    let target_layers = [vk::ImageSubresourceLayers {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        layer_count: 1,
        ..Default::default()
    }];
    assert_unmappable_while_pending(&test, &fixture.timeline, &[&commands], |recorder| {
        let write = [Access::TransferWrite];
        // SAFETY: the barrier readies the image, and the command reads
        // only `source`, which outlives the wait.
        unsafe {
            recorder
                .image_barrier_on(&image, full_range(&image), &[], &write, Contents::Discard)
                .unwrap();
            let layout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
            recorder
                .copy_memory_to_image_indirect(
                    &commands,
                    0,
                    COPY_TO_IMAGE,
                    &image,
                    layout,
                    &target_layers,
                )
                .unwrap();
        }
    });
    drop((image, source, target, commands, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_copies_the_rules_forbid() {
    let Some(test) = copy_device("refuses_copies_the_rules_forbid") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = copy_target(&fixture);
    let commands = fixture.buffer(
        &[0; 64],
        vk::BufferUsageFlags::INDIRECT_BUFFER,
        MemoryUsage::Upload,
    );
    let target = [vk::ImageSubresourceLayers {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        layer_count: 1,
        ..Default::default()
    }];
    fixture.run(|recorder| {
        // SAFETY: each call is refused before recording.
        unsafe {
            let misaligned = recorder.copy_memory_indirect(&commands, 2, 1, COPY);
            let short_stride = recorder.copy_memory_indirect(&commands, 0, 2, 20);
            let past_end = recorder.copy_memory_indirect(&commands, 48, 1, COPY);
            // The last multiple of 4: past the end of the address space from
            // any buffer.
            let huge = u64::MAX - 3;
            let past_memory = recorder.copy_memory_indirect(&commands, huge, 1, COPY);
            let image_past_memory = recorder.copy_memory_to_image_indirect(
                &commands,
                huge,
                COPY_TO_IMAGE,
                &image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &target,
            );
            let reading = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            let wrong_layout = recorder.copy_memory_to_image_indirect(
                &commands,
                0,
                COPY_TO_IMAGE,
                &image,
                reading,
                &target,
            );
            for refused in [misaligned, short_stride] {
                assert!(matches!(
                    refused,
                    Err(VulkanError::Command(CommandError::Misaligned(_)))
                ));
            }
            for refused in [past_end, past_memory, image_past_memory] {
                assert!(matches!(
                    refused,
                    Err(VulkanError::Command(CommandError::OutOfRange { .. }))
                ));
            }
            assert!(matches!(
                wrong_layout,
                Err(VulkanError::Command(CommandError::Invalid(_)))
            ));
        }
    });
    drop((image, commands, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_indirect_copies_inside_rendering() {
    let Some(test) = copy_device("refuses_indirect_copies_inside_rendering") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = copy_target(&fixture);
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let commands = fixture.buffer(&[0; 64], usage, MemoryUsage::Upload);
    let target = [vk::ImageSubresourceLayers {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        layer_count: 1,
        ..Default::default()
    }];
    let side = vk::Extent2D {
        width: SIDE,
        height: SIDE,
    };
    let info = vk::RenderingInfo::default()
        .render_area(side.into())
        .layer_count(1);
    let layout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
    fixture.run(|recorder| {
        // SAFETY: the rendering has no attachments, and both copies are
        // refused before recording.
        unsafe {
            recorder.begin_rendering(&info).unwrap();
            let to_memory = recorder.copy_memory_indirect(&commands, 0, 1, COPY);
            let to_image = recorder.copy_memory_to_image_indirect(
                &commands,
                0,
                COPY_TO_IMAGE,
                &image,
                layout,
                &target,
            );
            for refused in [to_memory, to_image] {
                assert!(matches!(
                    refused,
                    Err(VulkanError::Command(CommandError::InsideRendering(
                        "indirect copies"
                    )))
                ));
            }
            recorder.end_rendering();
        }
    });
    drop((image, commands, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn compute_queues_copy_into_no_depth_images() {
    let name = "compute_queues_copy_into_no_depth_images";
    let Some(test) = copy_device_with(name, &[QueueRole::AsyncCompute]) else {
        return;
    };
    let fixture = Fixture {
        timeline: QueueTimeline::new(&test.device, QueueRole::AsyncCompute).unwrap(),
        ..Fixture::new(&test)
    };
    let family = fixture.timeline.queue().slot().family;
    let graphics = vk::QueueFlags::GRAPHICS;
    if test.device.queue_family_flags(family).contains(graphics) {
        skip(name, &"compute has no queue family of its own");
        drop(fixture);
        test.finish();
        return;
    }
    let usage = vk::ImageUsageFlags::TRANSFER_DST;
    let desc = ImageDesc::new("depth", vk::Format::D16_UNORM, usage);
    let depth = Image::new(&fixture.allocator, &desc).unwrap();
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let commands = fixture.buffer(&[0; 64], usage, MemoryUsage::Upload);
    let target = [vk::ImageSubresourceLayers {
        aspect_mask: vk::ImageAspectFlags::DEPTH,
        layer_count: 1,
        ..Default::default()
    }];
    let layout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
    let mut pool = CommandPool::new(&fixture.timeline, "compute").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the copy is refused before recording.
    let refused = unsafe {
        recorder.copy_memory_to_image_indirect(&commands, 0, COPY_TO_IMAGE, &depth, layout, &target)
    };
    assert!(
        matches!(
            refused,
            Err(VulkanError::Command(CommandError::WrongQueue(
                vk::QueueFlags::GRAPHICS
            )))
        ),
        "{refused:?}"
    );
    drop(recorder.finish().unwrap());
    drop((pool, depth, commands, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn indirect_copies_need_the_extension() {
    let Some(test) = test_device("indirect_copies_need_the_extension") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let desc = BufferDesc {
        name: "indirect copy",
        size: 64,
        usage: vk::BufferUsageFlags::INDIRECT_BUFFER,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    let commands = Buffer::new(&fixture.allocator, &desc).unwrap();
    fixture.run(|recorder| {
        // SAFETY: refused before recording.
        let refused = unsafe { recorder.copy_memory_indirect(&commands, 0, 1, COPY) };
        assert!(matches!(
            refused,
            Err(VulkanError::Command(CommandError::NeedsExtension(_)))
        ));
    });
    drop((commands, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn copies_memory_into_a_slice_of_a_3d_image() {
    const SLICE: u32 = 2;
    let Some(test) = copy_device("copies_memory_into_a_slice_of_a_3d_image") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let usage = vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC;
    let desc = ImageDesc {
        image_type: vk::ImageType::TYPE_3D,
        extent: vk::Extent3D {
            width: SIDE,
            height: SIDE,
            depth: 4,
        },
        ..ImageDesc::new("slices", vk::Format::R8G8B8A8_UINT, usage)
    };
    let image = Image::new(&fixture.allocator, &desc).unwrap();
    let none = vk::BufferUsageFlags::empty();
    let source = fixture.buffer(&sequence(), none, MemoryUsage::Upload);
    let command = image_command(address(&source), SLICE);
    let indirect = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let commands = fixture.buffer(&command, indirect, MemoryUsage::Upload);
    let readback = fixture.buffer(
        &[0; 256],
        vk::BufferUsageFlags::TRANSFER_DST,
        MemoryUsage::Readback,
    );
    let layers = |first| vk::ImageSubresourceLayers {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        mip_level: 0,
        base_array_layer: first,
        layer_count: 1,
    };
    let region = vk::BufferImageCopy {
        image_subresource: layers(0),
        image_extent: image.extent(),
        ..Default::default()
    };
    let range = full_range(&image);
    let (write, read_from) = (
        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
    );
    let (written, copied) = ([Access::TransferWrite], [Access::TransferRead]);
    fixture.run(|recorder| {
        // SAFETY: the barriers order the clear, the copy into the image and the
        // copy out of it, and the command reads only `source`.
        unsafe {
            recorder
                .image_barrier_on(&image, range, &[], &written, Contents::Discard)
                .unwrap();
            let zero = vk::ClearColorValue::default();
            recorder
                .clear_color_image(&image, write, zero, &[range])
                .unwrap();
            recorder
                .image_barrier_on(&image, range, &written, &written, Contents::Keep)
                .unwrap();
            let target = [layers(SLICE)];
            recorder
                .copy_memory_to_image_indirect(&commands, 0, COPY_TO_IMAGE, &image, write, &target)
                .unwrap();
            recorder
                .image_barrier_on(&image, range, &written, &copied, Contents::Keep)
                .unwrap();
            recorder
                .copy_image_to_buffer(&image, read_from, &readback, &[region])
                .unwrap();
        }
        recorder
            .buffer_barrier(&readback, &written, &[Access::HostRead])
            .unwrap();
    });
    let found = read(&readback);
    assert_eq!(found[..128], [0; 128]);
    assert_eq!(found[128..192], sequence());
    assert_eq!(found[192..], [0; 64]);
    drop((image, source, commands, readback, fixture));
    test.finish();
}
