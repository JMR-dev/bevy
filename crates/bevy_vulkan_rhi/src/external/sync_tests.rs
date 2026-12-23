//! Device tests for sharing semaphores and fences through file
//! descriptors: opaque fds carry the whole object, sync fds one signal.

use core::time::Duration;
use std::fs::File;

use ash::vk;

use super::{ExternalError, ExternalFd, ExternalFence, ExternalSemaphore};
use crate::commands::QueueTimeline;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::queue_selection::QueueRole;
use crate::test_support::{skip, test_device_offering, TestDevice};

const OPAQUE_SEMAPHORE: vk::ExternalSemaphoreHandleTypeFlags =
    vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD;
const SYNC_SEMAPHORE: vk::ExternalSemaphoreHandleTypeFlags =
    vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD;

fn sync_device(test_name: &'static str) -> Option<TestDevice> {
    let mut request = DeviceRequest::default();
    request.extensions.extend([
        ash::khr::external_semaphore_fd::NAME,
        ash::khr::external_fence_fd::NAME,
    ]);
    test_device_offering(test_name, &request)
}

fn signal_info(semaphore: vk::Semaphore) -> vk::SemaphoreSubmitInfo<'static> {
    vk::SemaphoreSubmitInfo::default()
        .semaphore(semaphore)
        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
}

/// The created object, or `None` with a skip line when the driver doesn't
/// share it through this handle type.
fn unless_unsupported<T>(test_name: &str, made: Result<T, VulkanError>) -> Option<T> {
    match made {
        Err(VulkanError::External(ExternalError::Unsupported("handle type"))) => {
            skip(
                test_name,
                &"the driver doesn't share it through this handle type",
            );
            None
        }
        made => Some(made.unwrap()),
    }
}

