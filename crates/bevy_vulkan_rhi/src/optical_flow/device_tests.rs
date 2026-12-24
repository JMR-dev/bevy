//! Device tests for optical flow: a session estimates how far a noise
//! texture moved between two frames on the optical flow queue.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::OpticalFlowGridSizeFlagsNV as Grid;
use ash::vk::OpticalFlowSessionBindingPointNV as Point;
use ash::vk::OpticalFlowUsageFlagsNV as FlowUsage;

use super::{optical_flow_formats, OpticalFlowSession, OpticalFlowSessionDesc, OpticalFlowSupport};
use crate::barrier::{Access, Contents};
use crate::buffer::Buffer;
use crate::commands::{CommandError, CommandRecorder, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_fixture::{assert_refused, read, Fixture};
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

/// How far, in texels, the second frame moves the first to the right.
const SHIFT: u32 = 8;
/// Flow vectors are S10.5 fixed point: 32 per texel.
const TEXEL: i16 = 32;

fn flow_device(test_name: &'static str) -> Option<TestDevice> {
    let extension = ash::nv::optical_flow::NAME;
    support_for(test_name, &[extension], &["opticalFlow"])?;
    let mut request = DeviceRequest {
        queue_roles: alloc::vec![QueueRole::OpticalFlow],
        ..DeviceRequest::default()
    };
    request.extensions.push(extension);
    request
        .features
        .enable(|f: vk::PhysicalDeviceOpticalFlowFeaturesNV| f.optical_flow(true));
    test_device_with(test_name, &request)
}

/// Uploads and the flow itself run on the optical flow queue.
fn flow_fixture(test: &TestDevice) -> Fixture {
    Fixture {
        allocator: MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap(),
        timeline: QueueTimeline::new(&test.device, QueueRole::OpticalFlow).unwrap(),
    }
}

/// A session over the smallest frames the device takes, at least 64
/// texels a side, with 4×4 blocks when it offers them.
fn session_desc(support: &OpticalFlowSupport) -> OpticalFlowSessionDesc<'static> {
    let [width, height] = support.min_size.map(|side| side.max(64));
    let grid = if support.output_grids.contains(Grid::TYPE_4X4) {
        Grid::TYPE_4X4
    } else {
        Grid::from_raw(1 << support.output_grids.as_raw().trailing_zeros())
    };
    OpticalFlowSessionDesc::new("flow", width, height, vk::Format::R8_UNORM, grid)
}

/// Deterministic noise, one byte a texel, `width` texels a row.
fn noise(width: u32, height: u32) -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    (0..width * height)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state.to_be_bytes()[0]
        })
        .collect()
}

/// `frame` moved `SHIFT` texels to the right, with the left edge kept.
fn shifted(frame: &[u8], width: u32) -> Vec<u8> {
    let width = width as usize;
    let shift = SHIFT as usize;
    frame
        .chunks(width)
        .flat_map(|row| {
            let mut moved = row[..shift].to_vec();
            moved.extend_from_slice(&row[..width - shift]);
            moved
        })
        .collect()
}

fn flow_image(
    fixture: &Fixture,
    name: &'static str,
    format: vk::Format,
    extent: [u32; 2],
    flow_usage: FlowUsage,
    usage: vk::ImageUsageFlags,
) -> (Arc<Image>, Arc<ImageView>) {
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: extent[0],
            height: extent[1],
            depth: 1,
        },
        optical_flow_usage: flow_usage,
        ..ImageDesc::new(name, format, usage | vk::ImageUsageFlags::SAMPLED)
    };
    let image = Image::new(&fixture.allocator, &desc).unwrap();
    let view = ImageView::new(
        &image,
        &ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D),
    )
    .unwrap();
    (image, view)
}

fn whole_copy(image: &Image) -> vk::BufferImageCopy {
    vk::BufferImageCopy {
        image_subresource: vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        },
        image_extent: image.extent(),
        ..Default::default()
    }
}

