//! Device tests for diagnostics.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{active_tools, fault_report, queue_checkpoints, DiagnosticsError, PrivateDataSlot};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, test_device_offering, test_device_with};

const TOP: vk::PipelineStageFlags = vk::PipelineStageFlags::TOP_OF_PIPE;

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn the_validation_layer_reports_itself_as_a_tool() {
    let Some(test) = test_device("the_validation_layer_reports_itself_as_a_tool") else {
        return;
    };
    assert!(test.validation_enabled());
    let tools = active_tools(&test.device).unwrap();
    assert!(
        tools
            .iter()
            .any(|tool| tool.purposes.contains(vk::ToolPurposeFlags::VALIDATION)),
        "{tools:?}"
    );
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn private_data_follows_the_handle() {
    let Some(test) = test_device("private_data_follows_the_handle") else {
        return;
    };
    assert!(matches!(
        PrivateDataSlot::new(&test.device),
        Err(VulkanError::Diagnostics(
            DiagnosticsError::FeatureNotEnabled(_)
        ))
    ));
    test.finish();

    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan13Features| f.private_data(true));
    let Some(test) = test_device_with("private_data_follows_the_handle", &request) else {
        return;
    };
    let (first, second) = (
        PrivateDataSlot::new(&test.device).unwrap(),
        PrivateDataSlot::new(&test.device).unwrap(),
    );
    let device = test.device.raw().handle();
    // SAFETY: the device handle is live for the whole test.
    unsafe {
        assert_eq!(first.get(device), 0);
        first.set(device, 41).unwrap();
        second.set(device, 7).unwrap();
        assert_eq!((first.get(device), second.get(device)), (41, 7));
    }
    drop((first, second));
    test.finish();
}

fn marker_buffer(allocator: &Arc<MemoryAllocator>) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "markers",
        size: 16,
        usage: vk::BufferUsageFlags::TRANSFER_DST,
        memory: MemoryUsage::Readback,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn markers_need_their_extensions() {
    let Some(test) = test_device("markers_need_their_extensions") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let markers = marker_buffer(&allocator);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "markers").unwrap();
    let mut recorder = pool.begin().unwrap();
    let needs = |result| {
        matches!(
            result,
            Err(VulkanError::Diagnostics(DiagnosticsError::NeedsExtension(
                _
            )))
        )
    };
    assert!(needs(recorder.set_checkpoint(1)));
    // SAFETY: refused before recording.
    assert!(needs(unsafe {
        recorder.write_buffer_marker(TOP, (&markers, 0), 1)
    }));
    drop(recorder.finish().unwrap());
    drop((pool, timeline, markers, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn markers_record_how_far_the_gpu_got() {
    let request = DeviceRequest {
        extensions: vec![
            ash::amd::buffer_marker::NAME,
            ash::nv::device_diagnostic_checkpoints::NAME,
        ],
        ..DeviceRequest::default()
    };
    let Some(test) = test_device_offering("markers_record_how_far_the_gpu_got", &request) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let markers = marker_buffer(&allocator);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "markers").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder.set_checkpoint(1).unwrap();
    let bottom = vk::PipelineStageFlags::BOTTOM_OF_PIPE;
    // SAFETY: the barrier below orders the marker writes before the host
    // reads them. Refused calls record nothing.
    unsafe {
        assert!(recorder
            .write_buffer_marker(TOP | bottom, (&markers, 0), 1)
            .is_err());
        assert!(recorder.write_buffer_marker(TOP, (&markers, 2), 1).is_err());
        assert!(recorder
            .write_buffer_marker(TOP, (&markers, 16), 1)
            .is_err());
        recorder
            .write_buffer_marker(TOP, (&markers, 0), 0xC0FFEE)
            .unwrap();
        recorder
            .write_buffer_marker(bottom, (&markers, 12), 7)
            .unwrap();
    }
    recorder
        .buffer_barrier(&markers, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    recorder.set_checkpoint(2).unwrap();
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    let mut bytes = [0_u8; 16];
    markers.map().unwrap().read(0, &mut bytes).unwrap();
    let words = bytes.as_chunks::<4>().0;
    assert_eq!(
        (u32::from_ne_bytes(words[0]), u32::from_ne_bytes(words[3])),
        (0xC0FFEE, 7)
    );
    timeline.maintain(usize::MAX);
    drop((pool, timeline, markers, allocator));
    test.finish();
}

/// Checks that `device`'s fault report and checkpoints are both refused, for
/// a reason `expected` accepts.
fn assert_no_loss_reports(
    device: &Arc<crate::device::DeviceShared>,
    expected: fn(&DiagnosticsError) -> bool,
) {
    let timeline = QueueTimeline::new(device, QueueRole::Graphics).unwrap();
    for result in [
        fault_report(device).map(drop),
        queue_checkpoints(&timeline).map(drop),
    ] {
        match result {
            Err(VulkanError::Diagnostics(error)) => assert!(expected(&error), "{error}"),
            other => panic!("{other:?}"),
        }
    }
}

fn not_lost(error: &DiagnosticsError) -> bool {
    matches!(error, DiagnosticsError::Invalid("the device isn't lost"))
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn loss_reports_wait_for_a_loss_the_driver_reports() {
    let name = "loss_reports_wait_for_a_loss_the_driver_reports";
    let Some(test) = test_device(name) else {
        return;
    };
    assert!(!test.device.is_lost());
    assert_no_loss_reports(&test.device, |error| {
        matches!(error, DiagnosticsError::NeedsExtension(_))
    });
    test.finish();

    let mut request = DeviceRequest {
        extensions: vec![
            ash::ext::device_fault::NAME,
            ash::nv::device_diagnostic_checkpoints::NAME,
        ],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceFaultFeaturesEXT| f.device_fault(true));
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    assert_no_loss_reports(&test.device, not_lost);

    // Anyone can make this error up, so it says nothing of the driver.
    test.device.note_error(VulkanError::Call {
        call: "vkQueueSubmit2",
        result: vk::Result::ERROR_DEVICE_LOST,
    });
    assert!(test.device.is_lost());
    assert_no_loss_reports(&test.device, not_lost);
    test.finish();
}

#[test]
#[ignore = "requires VK_NV_device_diagnostic_checkpoints"]
fn a_loss_during_a_queue_operation_returns() {
    let request = DeviceRequest {
        extensions: vec![ash::nv::device_diagnostic_checkpoints::NAME],
        ..DeviceRequest::default()
    };
    let Some(test) = test_device_offering("a_loss_during_a_queue_operation_returns", &request)
    else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    // On its own thread, so that a deadlock fails the test.
    std::thread::spawn(move || {
        let result = timeline.submit_operation(Vec::new(), |_, _| {
            Err(VulkanError::Call {
                call: "vkQueueBindSparse",
                result: vk::Result::ERROR_DEVICE_LOST,
            })
        });
        sender.send((result, timeline)).unwrap();
    });
    let (result, timeline) = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("the queue operation returns");
    assert!(result.is_err());
    assert!(test.device.is_lost());
    drop(timeline);
    test.finish();
}
