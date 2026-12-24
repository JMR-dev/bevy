//! Device tests for swapchains on headless surfaces: presenting, switching
//! present modes, present fences, releasing images, HDR metadata, and
//! refusals. Only drivers with `VK_EXT_headless_surface` run them.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{
    Acquire, AcquiredImage, LatencySleepMode, PresentOptions, Swapchain, SwapchainDesc,
    SwapchainError,
};
use crate::commands::{CommandPool, QueueTimeline};
use crate::device_group::{present_rectangles, surface_present_modes};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::frame::FrameSync;
use crate::queue_selection::QueueRole;
use crate::surface::WindowSurface;
use crate::test_support::{
    another_instances_surface, assert_waits_for, cannot_present, headless_surface, skip,
    support_for, test_device_with, windowless_surface, TestDevice,
};

const SIZE: (u32, u32) = (64, 64);

/// A device that presents, with `extra` extensions, and its headless
/// surface; `None` with a skip line when the device lacks an extension or
/// feature, or can't present to such a surface.
fn presenting(
    test_name: &'static str,
    extra: &[&'static core::ffi::CStr],
    maintenance1: bool,
) -> Option<(TestDevice, Arc<WindowSurface>)> {
    let mut extensions = vec![ash::khr::swapchain::NAME];
    extensions.extend_from_slice(extra);
    let features: &[&str] = if maintenance1 {
        &["swapchainMaintenance1"]
    } else {
        &[]
    };
    support_for(test_name, &extensions, features)?;
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    if maintenance1 {
        request
            .features
            .enable(|f: vk::PhysicalDeviceSwapchainMaintenance1FeaturesEXT| {
                f.swapchain_maintenance1(true)
            });
    }
    let test = test_device_with(test_name, &request)?;
    match headless_surface(&test) {
        Some(surface) => Some((test, Arc::new(surface))),
        None => {
            test.finish();
            None
        }
    }
}

/// Swapchain images cleared, then moved to the present layout.
const CLEARED: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw() | vk::ImageUsageFlags::TRANSFER_DST.as_raw(),
);