/// Fills `image` from `source` and readies it for optical flow.
fn upload(recorder: &mut CommandRecorder<'_>, image: &Arc<Image>, source: &Arc<Buffer>) {
    let range = full_range(image);
    let layout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
    // SAFETY: the barriers order the copy after nothing and before the
    // flow's reads.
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
            .copy_buffer_to_image(source, image, layout, &[whole_copy(image)])
            .unwrap();
        recorder
            .image_barrier_on(
                image,
                range,
                &[Access::TransferWrite],
                &[Access::OpticalFlowRead],
                Contents::Keep,
            )
            .unwrap();
    }
}

/// Copies the flow vectors out once the flow has written them.
fn read_back(recorder: &mut CommandRecorder<'_>, flow: &Arc<Image>, readback: &Arc<Buffer>) {
    let range = full_range(flow);
    let layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
    // SAFETY: the barrier orders the flow's writes before the copy.
    unsafe {
        recorder
            .image_barrier_on(
                flow,
                range,
                &[Access::OpticalFlowWrite],
                &[Access::TransferRead],
                Contents::Keep,
            )
            .unwrap();
        recorder
            .copy_image_to_buffer(flow, layout, readback, &[whole_copy(flow)])
            .unwrap();
    }
    recorder
        .buffer_barrier(readback, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
}

/// The x and y of every flow vector away from the frame's edges.
fn interior_vectors(bytes: &[u8], extent: [u32; 2]) -> Vec<(i16, i16)> {
    let [width, height] = extent.map(|side| side as usize);
    let margin = 4;
    let vectors: Vec<(i16, i16)> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| {
            (
                i16::from_le_bytes([v[0], v[1]]),
                i16::from_le_bytes([v[2], v[3]]),
            )
        })
        .collect();
    (margin..height - margin)
        .flat_map(|y| (margin..width - margin).map(move |x| y * width + x))
        .map(|index| vectors[index])
        .collect()
}