/// Signals `fence` from an empty submission on `timeline`'s queue.
fn signal_from_queue(test: &TestDevice, timeline: &QueueTimeline, fence: vk::Fence) {
    let queue = timeline.queue().lock();
    // SAFETY: an empty submission that only signals an unsignaled fence.
    unsafe { test.device.raw().queue_submit2(*queue, &[], fence) }.unwrap();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn shares_a_timeline_semaphore_through_an_opaque_fd() {
    let test_name = "shares_a_timeline_semaphore_through_an_opaque_fd";
    let Some(test) = sync_device(test_name) else {
        return;
    };
    let made = ExternalSemaphore::new(&test.device, OPAQUE_SEMAPHORE, Some(0));
    let Some(exported) = unless_unsupported(test_name, made) else {
        test.finish();
        return;
    };
    let imported = ExternalSemaphore::new(
        &test.device,
        vk::ExternalSemaphoreHandleTypeFlags::empty(),
        Some(0),
    )
    .unwrap();
    // SAFETY: an opaque fd shares the semaphore, signaled or not.
    let fd = unsafe { exported.export_fd(OPAQUE_SEMAPHORE) }.unwrap();
    // SAFETY: exported from a timeline semaphore; neither is in use.
    unsafe { imported.import_fd(OPAQUE_SEMAPHORE, fd, false) }.unwrap();
    let signal = vk::SemaphoreSignalInfo::default()
        .semaphore(exported.raw())
        .value(7);
    // SAFETY: a host signal past the current value of a timeline semaphore.
    unsafe { test.device.raw().signal_semaphore(&signal) }.unwrap();
    // SAFETY: the semaphore is a live timeline semaphore.
    let value = unsafe {
        test.device
            .raw()
            .get_semaphore_counter_value(imported.raw())
    };
    assert_eq!(value.unwrap(), 7);
    drop((exported, imported));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn moves_a_semaphore_signal_through_a_sync_fd() {
    let Some(test) = sync_device("moves_a_semaphore_signal_through_a_sync_fd") else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let exported = ExternalSemaphore::new(&test.device, SYNC_SEMAPHORE, None).unwrap();
    let imported = ExternalSemaphore::new(
        &test.device,
        vk::ExternalSemaphoreHandleTypeFlags::empty(),
        None,
    )
    .unwrap();
    // SAFETY: the binary semaphore is unsignaled and nothing else waits on it.
    unsafe { timeline.submit(Vec::new(), &[], &[signal_info(exported.raw())]) }.unwrap();
    // SAFETY: its signal was just submitted, and nothing waits on it.
    let fd = unsafe { exported.export_fd(SYNC_SEMAPHORE) }.unwrap();
    // SAFETY: a sync fd just exported, into a semaphore not yet used.
    unsafe { imported.import_fd(SYNC_SEMAPHORE, fd, true) }.unwrap();
    // SAFETY: the imported payload carries the signal submitted above.
    let waited = unsafe { timeline.submit(Vec::new(), &[signal_info(imported.raw())], &[]) };
    assert!(timeline
        .wait(waited.unwrap(), Duration::from_secs(10))
        .unwrap());
    timeline.maintain(usize::MAX);
    drop((exported, imported, timeline));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn shares_fences_through_opaque_and_sync_fds() {
    let test_name = "shares_fences_through_opaque_and_sync_fds";
    let Some(test) = sync_device(test_name) else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let none = vk::ExternalFenceHandleTypeFlags::empty();
    for handle in [
        vk::ExternalFenceHandleTypeFlags::OPAQUE_FD,
        vk::ExternalFenceHandleTypeFlags::SYNC_FD,
    ] {
        let made = ExternalFence::new(&test.device, handle, false);
        let Some(exported) = unless_unsupported(test_name, made) else {
            continue;
        };
        let imported = ExternalFence::new(&test.device, none, false).unwrap();
        if handle == vk::ExternalFenceHandleTypeFlags::OPAQUE_FD {
            // SAFETY: an opaque fd shares the fence, so a later signal shows
            // through.
            let fd = unsafe { exported.export_fd(handle) }.unwrap();
            // SAFETY: exported from a fence like this unused one.
            unsafe { imported.import_fd(handle, fd, false) }.unwrap();
            signal_from_queue(&test, &timeline, exported.raw());
        } else {
            signal_from_queue(&test, &timeline, exported.raw());
            // SAFETY: a sync fd copies one signal, which was just submitted.
            let fd = unsafe { exported.export_fd(handle) }.unwrap();
            // SAFETY: a sync fd just exported, into a fence not yet used.
            unsafe { imported.import_fd(handle, fd, true) }.unwrap();
        }
        let ten_seconds = 10_000_000_000;
        // SAFETY: the fence belongs to this device.
        unsafe {
            test.device
                .raw()
                .wait_for_fences(&[imported.raw()], true, ten_seconds)
        }
        .unwrap_or_else(|error| panic!("{handle:?}: {error}"));
        drop((exported, imported));
    }
    drop(timeline);
    test.finish();
}

/// Checks that `import_call` itself failed, unless the driver doesn't
/// share through this handle type and was never asked.
fn assert_refused_by_the_driver(
    test_name: &str,
    import_call: &str,
    imported: Result<(), VulkanError>,
) {
    match imported {
        Err(VulkanError::External(ExternalError::Unsupported("handle type"))) => {
            skip(test_name, &format_args!("{import_call}: no opaque fds"));
        }
        Err(VulkanError::Call { call, .. }) => assert_eq!(call, import_call),
        other => panic!("{import_call}: {other:?}"),
    }
}

/// Imports a file that holds no payload, which the driver refuses. The
/// standard library aborts the test when a descriptor is closed twice.
#[test]
#[ignore = "needs a Vulkan device"]
fn closes_the_descriptor_of_a_refused_payload_once() {
    let test_name = "closes_the_descriptor_of_a_refused_payload_once";
    let Some(test) = sync_device(test_name) else {
        return;
    };
    let not_a_payload = || ExternalFd::Owned(File::open("/dev/null").unwrap().into());
    let none = vk::ExternalSemaphoreHandleTypeFlags::empty();
    let semaphore = ExternalSemaphore::new(&test.device, none, None).unwrap();
    // SAFETY: unused; the driver looks at the file and refuses it.
    let imported = unsafe { semaphore.import_fd(OPAQUE_SEMAPHORE, not_a_payload(), false) };
    assert_refused_by_the_driver(test_name, "vkImportSemaphoreFdKHR", imported);
    let none = vk::ExternalFenceHandleTypeFlags::empty();
    let fence = ExternalFence::new(&test.device, none, false).unwrap();
    let handle = vk::ExternalFenceHandleTypeFlags::OPAQUE_FD;
    // SAFETY: unused; the driver looks at the file and refuses it.
    let imported = unsafe { fence.import_fd(handle, not_a_payload(), false) };
    assert_refused_by_the_driver(test_name, "vkImportFenceFdKHR", imported);
    drop((semaphore, fence));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_unsupported_sharing() {
    let Some(test) = sync_device("refuses_unsupported_sharing") else {
        return;
    };
    let fence = ExternalFence::new(
        &test.device,
        vk::ExternalFenceHandleTypeFlags::SYNC_FD,
        true,
    )
    .unwrap();
    // SAFETY: refused before Vulkan is called.
    let refused = unsafe { fence.export_fd(vk::ExternalFenceHandleTypeFlags::OPAQUE_FD) };
    assert!(
        matches!(
            refused,
            Err(VulkanError::External(ExternalError::Unsupported(
                "a handle type the object was made to export"
            )))
        ),
        "{refused:?}"
    );
    let sync_fd = vk::ExternalFenceHandleTypeFlags::SYNC_FD;
    // SAFETY: refused before Vulkan is called.
    let refused = unsafe { fence.import_fd(sync_fd, ExternalFd::Signaled, false) };
    assert!(
        matches!(
            refused,
            Err(VulkanError::External(ExternalError::Unsupported(
                "a permanent sync fd import"
            )))
        ),
        "{refused:?}"
    );
    let refused = ExternalSemaphore::new(&test.device, SYNC_SEMAPHORE, Some(0));
    assert!(
        matches!(
            refused.as_ref().err(),
            Some(VulkanError::External(ExternalError::Unsupported(
                "handle type"
            )))
        ),
        "a timeline semaphore can't export sync fds"
    );
    let opaque_fd = vk::ExternalFenceHandleTypeFlags::OPAQUE_FD;
    // SAFETY: refused before Vulkan is called.
    let refused = unsafe { fence.import_fd(opaque_fd, ExternalFd::Signaled, false) };
    assert!(
        matches!(
            refused,
            Err(VulkanError::External(ExternalError::Unsupported(
                "a signaled payload for an opaque fd"
            )))
        ),
        "{refused:?}"
    );
    drop(fence);
    test.finish();
}

/// Checks that a pair of handle types was accepted, which validation
/// checks, or refused for not going together.
fn assert_together_or_refused<T>(test_name: &str, made: Result<T, VulkanError>) {
    match made {
        Err(VulkanError::External(ExternalError::Unsupported("handle types together"))) => {}
        made => drop(unless_unsupported(test_name, made)),
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn makes_payloads_exportable_only_as_types_that_go_together() {
    let test_name = "makes_payloads_exportable_only_as_types_that_go_together";
    let Some(test) = sync_device(test_name) else {
        return;
    };
    let both = OPAQUE_SEMAPHORE | SYNC_SEMAPHORE;
    assert_together_or_refused(test_name, ExternalSemaphore::new(&test.device, both, None));
    let both =
        vk::ExternalFenceHandleTypeFlags::OPAQUE_FD | vk::ExternalFenceHandleTypeFlags::SYNC_FD;
    assert_together_or_refused(test_name, ExternalFence::new(&test.device, both, false));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_fence_tells_whether_it_is_signaled() {
    let Some(test) = sync_device("a_fence_tells_whether_it_is_signaled") else {
        return;
    };
    let none = vk::ExternalFenceHandleTypeFlags::empty();
    let signaled = ExternalFence::new(&test.device, none, true).unwrap();
    assert!(signaled.is_signaled().unwrap());
    let fence = ExternalFence::new(&test.device, none, false).unwrap();
    assert!(!fence.is_signaled().unwrap());
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    signal_from_queue(&test, &timeline, fence.raw());
    let ten_seconds = 10_000_000_000;
    let raw = test.device.raw();
    // SAFETY: the fence belongs to this device.
    unsafe { raw.wait_for_fences(&[fence.raw()], true, ten_seconds) }.unwrap();
    assert!(fence.is_signaled().unwrap());
    drop((signaled, fence, timeline));
    test.finish();
}