/// Acquires an image, clears it, and returns it ready to present, as
/// [`Swapchain::present`] requires; `None` when no image came within the
/// timeout.
fn draw_frame(
    test: &TestDevice,
    timeline: &Arc<QueueTimeline>,
    swapchain: &mut Swapchain,
) -> Option<AcquiredImage> {
    let available = semaphore(test);
    // SAFETY: the semaphore is new, and destroyed only once the work that
    // waits on it finished.
    let image = match unsafe { swapchain.acquire(available) }.unwrap() {
        Acquire::Ready { image, .. } => image,
        Acquire::NotReady | Acquire::OutOfDate => {
            destroy_semaphore(test, available);
            return None;
        }
    };
    let mut pool = CommandPool::new(timeline, "frame").unwrap();
    let recorder = pool.begin().unwrap();
    // SAFETY: the list is recording, and the image is acquired; the
    // submission waits for it to be available.
    unsafe { clear_for_present(test.device.raw(), recorder.raw(), image.image) };
    let list = recorder.finish().unwrap();
    let wait = [vk::SemaphoreSubmitInfo::default()
        .semaphore(available)
        .stage_mask(vk::PipelineStageFlags2::CLEAR)];
    let signal = [vk::SemaphoreSubmitInfo::default()
        .semaphore(image.render_finished)
        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
    // SAFETY: the acquire signals `available`, and the image's last
    // present no longer waits on `render_finished`.
    let submission = unsafe { timeline.submit(vec![list], &wait, &signal) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    timeline.maintain(usize::MAX);
    destroy_semaphore(test, available);
    Some(image)
}

/// Records a clear of `image` and its move to the present layout.
///
/// # Safety
///
/// `command_buffer` is recording, and `image` is an acquired swapchain
/// image made with [`CLEARED`] usage.
unsafe fn clear_for_present(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    image: vk::Image,
) {
    let range = super::color_subresource_range();
    let to_clear = vk::ImageMemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
        .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
        .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
        .old_layout(vk::ImageLayout::UNDEFINED)
        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
        .image(image)
        .subresource_range(range);
    let to_present = vk::ImageMemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
        .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
        .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
        .image(image)
        .subresource_range(range);
    let color = vk::ClearColorValue {
        float32: [0.0, 1.0, 0.0, 1.0],
    };
    // SAFETY: upheld by the caller; synchronization2 is enabled.
    unsafe {
        let barriers = [to_clear];
        device.cmd_pipeline_barrier2(
            command_buffer,
            &vk::DependencyInfo::default().image_memory_barriers(&barriers),
        );
        let layout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
        device.cmd_clear_color_image(command_buffer, image, layout, &color, &[range]);
        let barriers = [to_present];
        device.cmd_pipeline_barrier2(
            command_buffer,
            &vk::DependencyInfo::default().image_memory_barriers(&barriers),
        );
    }
}

fn semaphore(test: &TestDevice) -> vk::Semaphore {
    // SAFETY: plain object creation on a live device.
    unsafe {
        test.device
            .raw()
            .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
    }
    .unwrap()
}

fn destroy_semaphore(test: &TestDevice, semaphore: vk::Semaphore) {
    // SAFETY: the caller waited for every submission that used it.
    unsafe { test.device.raw().destroy_semaphore(semaphore, None) };
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn presents_to_a_headless_surface() {
    let Some((test, surface)) = presenting("presents_to_a_headless_surface", &[], false) else {
        return;
    };
    let desc = SwapchainDesc {
        usage: CLEARED,
        ..SwapchainDesc::default()
    };
    let mut swapchain = Swapchain::with_desc(&test.device, &surface, SIZE, &desc, None)
        .unwrap()
        .unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    for _ in 0..3 {
        let image = draw_frame(&test, &timeline, &mut swapchain).unwrap();
        // SAFETY: `draw_frame` made the image ready.
        unsafe { swapchain.present(&image) }.unwrap();
    }
    let held = draw_frame(&test, &timeline, &mut swapchain).unwrap();
    let changed = [vk::RectLayerKHR::default()];
    let refusals = [
        (
            PresentOptions {
                mode: Some(vk::PresentModeKHR::FIFO),
                ..PresentOptions::default()
            },
            "switch",
        ),
        (
            PresentOptions {
                id: Some(1),
                ..PresentOptions::default()
            },
            "presentId",
        ),
        (
            PresentOptions {
                changed: Some(&changed),
                ..PresentOptions::default()
            },
            "VK_KHR_incremental_present",
        ),
    ];
    for (options, what) in refusals {
        // SAFETY: `draw_frame` made the image ready.
        let refused = unsafe { swapchain.present_with(&held, &options) };
        let named = match refused {
            Err(VulkanError::Swapchain(SwapchainError::Invalid(_))) => "switch",
            Err(VulkanError::Swapchain(
                SwapchainError::FeatureNotEnabled(name) | SwapchainError::NeedsExtension(name),
            )) => name,
            other => panic!("{what}: expected a refusal, got {other:?}"),
        };
        assert_eq!(named, what);
    }
    assert!(matches!(
        swapchain.wait_for_present(1, 0),
        Err(VulkanError::Swapchain(SwapchainError::FeatureNotEnabled(
            "presentWait"
        )))
    ));
    // SAFETY: `draw_frame` made the image ready, and the refusals left it
    // acquired.
    unsafe { swapchain.present(&held) }.unwrap();
    drop(swapchain);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn switches_modes_and_releases_images_with_maintenance1() {
    let extra = [
        ash::ext::swapchain_maintenance1::NAME,
        ash::ext::hdr_metadata::NAME,
    ];
    let Some((test, surface)) = presenting(
        "switches_modes_and_releases_images_with_maintenance1",
        &extra,
        true,
    ) else {
        return;
    };
    let fifo = vk::PresentModeKHR::FIFO;
    let support = surface.mode_support(&test.device, fifo).unwrap();
    assert!(support.compatible_modes.contains(&fifo));
    let desc = SwapchainDesc {
        usage: CLEARED,
        switchable_modes: &support.compatible_modes,
        deferred_allocation: true,
        ..SwapchainDesc::default()
    };
    let mut swapchain = Swapchain::with_desc(&test.device, &surface, SIZE, &desc, None)
        .unwrap()
        .unwrap();
    assert!(swapchain.views.iter().all(Option::is_none));
    // A struct Vulkan doesn't allow here; validation reports it if it is
    // passed on.
    let extra = vk::PresentIdKHR::default();
    let metadata = vk::HdrMetadataEXT {
        p_next: (&raw const extra).cast(),
        ..vk::HdrMetadataEXT::default()
    };
    swapchain.set_hdr_metadata(&metadata).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    // Each switchable mode in turn, twice round, so fences are reused.
    for &mode in support
        .compatible_modes
        .iter()
        .cycle()
        .take(2 * support.compatible_modes.len())
    {
        let image = draw_frame(&test, &timeline, &mut swapchain).unwrap();
        let options = PresentOptions {
            mode: Some(mode),
            ..PresentOptions::default()
        };
        assert_eq!(swapchain.views[image.index as usize], Some(image.view));
        // SAFETY: `draw_frame` made the image ready.
        unsafe { swapchain.present_with(&image, &options) }.unwrap();
    }
    let held = draw_frame(&test, &timeline, &mut swapchain).unwrap();
    // SAFETY: the frame's submission waited on the acquire and finished.
    unsafe { swapchain.release_images(&[held.index]) }.unwrap();
    // SAFETY: refused before any call, since the image was released.
    let refused = unsafe { swapchain.present(&held) };
    assert!(matches!(
        refused,
        Err(VulkanError::Swapchain(SwapchainError::NotAcquired(_)))
    ));
    drop(swapchain);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn describes_only_modes_the_surface_offers() {
    let test_name = "describes_only_modes_the_surface_offers";
    let extra = [ash::ext::swapchain_maintenance1::NAME];
    let Some((test, surface)) = presenting(test_name, &extra, true) else {
        return;
    };
    let offered = surface.support(&test.device).unwrap().present_modes;
    for mode in [
        vk::PresentModeKHR::IMMEDIATE,
        vk::PresentModeKHR::MAILBOX,
        vk::PresentModeKHR::FIFO,
        vk::PresentModeKHR::FIFO_RELAXED,
    ] {
        let described = surface.mode_support(&test.device, mode);
        if offered.contains(&mode) {
            assert!(described.unwrap().compatible_modes.contains(&mode));
        } else {
            assert_eq!(
                refusal(described),
                "the surface doesn't support this present mode",
                "{mode:?}"
            );
        }
    }
    drop(surface);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_what_the_surface_or_device_lacks() {
    let Some((test, surface)) = presenting("refuses_what_the_surface_or_device_lacks", &[], false)
    else {
        return;
    };
    let fifo = [vk::PresentModeKHR::FIFO];
    let refused = |desc: &SwapchainDesc<'_>| match Swapchain::with_desc(
        &test.device,
        &surface,
        SIZE,
        desc,
        None,
    ) {
        Err(VulkanError::Swapchain(error)) => error,
        Err(other) => panic!("expected a swapchain refusal, got {other}"),
        Ok(_) => panic!("expected a swapchain refusal"),
    };
    let switchable = SwapchainDesc {
        switchable_modes: &fifo,
        ..SwapchainDesc::default()
    };
    assert!(matches!(
        refused(&switchable),
        SwapchainError::FeatureNotEnabled("swapchainMaintenance1")
    ));
    let shading_rate = SwapchainDesc {
        usage: vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
        ..SwapchainDesc::default()
    };
    assert!(matches!(
        refused(&shading_rate),
        SwapchainError::Unsupported("image usage")
    ));
    let mut swapchain = Swapchain::new(&test.device, &surface, SIZE, None, None)
        .unwrap()
        .unwrap();
    assert!(matches!(
        swapchain.set_hdr_metadata(&vk::HdrMetadataEXT::default()),
        Err(VulkanError::Swapchain(SwapchainError::NeedsExtension(_)))
    ));
    // SAFETY: refused before any call; no image is acquired.
    let released = unsafe { swapchain.release_images(&[0]) };
    assert!(matches!(
        released,
        Err(VulkanError::Swapchain(SwapchainError::FeatureNotEnabled(_)))
    ));
    drop(swapchain);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_swapchain_whose_presents_never_end_is_leaked_whole() {
    let test_name = "a_swapchain_whose_presents_never_end_is_leaked_whole";
    let extra = [ash::ext::swapchain_maintenance1::NAME];
    let Some((test, surface)) = presenting(test_name, &extra, true) else {
        return;
    };
    let mut swapchain = Swapchain::new(&test.device, &surface, SIZE, None, None)
        .unwrap()
        .unwrap();
    // Nothing ever signals this one, as if a present were stuck.
    // SAFETY: the device is alive, and the swapchain takes the fence over.
    let stuck = unsafe {
        let info = vk::FenceCreateInfo::default();
        test.device.raw().create_fence(&info, None)
    }
    .unwrap();
    swapchain.present_fences.push(stuck);
    let devices = Arc::strong_count(&test.device);
    let surfaces = Arc::strong_count(&surface);
    drop(swapchain);
    // Vulkan wants both destroyed after the swapchain, which stays.
    assert_eq!(Arc::strong_count(&test.device), devices);
    assert_eq!(Arc::strong_count(&surface), surfaces);
    drop(surface);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn surface_queries_wait_for_calls_that_need_it_alone() {
    let test_name = "surface_queries_wait_for_calls_that_need_it_alone";
    let extra = [ash::ext::swapchain_maintenance1::NAME];
    let Some((test, surface)) = presenting(test_name, &extra, true) else {
        return;
    };
    let device = &test.device;
    let fifo = vk::PresentModeKHR::FIFO;
    assert_waits_for(surface.exclusive(), || {
        device.ensure_can_present_to(&surface).is_ok()
    });
    assert_waits_for(surface.exclusive(), || surface.support(device).is_ok());
    assert_waits_for(surface.exclusive(), || {
        surface.mode_support(device, fifo).is_ok()
    });
    drop(surface);
    test.finish();
}

/// The surface offers usages without saying which formats have them, sRGB
/// formats rarely support storage, or which need a feature.
#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn makes_images_only_with_usages_their_format_supports() {
    let test_name = "makes_images_only_with_usages_their_format_supports";
    let Some((test, surface)) = presenting(test_name, &[], false) else {
        return;
    };
    let support = surface.support(&test.device).unwrap();
    let offered = support.capabilities.supported_usage_flags;
    let feedback = vk::ImageUsageFlags::ATTACHMENT_FEEDBACK_LOOP_EXT;
    let make = |format, usage| {
        let desc = SwapchainDesc {
            format: Some(format),
            usage,
            ..SwapchainDesc::default()
        };
        Swapchain::with_desc(&test.device, &surface, SIZE, &desc, None)
    };
    if offered.contains(feedback) {
        let refused = make(support.formats[0], offered).err();
        assert!(
            matches!(
                refused,
                Some(VulkanError::Swapchain(SwapchainError::FeatureNotEnabled(
                    "attachmentFeedbackLoopLayout"
                )))
            ),
            "{refused:?}"
        );
    }
    for &format in &support.formats {
        match make(format, offered & !feedback) {
            // Validation checks the ones that are made.
            Ok(made) => assert!(made.is_some()),
            Err(VulkanError::Swapchain(SwapchainError::Unsupported(
                "image usage with this format",
            ))) => {}
            Err(error) => panic!("{format:?}: {error}"),
        }
    }
    drop(surface);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_frame_that_fails_after_acquiring_leaves_its_slot_usable() {
    let Some((test, surface)) = presenting(
        "a_frame_that_fails_after_acquiring_leaves_its_slot_usable",
        &[],
        false,
    ) else {
        return;
    };
    let mut frames = FrameSync::new(&test.device).unwrap();
    // The second frame takes the slot of the first, which was never
    // submitted, so nothing waited on the semaphore its acquire signaled.
    for _ in 0..2 {
        // As after a failed frame, the swapchain is new and the frames aren't.
        let mut swapchain = Swapchain::new(&test.device, &surface, SIZE, None, None)
            .unwrap()
            .unwrap();
        // SAFETY: no frame is ever submitted.
        let ticket = unsafe { frames.begin() }.unwrap().unwrap();
        assert_eq!(ticket.signal_value(), 1);
        // SAFETY: the frames replace a semaphore that was never waited on.
        let acquired = unsafe { swapchain.acquire(frames.slot(&ticket).image_available) };
        assert!(matches!(acquired, Ok(Acquire::Ready { .. })));
    }
    drop(frames);
    test.finish();
}

/// The reason `result` was refused.
fn refusal<T>(result: Result<T, VulkanError>) -> String {
    result.map(drop).unwrap_err().to_string()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_a_swapchain_that_was_replaced() {
    let test_name = "refuses_a_swapchain_that_was_replaced";
    let Some((test, surface)) = presenting(test_name, &[], false) else {
        return;
    };
    let replace = |surface: &Arc<WindowSurface>, old: Option<&mut Swapchain>| {
        Swapchain::new(&test.device, surface, SIZE, None, old)
    };
    let mut first = replace(&surface, None).unwrap().unwrap();
    let other_surface = Arc::new(WindowSurface::headless(&test.device.instance).unwrap());
    assert_eq!(
        refusal(replace(&other_surface, Some(&mut first))),
        "the old swapchain is for another surface"
    );
    // That refusal didn't retire it.
    let second = replace(&surface, Some(&mut first)).unwrap().unwrap();
    let retired = "the swapchain was replaced by a newer one";
    let available = semaphore(&test);
    // SAFETY: the semaphore is new, and refused before any call.
    assert_eq!(refusal(unsafe { first.acquire(available) }), retired);
    assert_eq!(refusal(first.wait_for_present(1, 0)), retired);
    assert_eq!(refusal(replace(&surface, Some(&mut first))), retired);
    destroy_semaphore(&test, available);
    drop((second, first));
    test.finish();
}

/// Checks every query of `surface`, and building a swapchain for it, is
/// refused for `reason`.
fn check_surface_refused(test: &TestDevice, surface: WindowSurface, reason: &str) {
    let device = &test.device;
    let surface = Arc::new(surface);
    let fifo = vk::PresentModeKHR::FIFO;
    assert_eq!(refusal(surface.support(device)), reason);
    assert_eq!(refusal(surface.mode_support(device, fifo)), reason);
    assert_eq!(refusal(surface_present_modes(device, &surface)), reason);
    assert_eq!(refusal(present_rectangles(device, &surface)), reason);
    let built = Swapchain::new(device, &surface, SIZE, None, None);
    assert_eq!(refusal(built), reason);
}

/// A device that could present, opened without a surface.
fn swapchain_device(test_name: &'static str) -> Option<TestDevice> {
    let mut request = DeviceRequest::default();
    request.extensions.push(ash::khr::swapchain::NAME);
    test_device_with(test_name, &request)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_to_use_another_instances_surface() {
    let test_name = "refuses_to_use_another_instances_surface";
    let Some(test) = swapchain_device(test_name) else {
        return;
    };
    let Some(surface) = another_instances_surface(test_name) else {
        return test.finish();
    };
    check_surface_refused(&test, surface, "the surface is from another instance");
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_a_surface_the_device_cannot_present_to() {
    let test_name = "refuses_a_surface_the_device_cannot_present_to";
    let Some(test) = swapchain_device(test_name) else {
        return;
    };
    let Some(surface) = windowless_surface(test_name, &test.device.instance) else {
        return test.finish();
    };
    match test.device.ensure_can_present_to(&surface) {
        Ok(()) => skip(test_name, &"the device presents to headless surfaces"),
        Err(error) => {
            assert!(cannot_present(&error), "{error}");
            check_surface_refused(&test, surface, &error.to_string());
        }
    }
    test.finish();
}

/// Only the refusals: drivers with the extension present to no headless
/// surface so far.
#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn low_latency_calls_need_the_extension() {
    let test_name = "low_latency_calls_need_the_extension";
    let Some((test, surface)) = presenting(test_name, &[], false) else {
        return;
    };
    let swapchain = Swapchain::new(&test.device, &surface, SIZE, None, None)
        .unwrap()
        .unwrap();
    // SAFETY: refused before any call.
    let slept = unsafe { swapchain.latency_sleep(vk::Semaphore::null(), 1) };
    let marker = vk::LatencyMarkerNV::SIMULATION_START;
    let refusals = [
        swapchain.set_latency_sleep_mode(&LatencySleepMode::default()),
        slept,
        swapchain.set_latency_marker(1, marker),
        swapchain.latency_timings().map(drop),
        swapchain.notify_out_of_band(vk::OutOfBandQueueTypeNV::RENDER),
    ];
    for (index, refused) in refusals.into_iter().enumerate() {
        assert!(
            matches!(
                refused,
                Err(VulkanError::Swapchain(SwapchainError::NeedsExtension(
                    "VK_NV_low_latency2"
                )))
            ),
            "call {index}: {refused:?}"
        );
    }
    drop(swapchain);
    test.finish();
}