fn median(mut values: Vec<i16>) -> i16 {
    values.sort_unstable();
    values[values.len() / 2]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn estimates_how_far_a_frame_moved() {
    let Some(test) = flow_device("estimates_how_far_a_frame_moved") else {
        return;
    };
    let support = OpticalFlowSupport::of_device(&test.device).unwrap();
    let desc = session_desc(&support);
    let inputs = optical_flow_formats(&test.device, FlowUsage::INPUT).unwrap();
    assert!(inputs.contains(&vk::Format::R8_UNORM), "{inputs:?}");
    let outputs = optical_flow_formats(&test.device, FlowUsage::OUTPUT).unwrap();
    assert!(outputs.contains(&desc.flow_vector_format), "{outputs:?}");
    let session = OpticalFlowSession::new(&test.device, &desc).unwrap();

    let fixture = flow_fixture(&test);
    let size = [desc.width, desc.height];
    let grid = 1 << desc.output_grid_size.as_raw().trailing_zeros();
    let flow_size = size.map(|side| side.div_ceil(grid));
    let input_usage = vk::ImageUsageFlags::TRANSFER_DST;
    let (reference, reference_view) = flow_image(
        &fixture,
        "reference",
        desc.image_format,
        size,
        FlowUsage::INPUT,
        input_usage,
    );
    let (input, input_view) = flow_image(
        &fixture,
        "input",
        desc.image_format,
        size,
        FlowUsage::INPUT,
        input_usage,
    );
    let flow_usage = vk::ImageUsageFlags::TRANSFER_SRC;
    let (flow, flow_view) = flow_image(
        &fixture,
        "flow",
        desc.flow_vector_format,
        flow_size,
        FlowUsage::OUTPUT,
        flow_usage,
    );
    let first = noise(desc.width, desc.height);
    let second = shifted(&first, desc.width);
    let usage = vk::BufferUsageFlags::TRANSFER_SRC;
    let reference_texels = fixture.buffer(&first, usage, MemoryUsage::Upload);
    let input_texels = fixture.buffer(&second, usage, MemoryUsage::Upload);
    let vectors = (flow_size[0] * flow_size[1] * 4) as usize;
    let readback = fixture.buffer(
        &alloc::vec![0; vectors],
        vk::BufferUsageFlags::TRANSFER_DST,
        MemoryUsage::Readback,
    );
    // SAFETY: nothing has executed the session yet.
    unsafe {
        session
            .bind_image(Point::REFERENCE, &reference_view)
            .unwrap();
        session.bind_image(Point::INPUT, &input_view).unwrap();
        session.bind_image(Point::FLOW_VECTOR, &flow_view).unwrap();
    }

    fixture.run(|recorder| {
        upload(recorder, &reference, &reference_texels);
        upload(recorder, &input, &input_texels);
        // SAFETY: the flow image is ready to write, and the inputs were
        // ordered before the flow by `upload`.
        unsafe {
            recorder
                .image_barrier_on(
                    &flow,
                    full_range(&flow),
                    &[],
                    &[Access::OpticalFlowWrite],
                    Contents::Discard,
                )
                .unwrap();
            recorder.optical_flow_execute(&session, &[]).unwrap();
        }
        read_back(recorder, &flow, &readback);
    });

    let interior = interior_vectors(&read(&readback), flow_size);
    let xs = interior.iter().map(|&(x, _)| x).collect();
    let ys = interior.iter().map(|&(_, y)| y).collect();
    assert_eq!(median(xs), -(SHIFT as i16) * TEXEL);
    assert_eq!(median(ys), 0);
    drop((session, reference_view, input_view, flow_view));
    drop((
        reference,
        input,
        flow,
        reference_texels,
        input_texels,
        readback,
        fixture,
    ));
    test.finish();
}

fn invalid(result: Result<impl Sized, VulkanError>) -> bool {
    matches!(result, Err(VulkanError::Command(CommandError::Invalid(_))))
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_sessions_and_executions_the_rules_forbid() {
    let Some(test) = flow_device("refuses_sessions_and_executions_the_rules_forbid") else {
        return;
    };
    let support = OpticalFlowSupport::of_device(&test.device).unwrap();
    let desc = session_desc(&support);
    let two_grids = OpticalFlowSessionDesc {
        output_grid_size: Grid::TYPE_1X1 | Grid::TYPE_4X4,
        ..desc
    };
    assert!(invalid(OpticalFlowSession::new(&test.device, &two_grids)));
    let depth = OpticalFlowSessionDesc {
        image_format: vk::Format::D32_SFLOAT,
        ..desc
    };
    assert!(invalid(OpticalFlowSession::new(&test.device, &depth)));
    let undefined = FlowUsage::from_raw(1 << 5);
    assert!(invalid(optical_flow_formats(&test.device, undefined)));

    let session = OpticalFlowSession::new(&test.device, &desc).unwrap();
    let flow = flow_fixture(&test);
    flow.run(|recorder| {
        let region = [vk::Rect2D::default()];
        // SAFETY: the execution is refused before it records.
        let refused = unsafe { recorder.optical_flow_execute(&session, &region) };
        assert!(invalid(refused));
    });
    let graphics = Fixture::new(&test);
    graphics.run(|recorder| {
        // SAFETY: the execution is refused before it records.
        let refused = unsafe { recorder.optical_flow_execute(&session, &[]) };
        let needed = vk::QueueFlags::OPTICAL_FLOW_NV;
        assert!(
            matches!(
                refused,
                Err(VulkanError::Command(CommandError::WrongQueue(flags))) if flags == needed
            ),
            "{refused:?}"
        );
    });
    drop((session, flow, graphics));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn optical_flow_needs_the_extension() {
    let Some(test) = test_device("optical_flow_needs_the_extension") else {
        return;
    };
    let desc = OpticalFlowSessionDesc::new("flow", 64, 64, vk::Format::R8_UNORM, Grid::TYPE_4X4);
    let refused = OpticalFlowSession::new(&test.device, &desc);
    assert!(matches!(
        refused,
        Err(VulkanError::Command(CommandError::NeedsExtension(_)))
    ));
    assert!(OpticalFlowSupport::of_device(&test.device).is_none());
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn optical_flow_needs_the_feature() {
    let name = "optical_flow_needs_the_feature";
    let extension = ash::nv::optical_flow::NAME;
    if support_for(name, &[extension], &[]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let desc = OpticalFlowSessionDesc::new("flow", 64, 64, vk::Format::R8_UNORM, Grid::TYPE_4X4);
    assert_refused(
        OpticalFlowSession::new(&test.device, &desc),
        CommandError::FeatureNotEnabled("opticalFlow"),
    );
    test.finish();
}
